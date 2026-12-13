//! Pure text side of an app snapshot: AX roles mapped to the role words the
//! browser snapshot already uses, and one element turned into one line
//! (`button "Save" @a7`). No AX calls here, so it is tested on every target.

// Only the macOS AX side calls these. Elsewhere they are tested, not used.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

/// Maps an AX role (and subrole, when it says more) to a snapshot role.
pub(crate) fn role(ax_role: &str, ax_subrole: Option<&str>) -> String {
    let by_subrole = match ax_subrole {
        Some("AXSearchField") => Some("searchbox"),
        Some("AXTabButton") => Some("tab"),
        Some("AXSecureTextField") => Some("textbox"),
        _ => None,
    };
    let known = by_subrole.or(match ax_role {
        "AXButton" | "AXMenuButton" | "AXDisclosureTriangle" => Some("button"),
        "AXTextField" | "AXTextArea" | "AXSecureTextField" => Some("textbox"),
        "AXCheckBox" => Some("checkbox"),
        "AXRadioButton" => Some("radio"),
        "AXPopUpButton" | "AXComboBox" => Some("combobox"),
        "AXMenuItem" | "AXMenuBarItem" => Some("menuitem"),
        "AXMenu" => Some("menu"),
        "AXMenuBar" => Some("menubar"),
        "AXLink" => Some("link"),
        "AXSlider" => Some("slider"),
        "AXTabGroup" => Some("tablist"),
        "AXStaticText" => Some("text"),
        "AXImage" => Some("img"),
        "AXHeading" => Some("heading"),
        "AXTable" => Some("table"),
        "AXOutline" => Some("tree"),
        "AXRow" => Some("row"),
        "AXCell" => Some("cell"),
        "AXList" => Some("list"),
        "AXGroup" => Some("group"),
        "AXToolbar" => Some("toolbar"),
        "AXWindow" => Some("window"),
        "AXSheet" | "AXDialog" => Some("dialog"),
        _ => None,
    });
    match known {
        Some(word) => word.to_string(),
        None => ax_role.strip_prefix("AX").unwrap_or(ax_role).to_lowercase(),
    }
}

/// Roles whose line shows the current value, as in the browser.
const VALUE_ROLES: [&str; 4] = ["textbox", "searchbox", "combobox", "slider"];

/// What one element shows in a snapshot line.
#[derive(Debug, Default)]
pub(crate) struct Widget<'a> {
    pub role: &'a str,
    pub name: &'a str,
    /// The ref number; the line writes it as `@a<n>`.
    pub reference: u32,
    pub value: Option<&'a str>,
    pub password: bool,
    pub checked: bool,
    pub disabled: bool,
    pub expanded: bool,
}

/// One snapshot line, in the same shape as the browser's `widgetLine`.
pub(crate) fn widget_line(widget: &Widget) -> String {
    let mut line = format!(
        "{} \"{}\" @a{}",
        widget.role,
        clean(widget.name, 80),
        widget.reference
    );
    if widget.password {
        line.push_str(" (password)");
    } else if let Some(value) = widget
        .value
        .filter(|v| !v.is_empty() && VALUE_ROLES.contains(&widget.role))
    {
        line.push_str(&format!(" = \"{}\"", clean(value, 40)));
    }
    for (on, flag) in [
        (widget.checked, " [checked]"),
        (widget.disabled, " [disabled]"),
        (widget.expanded, " [expanded]"),
    ] {
        if on {
            line.push_str(flag);
        }
    }
    line
}

/// Collapses whitespace and caps the length at `max` characters, with an
/// ellipsis as the last one, as the browser's `clean` does.
pub(crate) fn clean(text: &str, max: usize) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if joined.chars().count() <= max {
        return joined;
    }
    let mut cut: String = joined.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_common_ax_roles_to_browser_words() {
        assert_eq!(role("AXButton", None), "button");
        assert_eq!(role("AXTextField", None), "textbox");
        assert_eq!(role("AXTextArea", None), "textbox");
        assert_eq!(role("AXCheckBox", None), "checkbox");
        assert_eq!(role("AXPopUpButton", None), "combobox");
        assert_eq!(role("AXMenuItem", None), "menuitem");
        assert_eq!(role("AXStaticText", None), "text");
        assert_eq!(role("AXSheet", None), "dialog");
    }

    #[test]
    fn subrole_wins_when_it_is_more_precise() {
        assert_eq!(role("AXTextField", Some("AXSearchField")), "searchbox");
        assert_eq!(role("AXRadioButton", Some("AXTabButton")), "tab");
        assert_eq!(role("AXButton", Some("AXCloseButton")), "button");
    }

    #[test]
    fn unknown_role_drops_the_ax_prefix_and_lowercases() {
        assert_eq!(role("AXLevelIndicator", None), "levelindicator");
        assert_eq!(role("Custom", None), "custom");
    }

    #[test]
    fn writes_a_button_like_the_browser_does() {
        let line = widget_line(&Widget {
            role: "button",
            name: "Save",
            reference: 7,
            ..Widget::default()
        });
        assert_eq!(line, r#"button "Save" @a7"#);
    }

    #[test]
    fn writes_value_and_flags_in_browser_order() {
        let line = widget_line(&Widget {
            role: "textbox",
            name: "To",
            reference: 3,
            value: Some("anna@example.com"),
            disabled: true,
            ..Widget::default()
        });
        assert_eq!(line, r#"textbox "To" @a3 = "anna@example.com" [disabled]"#);

        let line = widget_line(&Widget {
            role: "checkbox",
            name: "Bold",
            reference: 9,
            checked: true,
            expanded: true,
            ..Widget::default()
        });
        assert_eq!(line, r#"checkbox "Bold" @a9 [checked] [expanded]"#);
    }

    #[test]
    fn never_shows_a_password_value() {
        let line = widget_line(&Widget {
            role: "textbox",
            name: "Password",
            reference: 2,
            value: Some("hunter2"),
            password: true,
            ..Widget::default()
        });
        assert_eq!(line, r#"textbox "Password" @a2 (password)"#);
    }

    #[test]
    fn value_only_shows_on_roles_that_hold_one() {
        let line = widget_line(&Widget {
            role: "button",
            name: "Send",
            reference: 1,
            value: Some("ignored"),
            ..Widget::default()
        });
        assert_eq!(line, r#"button "Send" @a1"#);
    }

    #[test]
    fn cleans_names_and_values() {
        assert_eq!(clean("  Re:\n  lunch\tplan ", 80), "Re: lunch plan");
        assert_eq!(clean("abcdef", 4), "abc…");
        assert_eq!(clean("αβγδεζ", 4), "αβγ…");
        let line = widget_line(&Widget {
            role: "textbox",
            name: "Body",
            reference: 4,
            value: Some(&"x".repeat(60)),
            ..Widget::default()
        });
        assert_eq!(
            line,
            format!(r#"textbox "Body" @a4 = "{}…""#, "x".repeat(39))
        );
    }
}
