//! Browser session for okyra: one browser, many labelled pages, agent shaped
//! actions. The daemon owns one `Session`; every front end (CLI, MCP) reaches
//! it through the daemon.

mod action;
mod dialog;
mod download;
mod error;
mod filter;
mod intercept;
mod logs;
mod page;
mod plan;
mod read;
mod registry;
mod session;
mod settle;
mod surface;
mod upload;

pub use action::{Action, DialogAnswer, EachOpen, Ready, StatusState, Until, UploadVia, is_url};
pub use error::{Error, Result};
pub use filter::{Blocklist, Decision, Filter, Lists, Profile, RequestInfo};
pub use okyra_cdp as cdp;
pub use page::Page;
pub use plan::{Plan, PlanResult, Step, StepFailure};
pub use session::{HEALTH_TIMEOUT, Link, Session, SessionOptions};
pub use surface::BrowserTarget;
