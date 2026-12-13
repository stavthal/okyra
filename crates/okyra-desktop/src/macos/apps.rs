//! Finding a running app by the name a person uses for it.

use objc2_app_kit::{NSRunningApplication, NSWorkspace};

use crate::Error;

/// A running app okyra can drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunningApp {
    pub pid: i32,
    pub name: String,
    pub bundle_id: String,
}

/// Every app with a name and a bundle id, as the Dock knows them.
pub(crate) fn running() -> Vec<RunningApp> {
    let apps = NSWorkspace::sharedWorkspace().runningApplications();
    apps.iter()
        .filter_map(|app| {
            Some(RunningApp {
                pid: app.processIdentifier(),
                name: app.localizedName()?.to_string(),
                bundle_id: app.bundleIdentifier()?.to_string(),
            })
        })
        .collect()
}

/// The running app called `wanted`: its name in any case, or its bundle id.
pub(crate) fn find(wanted: &str) -> Result<RunningApp, Error> {
    pick(running(), wanted).ok_or_else(|| Error::AppNotRunning(wanted.to_string()))
}

/// Whether the app draws its window with a Chromium web engine, read from
/// the frameworks in its bundle. Such apps build their AX tree only when
/// asked, and some (WebView2 in Teams) answer only the VoiceOver switch.
pub(crate) fn embeds_web_engine(pid: i32) -> bool {
    let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) else {
        return false;
    };
    let Some(bundle) = app.bundleURL().and_then(|url| url.path()) else {
        return false;
    };
    let frameworks = std::path::Path::new(&bundle.to_string()).join("Contents/Frameworks");
    let Ok(entries) = std::fs::read_dir(frameworks) else {
        return false;
    };
    entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .any(|name| is_web_engine(&name))
}

/// Whether a framework in an app bundle is a Chromium web engine: WebView2
/// (Teams, Outlook), Electron, or the Chromium Embedded Framework (Spotify).
fn is_web_engine(framework: &str) -> bool {
    const ENGINES: [&str; 3] = [
        "MSWebView2.framework",
        "Electron Framework.framework",
        "Chromium Embedded Framework.framework",
    ];
    ENGINES
        .iter()
        .any(|engine| engine.eq_ignore_ascii_case(framework))
}

fn pick(apps: Vec<RunningApp>, wanted: &str) -> Option<RunningApp> {
    let wanted = wanted.trim();
    let strip = |s: &str| s.trim_end_matches(".app").to_lowercase();
    apps.iter()
        .find(|a| a.bundle_id.eq_ignore_ascii_case(wanted))
        .or_else(|| apps.iter().find(|a| strip(&a.name) == strip(wanted)))
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(pid: i32, name: &str, bundle_id: &str) -> RunningApp {
        RunningApp {
            pid,
            name: name.into(),
            bundle_id: bundle_id.into(),
        }
    }

    #[test]
    fn picks_by_name_in_any_case_or_by_bundle_id() {
        let apps = vec![
            app(1, "Mail", "com.apple.mail"),
            app(2, "TextEdit", "com.apple.TextEdit"),
        ];
        assert_eq!(pick(apps.clone(), "textedit").map(|a| a.pid), Some(2));
        assert_eq!(pick(apps.clone(), "TextEdit.app").map(|a| a.pid), Some(2));
        assert_eq!(pick(apps.clone(), "com.apple.mail").map(|a| a.pid), Some(1));
        assert_eq!(pick(apps, "Notes"), None);
    }

    #[test]
    fn knows_chromium_web_engines_by_their_framework() {
        assert!(is_web_engine("MSWebView2.framework"));
        assert!(is_web_engine("Electron Framework.framework"));
        assert!(is_web_engine("Chromium Embedded Framework.framework"));
        assert!(!is_web_engine("Sparkle.framework"));
        assert!(!is_web_engine("AppCenter.framework"));
        assert!(!is_web_engine("libSlimCoreWebview2.dylib"));
    }

    #[test]
    fn native_apps_have_no_web_engine() {
        let finder = running()
            .into_iter()
            .find(|a| a.bundle_id == "com.apple.finder")
            .expect("the Finder runs");
        assert!(!embeds_web_engine(finder.pid));
        assert!(!embeds_web_engine(-1));
    }

    #[test]
    fn this_mac_lists_running_apps() {
        // The Finder runs whenever someone is logged in.
        assert!(running().iter().any(|a| a.bundle_id == "com.apple.finder"));
    }
}
