//! Synthetic mouse and key events (CGEvent), the fallback when an element
//! has no AX action, and the only way to press keys.

use std::thread;
use std::time::Duration;

use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton};

use crate::Error;
use crate::target::Key;

/// Brings the app with this pid to the front, as a click needs.
pub(crate) fn activate(pid: i32) {
    if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
        app.activateWithOptions(NSApplicationActivationOptions::empty());
        // The window server needs a moment before clicks land in the app.
        thread::sleep(Duration::from_millis(120));
    }
}

/// A left click at a point on screen, in points.
pub(crate) fn click(x: f64, y: f64) -> Result<(), Error> {
    let at = CGPoint::new(x, y);
    for kind in [CGEventType::LeftMouseDown, CGEventType::LeftMouseUp] {
        let event = CGEvent::new_mouse_event(None, kind, at, CGMouseButton::Left)
            .ok_or(Error::InputFailed)?;
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event));
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// One key with its modifiers, sent to the app with this pid.
pub(crate) fn key(pid: i32, key: Key) -> Result<(), Error> {
    let mut flags = CGEventFlags::empty();
    for (on, flag) in [
        (key.cmd, CGEventFlags::MaskCommand),
        (key.shift, CGEventFlags::MaskShift),
        (key.alt, CGEventFlags::MaskAlternate),
        (key.ctrl, CGEventFlags::MaskControl),
    ] {
        if on {
            flags |= flag;
        }
    }
    for down in [true, false] {
        let event = CGEvent::new_keyboard_event(None, key.code, down).ok_or(Error::InputFailed)?;
        CGEvent::set_flags(Some(&event), flags);
        CGEvent::post_to_pid(pid, Some(&event));
        thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}

/// Types text as key events carrying the characters themselves, so any
/// script and emoji work whatever the keyboard layout.
pub(crate) fn type_text(pid: i32, text: &str) -> Result<(), Error> {
    let units: Vec<u16> = text.encode_utf16().collect();
    // Up to 20 UTF-16 units per event is what macOS accepts reliably.
    for chunk in units.chunks(20) {
        for down in [true, false] {
            let event = CGEvent::new_keyboard_event(None, 0, down).ok_or(Error::InputFailed)?;
            // SAFETY: `chunk` is a live slice of UTF-16 units of this length.
            unsafe {
                CGEvent::keyboard_set_unicode_string(Some(&event), chunk.len() as _, chunk.as_ptr())
            };
            CGEvent::post_to_pid(pid, Some(&event));
        }
        thread::sleep(Duration::from_millis(8));
    }
    Ok(())
}
