//! The one place that calls the Accessibility API. Every `unsafe` block in
//! the crate lives here or in `input.rs` (CGEvent), each with its `SAFETY:`
//! reason. The rest of the crate only sees [`AxElement`] and safe methods.
//!
//! AX calls are blocking IPC into the target app. Callers keep every
//! [`AxElement`] on one thread (the worker of the next commit); the type is
//! not `Send`, so the compiler holds that line.

use std::ffi::c_void;
use std::ptr::NonNull;

use objc2_application_services::{
    AXError, AXIsProcessTrusted, AXIsProcessTrustedWithOptions, AXUIElement, AXValue, AXValueType,
};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGSize,
};

use crate::Error;
use crate::tree::{Info, Node};

/// A label or state read that failed with the generic AX failure (-25200)
/// reads as missing: some apps answer it for one attribute of one element,
/// and that must not sink a whole snapshot. Other errors still fail.
fn soft<T>(read: Result<Option<T>, Error>) -> Result<Option<T>, Error> {
    match read {
        Err(Error::Ax(-25200)) => Ok(None),
        other => other,
    }
}

/// Whether this process holds the Accessibility permission.
pub fn is_trusted() -> bool {
    // SAFETY: takes no arguments and only reads this process's TCC state.
    unsafe { AXIsProcessTrusted() }
}

/// Asks macOS to list this process under Accessibility and show its
/// prompt, when the grant is missing. The person still flips the switch.
pub fn ask_for_trust() -> bool {
    let key = CFString::from_static_str("AXTrustedCheckOptionPrompt");
    let options = CFDictionary::from_slices(&[&*key], &[CFBoolean::new(true)]);
    // SAFETY: a valid dictionary with a CFString key and CFBoolean value,
    // the shape AXIsProcessTrustedWithOptions documents.
    unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) }
}

/// One element of an app's interface. Owns a retained `AXUIElementRef`;
/// dropping it releases that reference. A clone retains the same element.
#[derive(Clone)]
pub struct AxElement(CFRetained<AXUIElement>);

/// How long one AX call into an app may block. A frozen app then fails
/// fast with [`Error::NotResponding`] instead of holding the worker.
pub const MESSAGING_TIMEOUT_SECS: f32 = 1.5;

impl AxElement {
    /// The app with this pid, with [`MESSAGING_TIMEOUT_SECS`] already set.
    /// Use this, not [`AxElement::application`], for any app okyra drives.
    pub fn open_app(pid: i32) -> Result<Self, Error> {
        let app = Self::application(pid);
        app.set_timeout(MESSAGING_TIMEOUT_SECS)?;
        // Electron and Chromium apps (Slack, VS Code, Discord) build their
        // AX tree only when asked. Native apps refuse the attribute, which
        // is fine: the error is dropped.
        let _ = app.set_flag("AXManualAccessibility", true);
        // A native shell around a web engine (WebView2 in Teams) ignores
        // that and answers only VoiceOver's switch. Native apps never get
        // it: it can slow their window animations.
        if super::apps::embeds_web_engine(pid) {
            let _ = app.set_flag("AXEnhancedUserInterface", true);
        }
        Ok(app)
    }

    /// The top element of the app with this process id. A pid with no app
    /// still gives an element; its reads then fail with an AX error.
    pub fn application(pid: i32) -> Self {
        // SAFETY: AXUIElementCreateApplication accepts any pid and returns a
        // new element at +1, which the binding wraps in CFRetained.
        Self(unsafe { AXUIElement::new_application(pid) })
    }

    /// How long a call into this app may block before it fails with
    /// [`Error::NotResponding`]. Set on the application element, it covers
    /// every element of that app.
    pub fn set_timeout(&self, seconds: f32) -> Result<(), Error> {
        // SAFETY: `self.0` is a live element; the call only stores a number.
        let code = unsafe { self.0.set_messaging_timeout(seconds) };
        match code {
            AXError::Success => Ok(()),
            other => Err(Error::from_ax(other.0)),
        }
    }

    /// The raw value of one attribute, or `None` when the element has no
    /// such attribute or no value for it.
    fn value(&self, attribute: &str) -> Result<Option<CFRetained<CFType>>, Error> {
        let name = CFString::from_str(attribute);
        let mut out: *const CFType = std::ptr::null();
        // SAFETY: `out` is a valid place for one pointer and lives across the
        // call. On success AX writes a value it has retained for us (the Copy
        // rule), so taking it with `from_raw` below balances that retain.
        let code = unsafe { self.0.copy_attribute_value(&name, NonNull::from(&mut out)) };
        match code {
            AXError::Success => Ok(NonNull::new(out.cast_mut()).map(|ptr| {
                // SAFETY: a non null +1 CF object written by AX, see above.
                unsafe { CFRetained::from_raw(ptr) }
            })),
            AXError::NoValue | AXError::AttributeUnsupported => Ok(None),
            other => Err(Error::from_ax(other.0)),
        }
    }

    /// A text attribute such as `AXRole` or `AXTitle`. A value of another
    /// type reads as `None`.
    pub fn string(&self, attribute: &str) -> Result<Option<String>, Error> {
        Ok(self
            .value(attribute)?
            .and_then(|v| v.downcast::<CFString>().ok())
            .map(|s| s.to_string()))
    }

    /// A yes or no attribute such as `AXEnabled`. Missing reads as `None`.
    pub fn flag(&self, attribute: &str) -> Result<Option<bool>, Error> {
        Ok(self
            .value(attribute)?
            .and_then(|v| v.downcast::<CFBoolean>().ok())
            .map(|b| b.as_bool()))
    }

    /// The elements under this one (`AXChildren`). Entries that are not
    /// elements are skipped.
    pub fn children(&self) -> Result<Vec<AxElement>, Error> {
        let Some(array) = self
            .value("AXChildren")?
            .and_then(|v| v.downcast::<CFArray>().ok())
        else {
            return Ok(Vec::new());
        };
        // SAFETY: every entry of a CFArray is a CF object, so viewing the
        // untyped array as an array of CFType is sound.
        let array: &CFArray<CFType> = unsafe { array.cast_unchecked() };
        Ok(array
            .iter()
            .filter_map(|item| item.downcast::<AXUIElement>().ok())
            .map(AxElement)
            .collect())
    }

    /// One element attribute, such as `AXFocusedWindow`.
    pub fn element(&self, attribute: &str) -> Result<Option<AxElement>, Error> {
        Ok(self
            .value(attribute)?
            .and_then(|v| v.downcast::<AXUIElement>().ok())
            .map(AxElement))
    }

    /// The attributes a snapshot line needs, read once. A secure field's
    /// value is never read, not even to drop it later.
    pub(crate) fn info(&self) -> Result<Info, Error> {
        let mut info = Info {
            ax_role: self.string("AXRole")?.unwrap_or_default(),
            subrole: soft(self.string("AXSubrole"))?,
            title: soft(self.string("AXTitle"))?,
            description: soft(self.string("AXDescription"))?,
            enabled: soft(self.flag("AXEnabled"))?,
            expanded: soft(self.flag("AXExpanded"))?,
            selected: soft(self.flag("AXSelected"))?,
            value: None,
        };
        if !info.is_secure() {
            info.value = soft(self.text_value())?;
        }
        Ok(info)
    }

    /// `AXValue` as text: a string as it is, a number (a checkbox's 0 or 1,
    /// a slider's level) written out.
    fn text_value(&self) -> Result<Option<String>, Error> {
        let Some(value) = self.value("AXValue")? else {
            return Ok(None);
        };
        let value = match value.downcast::<CFString>() {
            Ok(text) => return Ok(Some(text.to_string())),
            Err(other) => other,
        };
        Ok(value
            .downcast::<CFNumber>()
            .ok()
            .and_then(|n| n.as_f64())
            .map(|n| {
                if n.fract() == 0.0 {
                    format!("{}", n as i64)
                } else {
                    format!("{n}")
                }
            }))
    }
}

impl AxElement {
    /// The element itself, for an AX call that takes one (AXObserver).
    pub(crate) fn raw(&self) -> &AXUIElement {
        &self.0
    }

    /// Runs an AX action such as `AXPress` or `AXRaise`.
    pub fn perform(&self, action: &str) -> Result<(), Error> {
        let name = CFString::from_str(action);
        // SAFETY: `self.0` is a live element and `name` lives across the call.
        let code = unsafe { self.0.perform_action(&name) };
        check(code)
    }

    /// Whether an agent may set this attribute (`AXValue` of a field).
    pub fn settable(&self, attribute: &str) -> Result<bool, Error> {
        let name = CFString::from_str(attribute);
        let mut out: u8 = 0;
        // SAFETY: `out` is a valid place for one Boolean during the call.
        let code = unsafe {
            self.0
                .is_attribute_settable(&name, NonNull::from(&mut out).cast())
        };
        match code {
            AXError::Success => Ok(out != 0),
            AXError::AttributeUnsupported | AXError::NoValue => Ok(false),
            other => Err(Error::from_ax(other.0)),
        }
    }

    /// Sets a text attribute, such as `AXValue`.
    pub fn set_string(&self, attribute: &str, value: &str) -> Result<(), Error> {
        let name = CFString::from_str(attribute);
        let value = CFString::from_str(value);
        // SAFETY: both CF objects live across the call; AX copies the value.
        check(unsafe { self.0.set_attribute_value(&name, &value) })
    }

    /// Sets a yes or no attribute, such as `AXFocused`.
    pub fn set_flag(&self, attribute: &str, on: bool) -> Result<(), Error> {
        let name = CFString::from_str(attribute);
        // SAFETY: as above; the CFBoolean constants live for the process.
        check(unsafe { self.0.set_attribute_value(&name, CFBoolean::new(on)) })
    }

    /// The element's box on screen as (x, y, width, height) in points,
    /// from `AXPosition` and `AXSize`.
    pub fn frame(&self) -> Result<Option<(f64, f64, f64, f64)>, Error> {
        let (Some(position), Some(size)) = (self.value("AXPosition")?, self.value("AXSize")?)
        else {
            return Ok(None);
        };
        let mut point = CGPoint::new(0.0, 0.0);
        let mut extent = CGSize::new(0.0, 0.0);
        let read = |value: CFRetained<CFType>, kind: AXValueType, out: NonNull<c_void>| {
            value.downcast::<AXValue>().ok().is_some_and(|v| {
                // SAFETY: `out` points at a CGPoint or CGSize matching `kind`,
                // and AXValueGetValue checks the type before writing.
                unsafe { v.value(kind, out) }
            })
        };
        let ok = read(
            position,
            AXValueType::CGPoint,
            NonNull::from(&mut point).cast(),
        ) && read(size, AXValueType::CGSize, NonNull::from(&mut extent).cast());
        Ok(ok.then_some((point.x, point.y, extent.width, extent.height)))
    }
}

fn check(code: AXError) -> Result<(), Error> {
    match code {
        AXError::Success => Ok(()),
        other => Err(Error::from_ax(other.0)),
    }
}

impl Node for AxElement {
    fn info(&self) -> Result<Info, Error> {
        AxElement::info(self)
    }
    fn children(&self) -> Result<Vec<Self>, Error> {
        AxElement::children(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pid no process can have, so the element is dead from the start.
    const NO_SUCH_PID: i32 = 999_999;

    #[test]
    fn a_label_that_fails_to_read_counts_as_missing() {
        // TextEdit answers AXDescription with -25200 on one element of a
        // new document (macOS 26.6, 2026-11-23); the snapshot must go on.
        assert_eq!(soft::<String>(Err(Error::Ax(-25200))), Ok(None));
        assert_eq!(soft(Ok(Some(true))), Ok(Some(true)));
        // A hung app still fails the read.
        assert_eq!(
            soft::<bool>(Err(Error::NotResponding)),
            Err(Error::NotResponding)
        );
    }

    #[test]
    fn dead_pid_gives_an_error_not_a_crash() {
        let element = AxElement::application(NO_SUCH_PID);
        let read = element.string("AXRole");
        // Seen on macOS 26.6.2 without the grant: -25204 (CannotComplete),
        // as AX cannot reach the pid. Other setups may say APIDisabled or
        // InvalidUIElement. Each is a typed error, never a crash or a value.
        assert!(
            matches!(
                read,
                Err(Error::NotResponding | Error::NotTrusted | Error::ElementGone)
            ),
            "{read:?}"
        );
    }

    #[test]
    fn opening_an_app_sets_the_timeout_even_before_it_answers() {
        // Seen on macOS 26.6.2: setting the timeout succeeds for any pid.
        assert!(AxElement::open_app(NO_SUCH_PID).is_ok());
    }

    #[test]
    fn many_elements_drop_without_leaking_or_crashing() {
        for _ in 0..1_000 {
            drop(AxElement::application(NO_SUCH_PID));
        }
    }

    /// Run by hand with the Accessibility grant and TextEdit open:
    /// `cargo test -p okyra-desktop -- --ignored --nocapture reads_textedit`
    #[test]
    #[ignore = "needs the Accessibility grant and a running TextEdit"]
    fn reads_textedit() {
        assert!(is_trusted(), "grant Accessibility to the test runner first");
        let out = std::process::Command::new("pgrep")
            .args(["-x", "TextEdit"])
            .output()
            .expect("pgrep runs");
        let pid: i32 = String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .expect("TextEdit is running")
            .trim()
            .parse()
            .expect("pid is a number");
        let app = AxElement::open_app(pid).expect("timeout set");
        assert_eq!(
            app.string("AXRole").unwrap().as_deref(),
            Some("AXApplication")
        );
        let kids = app.children().unwrap();
        assert!(!kids.is_empty(), "TextEdit has a menu bar at least");
        for kid in &kids {
            println!("{:?}", kid.info().unwrap());
        }
    }
}
