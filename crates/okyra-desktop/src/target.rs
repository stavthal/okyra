//! What agents write to name a thing in an app, and keys and menu paths.
//! Pure text, so it is tested on every target.

// Only the macOS AX side reads these. Elsewhere they are tested, not used.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use crate::Error;
use crate::line;
use crate::tree::{Info, Node};

/// One element named by an agent, in the same forms as the browser.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Target {
    /// A ref from the last snapshot: `@a7`.
    Ref(u32),
    /// A role and name: `button "Send"`. The name matches whole first, then
    /// as a part, ignoring case.
    RoleName { role: String, name: String },
    /// A point on screen, in points, as read off a screenshot: `420,260`.
    Point(f64, f64),
}

impl Target {
    pub fn parse(text: &str) -> Result<Self, Error> {
        let text = text.trim();
        if let Some(number) = text.strip_prefix("@a") {
            return number
                .parse()
                .map(Target::Ref)
                .map_err(|_| Error::BadTarget(text.to_string()));
        }
        if let Some((x, y)) = text.split_once(',')
            && let (Ok(x), Ok(y)) = (x.trim().parse(), y.trim().parse())
        {
            return Ok(Target::Point(x, y));
        }
        if let Some((role, rest)) = text.split_once(' ')
            && let Some(name) = rest
                .trim()
                .strip_prefix('"')
                .and_then(|r| r.strip_suffix('"'))
            && !role.is_empty()
        {
            return Ok(Target::RoleName {
                role: role.to_string(),
                name: name.to_string(),
            });
        }
        Err(Error::BadTarget(text.to_string()))
    }
}

/// The first element under `root` with this role and name, searched
/// breadth first so the nearest match wins. `max_nodes` bounds the IPC.
pub(crate) fn find_by_role_name<N: Node>(
    root: N,
    role: &str,
    name: &str,
    max_nodes: usize,
) -> Result<Option<N>, Error> {
    let wanted = name.to_lowercase();
    let mut queue = std::collections::VecDeque::from([root]);
    let mut part: Option<N> = None;
    let mut seen = 0;
    while let Some(node) = queue.pop_front() {
        seen += 1;
        if seen > max_nodes {
            break;
        }
        let info = match node.info() {
            Ok(info) => info,
            Err(Error::ElementGone) => continue,
            Err(other) => return Err(other),
        };
        if line::role(&info.ax_role, info.subrole.as_deref()) == role {
            let shown = shown_name(&info).to_lowercase();
            // `textbox ""` means the first field of that role: a text box
            // shows its value as its name, so it is rarely empty.
            if wanted.is_empty() || shown == wanted {
                return Ok(Some(node));
            }
            if part.is_none() && !wanted.is_empty() && shown.contains(&wanted) {
                queue.extend(node.children().unwrap_or_default());
                part = Some(node);
                continue;
            }
        }
        queue.extend(node.children().unwrap_or_default());
    }
    Ok(part)
}

fn shown_name(info: &Info) -> &str {
    [&info.title, &info.description, &info.value]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .find(|s| !s.trim().is_empty())
        .unwrap_or("")
}

/// A key with its modifiers, as agents write it: `Enter`, `cmd+s`,
/// `cmd+shift+z`, `a`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Key {
    /// macOS virtual key code (US layout positions).
    pub code: u16,
    pub cmd: bool,
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

impl Key {
    pub fn parse(text: &str) -> Result<Self, Error> {
        let bad = || Error::UnknownKey(text.to_string());
        let parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let (last, mods) = parts.split_last().ok_or_else(bad)?;
        // `cmd++` is a plus key with Command.
        let last = if last.is_empty() && text.ends_with("++") {
            "+"
        } else {
            last
        };
        let mut key = Key {
            code: key_code(last).ok_or_else(bad)?,
            cmd: false,
            shift: false,
            alt: false,
            ctrl: false,
        };
        for m in mods.iter().filter(|m| !m.is_empty()) {
            match m.to_lowercase().as_str() {
                "cmd" | "command" | "meta" | "super" => key.cmd = true,
                "shift" => key.shift = true,
                "alt" | "option" | "opt" => key.alt = true,
                "ctrl" | "control" => key.ctrl = true,
                _ => return Err(bad()),
            }
        }
        if last.len() == 1 && last.chars().all(|c| c.is_ascii_uppercase()) {
            key.shift = true;
        }
        Ok(key)
    }
}

/// Virtual key codes from `HIToolbox/Events.h` (`kVK_*`).
fn key_code(name: &str) -> Option<u16> {
    let named = match name.to_lowercase().as_str() {
        "enter" | "return" => Some(36),
        "tab" => Some(48),
        "space" => Some(49),
        "backspace" => Some(51),
        "escape" | "esc" => Some(53),
        "delete" | "forwarddelete" => Some(117),
        "home" => Some(115),
        "end" => Some(119),
        "pageup" => Some(116),
        "pagedown" => Some(121),
        "arrowleft" | "left" => Some(123),
        "arrowright" | "right" => Some(124),
        "arrowdown" | "down" => Some(125),
        "arrowup" | "up" => Some(126),
        "f1" => Some(122),
        "f2" => Some(120),
        "f3" => Some(99),
        "f4" => Some(118),
        "f5" => Some(96),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    let mut chars = name.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    const LETTERS: [u16; 26] = [
        0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16,
        6,
    ];
    const DIGITS: [u16; 10] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25];
    let c = c.to_ascii_lowercase();
    match c {
        'a'..='z' => Some(LETTERS[(c as u8 - b'a') as usize]),
        '0'..='9' => Some(DIGITS[(c as u8 - b'0') as usize]),
        '-' => Some(27),
        '=' | '+' => Some(24),
        '[' => Some(33),
        ']' => Some(30),
        ';' => Some(41),
        '\'' => Some(39),
        ',' => Some(43),
        '.' => Some(47),
        '/' => Some(44),
        '\\' => Some(42),
        '`' => Some(50),
        _ => None,
    }
}

/// A menu path as agents write it: `File > Export as PDF…`. Each part is
/// matched ignoring case, and `...` matches the `…` macOS menus use.
pub(crate) fn menu_path(text: &str) -> Result<Vec<String>, Error> {
    let parts: Vec<String> = text
        .split('>')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() < 2 {
        return Err(Error::BadMenuPath(text.to_string()));
    }
    Ok(parts)
}

fn menu_key(title: &str) -> String {
    title.replace("...", "…").trim().to_lowercase()
}

/// Walks the menu bar by title: menu bar item, its menu, then items and
/// submenus. AX lists menu items without opening the menu, so nothing
/// flashes on screen until the last item is pressed.
pub(crate) fn find_menu_item<N: Node>(menu_bar: N, path: &[String]) -> Result<N, Error> {
    let mut current = menu_bar;
    for (depth, part) in path.iter().enumerate() {
        let wanted = menu_key(part);
        let mut items = Vec::new();
        for kid in current.children()? {
            // A menu bar item or a submenu item holds its items inside one
            // AXMenu; look through it.
            if kid.info()?.ax_role == "AXMenu" {
                items.extend(kid.children()?);
            } else {
                items.push(kid);
            }
        }
        let mut titles = Vec::new();
        let mut found = None;
        for item in items {
            let title = item.info()?.title.unwrap_or_default();
            if menu_key(&title) == wanted {
                found = Some(item);
                break;
            }
            if !title.trim().is_empty() {
                titles.push(title);
            }
        }
        current = found.ok_or_else(|| Error::NoMenuItem {
            path: path[..=depth].join(" > "),
            choices: titles.join(", "),
        })?;
    }
    Ok(current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::fake::FakeNode as N;

    #[test]
    fn parses_the_three_target_forms() {
        assert_eq!(Target::parse("@a7").unwrap(), Target::Ref(7));
        assert_eq!(
            Target::parse(" 420, 260 ").unwrap(),
            Target::Point(420.0, 260.0)
        );
        assert_eq!(
            Target::parse(r#"button "Send now""#).unwrap(),
            Target::RoleName {
                role: "button".into(),
                name: "Send now".into()
            }
        );
        assert!(matches!(Target::parse("@e3"), Err(Error::BadTarget(_))));
        assert!(matches!(Target::parse("@ax"), Err(Error::BadTarget(_))));
        assert!(matches!(Target::parse("Send"), Err(Error::BadTarget(_))));
    }

    #[test]
    fn a_browser_ref_is_refused_with_a_hint() {
        let err = Target::parse("@e3").unwrap_err().to_string();
        assert!(err.contains("@a"), "{err}");
    }

    #[test]
    fn finds_the_nearest_whole_name_before_a_part() {
        let root = N::new("AXWindow", "W").kids(vec![
            N::new("AXGroup", "").kids(vec![N::new("AXButton", "Send")]),
            N::new("AXButton", "Send Later"),
        ]);
        let found = find_by_role_name(root, "button", "send", 100)
            .unwrap()
            .unwrap();
        assert_eq!(found.title(), "Send");

        let root = N::new("AXWindow", "W").kids(vec![N::new("AXButton", "Send Later")]);
        let found = find_by_role_name(root, "button", "later", 100)
            .unwrap()
            .unwrap();
        assert_eq!(found.title(), "Send Later");

        let root = N::new("AXWindow", "W").kids(vec![N::new("AXButton", "Send")]);
        assert!(
            find_by_role_name(root, "textbox", "Send", 100)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn an_empty_name_takes_the_first_of_that_role() {
        let filled = N::with(Info {
            ax_role: "AXTextArea".into(),
            value: Some("try 1".into()),
            ..Info::default()
        });
        let root = N::new("AXWindow", "W").kids(vec![N::new("AXButton", "Send"), filled]);
        let found = find_by_role_name(root, "textbox", "", 100)
            .unwrap()
            .unwrap();
        assert_eq!(found.0.info.value.as_deref(), Some("try 1"));
    }

    #[test]
    fn parses_keys_with_modifiers() {
        let key = Key::parse("cmd+shift+s").unwrap();
        assert_eq!(
            (key.code, key.cmd, key.shift, key.alt),
            (1, true, true, false)
        );
        assert_eq!(Key::parse("Enter").unwrap().code, 36);
        assert_eq!(Key::parse("Escape").unwrap().code, 53);
        assert_eq!(Key::parse("a").unwrap().code, 0);
        assert!(Key::parse("A").unwrap().shift);
        assert_eq!(Key::parse("cmd+1").unwrap().code, 18);
        assert_eq!(Key::parse("cmd++").unwrap().code, 24);
        assert!(Key::parse("ctrl+opt+ArrowLeft").unwrap().ctrl);
        assert!(matches!(Key::parse("hyper+a"), Err(Error::UnknownKey(_))));
        assert!(matches!(Key::parse("Launch"), Err(Error::UnknownKey(_))));
    }

    fn menu_bar() -> N {
        N::new("AXMenuBar", "").kids(vec![
            N::new("AXMenuBarItem", "Apple"),
            N::new("AXMenuBarItem", "File").kids(vec![N::new("AXMenu", "").kids(vec![
                N::new("AXMenuItem", "New"),
                N::new("AXMenuItem", "Save…"),
                N::new("AXMenuItem", "Export").kids(vec![
                    N::new("AXMenu", "").kids(vec![N::new("AXMenuItem", "PDF")]),
                ]),
            ])]),
        ])
    }

    #[test]
    fn walks_the_menu_by_title_with_three_dots_for_the_ellipsis() {
        let path = menu_path("file > save...").unwrap();
        assert_eq!(find_menu_item(menu_bar(), &path).unwrap().title(), "Save…");
        let path = menu_path("File > Export > PDF").unwrap();
        assert_eq!(find_menu_item(menu_bar(), &path).unwrap().title(), "PDF");
    }

    #[test]
    fn a_missing_menu_item_lists_what_is_there() {
        let path = menu_path("File > Print").unwrap();
        let err = find_menu_item(menu_bar(), &path).err().unwrap();
        assert_eq!(
            err.to_string(),
            "no menu item File > Print; there: New, Save…, Export"
        );
    }

    #[test]
    fn a_menu_path_needs_two_parts() {
        assert!(matches!(menu_path("Save"), Err(Error::BadMenuPath(_))));
        assert_eq!(menu_path(" Edit >Copy ").unwrap(), vec!["Edit", "Copy"]);
    }
}
