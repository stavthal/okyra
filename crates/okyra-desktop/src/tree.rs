//! The app snapshot walk, written against a small [`Node`] trait so it runs
//! the same on a real AX tree and on a fake one in tests.
//!
//! The shape follows the browser snapshot: a control is one line with a ref
//! (`button "Send" @a7`), a named group is a header with its children
//! indented under it, plain text is `text "…"`, and a group that ends up
//! empty is dropped, so the output carries no hollow structure.

// Only the macOS AX side walks real trees. Elsewhere this is tested, not used.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use crate::Error;
use crate::line::{self, Widget};

/// What one element says about itself: the AX attributes a snapshot line
/// needs, read once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Info {
    pub ax_role: String,
    pub subrole: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    /// `AXValue` as text. Never read for a secure field.
    pub value: Option<String>,
    pub enabled: Option<bool>,
    pub expanded: Option<bool>,
    pub selected: Option<bool>,
}

impl Info {
    /// A secure text field: shown as `(password)`, never typed into.
    pub fn is_secure(&self) -> bool {
        self.ax_role == "AXSecureTextField" || self.subrole.as_deref() == Some("AXSecureTextField")
    }

    /// The name a person sees: the title, else the description.
    fn name(&self) -> &str {
        [&self.title, &self.description]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .find(|s| !s.trim().is_empty())
            .unwrap_or("")
    }
}

/// One element of a tree the walk can read.
pub(crate) trait Node: Sized {
    fn info(&self) -> Result<Info, Error>;
    fn children(&self) -> Result<Vec<Self>, Error>;
}

/// Roles that get a ref: something an agent can click, type into or pick.
const CONTROLS: [&str; 15] = [
    "button",
    "textbox",
    "searchbox",
    "checkbox",
    "radio",
    "combobox",
    "menuitem",
    "link",
    "slider",
    "tab",
    "row",
    "cell",
    "incrementor",
    "colorwell",
    "menubutton",
];

/// Roles shown as a header with their children under it, when they hold any.
const GROUPS: [&str; 10] = [
    "window", "dialog", "toolbar", "tablist", "table", "tree", "list", "menu", "menubar", "browser",
];

/// How much of the tree to show.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// Only controls, no text lines.
    pub interactive: bool,
    /// Lines kept before the rest is cut with a count.
    pub max_lines: usize,
    /// Deepest level walked. Real apps nest 15 to 25 levels.
    pub max_depth: usize,
    /// Elements read at most. Each read is an IPC call into the app, so
    /// this bounds the time a huge tree (a long mail list) can take.
    pub max_nodes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            interactive: false,
            max_lines: 400,
            max_depth: 40,
            max_nodes: 4_000,
        }
    }
}

/// A finished snapshot: its lines and the elements its refs point to,
/// as `(ref number, element)`.
pub(crate) struct Snapshot<N> {
    pub lines: Vec<String>,
    pub refs: Vec<(u32, N)>,
    /// The walk stopped at `max_nodes`; the snapshot says so.
    pub cut_at_nodes: bool,
}

impl<N> Snapshot<N> {
    /// The text an agent reads.
    pub fn text(&self, limits: &Limits) -> String {
        let mut out: Vec<&str> = self
            .lines
            .iter()
            .take(limits.max_lines)
            .map(String::as_str)
            .collect();
        let more = self.lines.len().saturating_sub(limits.max_lines);
        let more_line = format!("… {more} more lines, raise max_lines to see them");
        if more > 0 {
            out.push(&more_line);
        }
        let nodes_line = format!(
            "… stopped after {} elements; snapshot a smaller part",
            limits.max_nodes
        );
        if self.cut_at_nodes {
            out.push(&nodes_line);
        }
        out.join("\n")
    }
}

/// Walks the tree under `root`. Refs count up from `next_ref`, which is
/// moved past the last one given, so a ref is never reused for another
/// element within one app session.
pub(crate) fn snapshot<N: Node>(
    root: N,
    limits: &Limits,
    next_ref: &mut u32,
) -> Result<Snapshot<N>, Error> {
    let mut walk = Walk {
        limits,
        next_ref,
        refs: Vec::new(),
        visited: 0,
    };
    let lines = walk.node(root, 0)?;
    let cut_at_nodes = walk.visited >= limits.max_nodes;
    Ok(Snapshot {
        lines,
        refs: walk.refs,
        cut_at_nodes,
    })
}

struct Walk<'a, N> {
    limits: &'a Limits,
    next_ref: &'a mut u32,
    refs: Vec<(u32, N)>,
    visited: usize,
}

impl<N: Node> Walk<'_, N> {
    fn node(&mut self, node: N, depth: usize) -> Result<Vec<String>, Error> {
        if self.visited >= self.limits.max_nodes || depth > self.limits.max_depth {
            return Ok(Vec::new());
        }
        self.visited += 1;
        let info = match node.info() {
            Ok(info) => info,
            // An element that vanished mid walk is simply not shown.
            Err(Error::ElementGone) => return Ok(Vec::new()),
            Err(other) => return Err(other),
        };
        let role = line::role(&info.ax_role, info.subrole.as_deref());
        let pad = "  ".repeat(depth);

        if CONTROLS.contains(&role.as_str()) {
            let name = match role.as_str() {
                // A row or cell has no title; its text is its name.
                "row" | "cell" => self.inner_text(&node, depth)?,
                _ => info.name().to_string(),
            };
            let reference = *self.next_ref;
            *self.next_ref += 1;
            let line = line::widget_line(&Widget {
                role: &role,
                name: &name,
                reference,
                value: info.value.as_deref(),
                password: info.is_secure(),
                checked: role_checks(&role) && info.value.as_deref() == Some("1"),
                disabled: info.enabled == Some(false),
                expanded: info.expanded == Some(true),
            });
            let line = if info.selected == Some(true) {
                format!("{line} [selected]")
            } else {
                line
            };
            self.refs.push((reference, node));
            return Ok(vec![format!("{pad}{line}")]);
        }

        if GROUPS.contains(&role.as_str()) {
            let inner = self.children(&node, depth + 1)?;
            if inner.is_empty() {
                return Ok(inner);
            }
            let name = info.name();
            let header = if name.trim().is_empty() {
                format!("{pad}{role}:")
            } else {
                format!("{pad}{role} \"{}\":", line::clean(name, 40))
            };
            return Ok(std::iter::once(header).chain(inner).collect());
        }

        if !self.limits.interactive {
            let text = match role.as_str() {
                "text" => info.value.as_deref().unwrap_or_else(|| info.name()),
                "heading" | "img" => info.name(),
                _ => "",
            };
            if !text.trim().is_empty() {
                let shown = line::clean(text, 200);
                return Ok(vec![match role.as_str() {
                    "text" => format!("{pad}text \"{shown}\""),
                    other => format!("{pad}{other} \"{shown}\""),
                }]);
            }
        }
        self.children(&node, depth)
    }

    fn children(&mut self, node: &N, depth: usize) -> Result<Vec<String>, Error> {
        let kids = match node.children() {
            Ok(kids) => kids,
            Err(Error::ElementGone) => return Ok(Vec::new()),
            Err(other) => return Err(other),
        };
        let mut lines = Vec::new();
        for kid in kids {
            lines.extend(self.node(kid, depth)?);
        }
        Ok(lines)
    }

    /// The text inside a row or cell, cells joined with ` | `, as the
    /// browser writes a table row.
    fn inner_text(&mut self, node: &N, depth: usize) -> Result<String, Error> {
        let mut parts = Vec::new();
        self.collect_text(node, depth, &mut parts)?;
        Ok(parts.join(" | "))
    }

    fn collect_text(
        &mut self,
        node: &N,
        depth: usize,
        parts: &mut Vec<String>,
    ) -> Result<(), Error> {
        if depth > self.limits.max_depth || parts.len() >= 8 {
            return Ok(());
        }
        for kid in node.children().unwrap_or_default() {
            if self.visited >= self.limits.max_nodes {
                break;
            }
            self.visited += 1;
            let Ok(info) = kid.info() else { continue };
            let text = if info.ax_role == "AXStaticText" || info.ax_role == "AXTextField" {
                info.value.clone().filter(|v| !v.trim().is_empty())
            } else {
                None
            }
            .or_else(|| Some(info.name().to_string()).filter(|n| !n.trim().is_empty()));
            match text {
                Some(text) => parts.push(line::clean(&text, 60)),
                None => self.collect_text(&kid, depth + 1, parts)?,
            }
        }
        Ok(())
    }
}

/// Roles whose `AXValue` of 1 means checked.
fn role_checks(role: &str) -> bool {
    matches!(role, "checkbox" | "radio" | "tab")
}

#[cfg(test)]
pub(crate) mod fake {
    //! A tree in memory that answers like AX does.
    use super::*;
    use std::rc::Rc;

    #[derive(Clone, Debug)]
    pub(crate) struct FakeNode(pub Rc<FakeData>);

    #[derive(Debug, Default)]
    pub(crate) struct FakeData {
        pub info: Info,
        pub kids: Vec<FakeNode>,
        pub gone: bool,
        pub hung: bool,
    }

    impl FakeNode {
        pub fn new(ax_role: &str, title: &str) -> Self {
            Self::with(Info {
                ax_role: ax_role.into(),
                title: Some(title.into()).filter(|t: &String| !t.is_empty()),
                ..Info::default()
            })
        }
        pub fn with(info: Info) -> Self {
            Self(Rc::new(FakeData {
                info,
                ..FakeData::default()
            }))
        }
        pub fn text(value: &str) -> Self {
            Self::with(Info {
                ax_role: "AXStaticText".into(),
                value: Some(value.into()),
                ..Info::default()
            })
        }
        pub fn kids(self, kids: Vec<FakeNode>) -> Self {
            let data = Rc::try_unwrap(self.0).expect("built once");
            Self(Rc::new(FakeData { kids, ..data }))
        }
        pub fn gone(self) -> Self {
            let data = Rc::try_unwrap(self.0).expect("built once");
            Self(Rc::new(FakeData { gone: true, ..data }))
        }
        pub fn hung(self) -> Self {
            let data = Rc::try_unwrap(self.0).expect("built once");
            Self(Rc::new(FakeData { hung: true, ..data }))
        }
        pub fn title(&self) -> &str {
            self.0.info.title.as_deref().unwrap_or("")
        }
    }

    impl Node for FakeNode {
        fn info(&self) -> Result<Info, Error> {
            if self.0.gone {
                return Err(Error::ElementGone);
            }
            if self.0.hung {
                return Err(Error::NotResponding);
            }
            Ok(self.0.info.clone())
        }
        fn children(&self) -> Result<Vec<Self>, Error> {
            if self.0.gone {
                return Err(Error::ElementGone);
            }
            Ok(self.0.kids.clone())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeNode as N;
    use super::*;

    fn mail_window() -> N {
        N::new("AXWindow", "Inbox").kids(vec![
            N::new("AXToolbar", "").kids(vec![
                N::new("AXButton", "Get Mail"),
                N::new("AXButton", "Compose"),
                N::with(Info {
                    ax_role: "AXTextField".into(),
                    subrole: Some("AXSearchField".into()),
                    description: Some("Search".into()),
                    value: Some("invoice".into()),
                    ..Info::default()
                }),
            ]),
            N::new("AXGroup", "").kids(vec![
                N::new("AXStaticText", "").kids(vec![]),
                N::text("3 messages"),
                N::new("AXTable", "messages").kids(vec![N::new("AXRow", "").kids(vec![
                    N::new("AXCell", "").kids(vec![N::text("Anna")]),
                    N::new("AXCell", "").kids(vec![N::text("Lunch on Friday")]),
                ])]),
            ]),
            N::new("AXGroup", "").kids(vec![N::new("AXGroup", "")]),
        ])
    }

    fn walk(root: N, limits: Limits) -> (String, Vec<(u32, N)>, u32) {
        let mut next = 1;
        let snap = snapshot(root, &limits, &mut next).unwrap();
        (snap.text(&limits), snap.refs, next)
    }

    #[test]
    fn writes_a_mail_window_like_a_browser_page() {
        let (text, refs, next) = walk(mail_window(), Limits::default());
        assert_eq!(
            text,
            [
                r#"window "Inbox":"#,
                r#"  toolbar:"#,
                r#"    button "Get Mail" @a1"#,
                r#"    button "Compose" @a2"#,
                r#"    searchbox "Search" @a3 = "invoice""#,
                r#"  text "3 messages""#,
                r#"  table "messages":"#,
                r#"    row "Anna | Lunch on Friday" @a4"#,
            ]
            .join("\n")
        );
        assert_eq!(refs.len(), 4);
        assert_eq!(refs[1].1.title(), "Compose");
        assert_eq!(next, 5);
    }

    #[test]
    fn interactive_drops_text_but_keeps_controls_and_their_groups() {
        let limits = Limits {
            interactive: true,
            ..Limits::default()
        };
        let (text, _, _) = walk(mail_window(), limits);
        assert!(!text.contains("3 messages"), "{text}");
        assert!(
            text.contains(r#"row "Anna | Lunch on Friday" @a4"#),
            "{text}"
        );
    }

    #[test]
    fn refs_keep_counting_across_snapshots() {
        let limits = Limits::default();
        let mut next = 1;
        snapshot(mail_window(), &limits, &mut next).unwrap();
        let again = snapshot(mail_window(), &limits, &mut next).unwrap();
        assert_eq!(again.refs[0].0, 5);
        assert!(again.text(&limits).contains(r#"button "Get Mail" @a5"#));
    }

    #[test]
    fn a_secure_field_shows_no_value() {
        let root = N::new("AXWindow", "Sign in").kids(vec![N::with(Info {
            ax_role: "AXTextField".into(),
            subrole: Some("AXSecureTextField".into()),
            title: Some("Password".into()),
            value: Some("hunter2".into()),
            ..Info::default()
        })]);
        let (text, _, _) = walk(root, Limits::default());
        assert!(
            text.ends_with(r#"textbox "Password" @a1 (password)"#),
            "{text}"
        );
        assert!(!text.contains("hunter2"));
    }

    #[test]
    fn shows_checked_disabled_and_selected() {
        let root = N::new("AXWindow", "Prefs").kids(vec![
            N::with(Info {
                ax_role: "AXCheckBox".into(),
                title: Some("Bold".into()),
                value: Some("1".into()),
                enabled: Some(false),
                ..Info::default()
            }),
            N::with(Info {
                ax_role: "AXRadioButton".into(),
                subrole: Some("AXTabButton".into()),
                title: Some("General".into()),
                value: Some("1".into()),
                selected: Some(true),
                ..Info::default()
            }),
        ]);
        let (text, _, _) = walk(root, Limits::default());
        assert!(
            text.contains(r#"checkbox "Bold" @a1 [checked] [disabled]"#),
            "{text}"
        );
        assert!(
            text.contains(r#"tab "General" @a2 [checked] [selected]"#),
            "{text}"
        );
    }

    #[test]
    fn an_element_that_vanishes_mid_walk_is_skipped() {
        let root = N::new("AXWindow", "W").kids(vec![
            N::new("AXButton", "Gone").gone(),
            N::new("AXButton", "Here"),
        ]);
        let (text, refs, _) = walk(root, Limits::default());
        assert!(text.contains(r#"button "Here" @a1"#), "{text}");
        assert_eq!(refs.len(), 1);
    }

    #[test]
    fn a_hung_app_fails_the_whole_snapshot() {
        let root = N::new("AXWindow", "W").kids(vec![N::new("AXButton", "Stuck").hung()]);
        let mut next = 1;
        let err = snapshot(root, &Limits::default(), &mut next).err();
        assert_eq!(err, Some(Error::NotResponding));
    }

    #[test]
    fn cuts_long_output_and_says_how_much_is_left() {
        let buttons = (0..10)
            .map(|i| N::new("AXButton", &format!("B{i}")))
            .collect();
        let root = N::new("AXWindow", "W").kids(buttons);
        let limits = Limits {
            max_lines: 4,
            ..Limits::default()
        };
        let (text, refs, _) = walk(root, limits);
        assert_eq!(text.lines().count(), 5, "{text}");
        assert!(
            text.ends_with("… 7 more lines, raise max_lines to see them"),
            "{text}"
        );
        // Every element still has its ref, shown or not.
        assert_eq!(refs.len(), 10);
    }

    #[test]
    fn stops_at_the_node_cap_and_says_so() {
        let buttons = (0..50)
            .map(|i| N::new("AXButton", &format!("B{i}")))
            .collect();
        let root = N::new("AXWindow", "W").kids(buttons);
        let limits = Limits {
            max_nodes: 10,
            ..Limits::default()
        };
        let (text, refs, _) = walk(root, limits);
        assert_eq!(refs.len(), 9);
        assert!(
            text.ends_with("… stopped after 10 elements; snapshot a smaller part"),
            "{text}"
        );
    }

    #[test]
    fn unnamed_controls_still_get_a_ref() {
        let root = N::new("AXWindow", "W").kids(vec![N::new("AXButton", "")]);
        let (text, _, _) = walk(root, Limits::default());
        assert!(text.contains(r#"button "" @a1"#), "{text}");
    }
}
