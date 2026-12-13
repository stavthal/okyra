//! The macOS side: AX calls, app lookup, and the worker's state.

mod apps;
mod ax;
mod input;
mod observe;
mod session;

pub use ax::{AxElement, ask_for_trust, is_trusted};
pub(crate) use session::State;

use crate::Error;

pub(crate) fn ensure_supported() -> Result<(), Error> {
    Ok(())
}
