//! Which apps okyra may drive. Pure rules, tested on every target.
//!
//! - A hard denylist no flag lifts: password managers, the keychain,
//!   System Settings, terminals, and okyra's own helper.
//! - An allowlist per agent (`OKYRA_APPS=Mail,Notes`): when given, every
//!   other app is refused.
//! - An off switch: `okyra desktop off` stops every desktop action until
//!   `okyra desktop on`.

// Only the macOS worker applies the rules. Elsewhere they are tested, not used.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::PathBuf;

use crate::Error;

/// Bundle ids okyra never drives. System Settings is denied whole, not
/// only its Privacy and Security panes: a pane can be reached from any
/// other in one click.
/// Names too, so `open` refuses before it starts the app.
const DENIED: [(&str, &str); 13] = [
    ("com.apple.keychainaccess", "Keychain Access"),
    ("com.apple.Passwords", "Passwords"),
    ("com.apple.systempreferences", "System Settings"),
    ("com.apple.Terminal", "Terminal"),
    ("com.googlecode.iterm2", "iTerm"),
    ("com.mitchellh.ghostty", "Ghostty"),
    ("dev.warp.Warp-Stable", "Warp"),
    ("com.1password.1password", "1Password"),
    ("com.agilebits.onepassword7", "1Password 7"),
    ("com.bitwarden.desktop", "Bitwarden"),
    ("com.lastpass.LastPass", "LastPass"),
    ("com.dashlane.dashlanephonefinal", "Dashlane"),
    ("net.sthlabs.okyra.helper", "Okyra Helper"),
];

/// Checks one app against the rules, by its name and bundle id.
pub(crate) fn check(name: &str, bundle_id: &str, allow: Option<&[String]>) -> Result<(), Error> {
    let bare = name.trim().trim_end_matches(".app");
    if DENIED
        .iter()
        .any(|(id, n)| id.eq_ignore_ascii_case(bundle_id) || n.eq_ignore_ascii_case(bare))
    {
        return Err(Error::Denied(name.to_string()));
    }
    if let Some(allow) = allow {
        let named = |a: &String| {
            let a = a.trim().trim_end_matches(".app");
            a.eq_ignore_ascii_case(name) || a.eq_ignore_ascii_case(bundle_id)
        };
        if !allow.iter().any(named) {
            return Err(Error::NotAllowed {
                app: name.to_string(),
                allowed: allow.join(", "),
            });
        }
    }
    Ok(())
}

/// The allowlist from `OKYRA_APPS`, comma separated. Unset or empty means
/// no allowlist.
pub fn allow_from_env() -> Option<Vec<String>> {
    parse_allow(&std::env::var("OKYRA_APPS").ok()?)
}

fn parse_allow(text: &str) -> Option<Vec<String>> {
    let apps: Vec<String> = text
        .split(',')
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .collect();
    (!apps.is_empty()).then_some(apps)
}

/// The file whose presence turns desktop control off for every agent.
pub fn off_switch() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("okyra/desktop-off"))
}

/// Fails when the off switch is set.
pub(crate) fn ensure_on() -> Result<(), Error> {
    match off_switch() {
        Some(path) if path.exists() => Err(Error::Off),
        _ => Ok(()),
    }
}

/// Turns desktop control on or off for every agent on this Mac.
pub fn set_on(on: bool) -> std::io::Result<PathBuf> {
    let path = off_switch().ok_or_else(|| std::io::Error::other("no home folder"))?;
    if on {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    } else {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(
            &path,
            "desktop control is off; okyra desktop on turns it back on\n",
        )?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_managers_and_terminals_are_always_refused() {
        for (name, id) in [
            ("1Password", "com.1password.1password"),
            ("Keychain Access", "com.apple.keychainaccess"),
            ("System Settings", "com.apple.systempreferences"),
            ("Terminal", "com.apple.Terminal"),
            ("Okyra Helper", "net.sthlabs.okyra.helper"),
        ] {
            let allow = vec![name.to_string()];
            let err = check(name, id, Some(&allow)).unwrap_err();
            assert_eq!(err, Error::Denied(name.into()), "{name}");
        }
        // Before an app runs only its name is known; that is enough.
        assert_eq!(
            check("Terminal.app", "", None),
            Err(Error::Denied("Terminal.app".into()))
        );
        assert!(
            Error::Denied("Terminal".into())
                .to_string()
                .contains("never drives Terminal")
        );
    }

    #[test]
    fn the_allowlist_names_apps_by_name_or_bundle_id() {
        let allow = parse_allow(" Mail, com.apple.Notes ,,").unwrap();
        assert_eq!(check("Mail", "com.apple.mail", Some(&allow)), Ok(()));
        assert_eq!(check("Notes", "com.apple.Notes", Some(&allow)), Ok(()));
        let err = check("Finder", "com.apple.finder", Some(&allow)).unwrap_err();
        assert_eq!(
            err.to_string(),
            "Finder is not in this agent's OKYRA_APPS (Mail, com.apple.Notes)"
        );
        assert_eq!(check("Finder", "com.apple.finder", None), Ok(()));
        assert_eq!(parse_allow("  "), None);
    }
}
