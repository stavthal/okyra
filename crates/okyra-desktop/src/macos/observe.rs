//! AXObserver: the app tells okyra when its interface changes, so okyra
//! waits exactly as long as the app is busy instead of sleeping.

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::time::Instant;

use objc2_application_services::{AXError, AXObserver, AXUIElement};
use objc2_core_foundation::{CFRetained, CFRunLoop, CFString, kCFRunLoopDefaultMode};

use super::ax::AxElement;
use crate::Error;
use crate::settle::{Quiet, Rule, Step};

/// What a person would see change.
const NOTIFICATIONS: [&str; 9] = [
    "AXValueChanged",
    "AXUIElementDestroyed",
    "AXCreated",
    "AXFocusedUIElementChanged",
    "AXFocusedWindowChanged",
    "AXWindowCreated",
    "AXTitleChanged",
    "AXLayoutChanged",
    "AXSelectedChildrenChanged",
];

unsafe extern "C-unwind" fn on_change(
    _observer: NonNull<AXObserver>,
    _element: NonNull<AXUIElement>,
    _name: NonNull<CFString>,
    refcon: *mut c_void,
) {
    // SAFETY: refcon is the `Cell<u32>` that `settle` keeps alive until it
    // has removed this observer's source from the run loop, and the
    // callback only runs inside `settle`'s own run loop calls.
    let count = unsafe { &*(refcon as *const Cell<u32>) };
    count.set(count.get() + 1);
}

/// Waits until the app at `pid` is quiet by `rule`. Runs the worker
/// thread's CFRunLoop while it waits, so it must be called on that thread.
pub(crate) fn settle(pid: i32, app: &AxElement, rule: Rule) -> Result<Step, Error> {
    let mut raw: *mut AXObserver = std::ptr::null_mut();
    // SAFETY: `on_change` matches AXObserverCallback, `raw` is a valid out
    // pointer, and on success it holds an observer at +1.
    let code = unsafe { AXObserver::create(pid, Some(on_change), NonNull::from(&mut raw)) };
    if code != AXError::Success {
        return Err(Error::from_ax(code.0));
    }
    // SAFETY: a non null +1 observer from AXObserverCreate.
    let observer: CFRetained<AXObserver> =
        unsafe { CFRetained::from_raw(NonNull::new(raw).ok_or(Error::Ax(code.0))?) };

    let count = Cell::new(0u32);
    let refcon = &count as *const Cell<u32> as *mut c_void;
    for name in NOTIFICATIONS {
        let name = CFString::from_str(name);
        // SAFETY: both objects are live; refcon outlives the observer's
        // source on the run loop (removed below before `count` drops).
        // An app may refuse some notifications; the others still count.
        let _ = unsafe { observer.add_notification(app.raw(), &name, refcon) };
    }

    let run_loop = CFRunLoop::current().ok_or(Error::Ax(-25200))?;
    // SAFETY: a live observer; the source is retained for us.
    let source = unsafe { observer.run_loop_source() };
    // SAFETY: the mode constant is a static CFString.
    let mode = unsafe { kCFRunLoopDefaultMode };
    run_loop.add_source(Some(&source), mode);

    let mut quiet = Quiet::new(rule, Instant::now());
    let mut seen = 0;
    let step = loop {
        match quiet.step(Instant::now()) {
            Step::Wait(wait) => {
                CFRunLoop::run_in_mode(mode, wait.as_secs_f64(), true);
                let now_seen = count.get();
                if now_seen != seen {
                    seen = now_seen;
                    quiet.event(Instant::now());
                }
            }
            done => break done,
        }
    };
    run_loop.remove_source(Some(&source), mode);
    Ok(step)
}
