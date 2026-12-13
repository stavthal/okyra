//! Every target but macOS: no Accessibility API, so every call refuses.

use crate::{AppAction, Error};

pub(crate) fn ensure_supported() -> Result<(), Error> {
    Err(Error::Unsupported)
}

#[derive(Default)]
pub(crate) struct State;

impl State {
    pub(crate) fn run(
        &mut self,
        _app: &str,
        _action: AppAction,
        _allow: Option<&[String]>,
    ) -> Result<String, Error> {
        Err(Error::Unsupported)
    }
}

pub fn is_trusted() -> bool {
    false
}

pub fn ask_for_trust() -> bool {
    false
}
