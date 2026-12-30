//! The Snapmaker account and the U1s bound to it: the sign-in page and the
//! only host it may show ([`account`]), and what the account's service is
//! asked ([`service`]).
//!
//! The sign-in is the reference's (`GUI/WebSMUserLoginDialog.cpp`,
//! `Utils/SnapmakerSilentLogin.cpp`, `GUI/GUI_App.cpp`). What the service is
//! asked for the account's printers is what Snapmaker's bundled device page
//! asks (`resources/web/flutter_web`): the addresses and the fields, read
//! there; none of its code is here.
//!
//! No Tauri here: the window is made in `main.rs` from what [`account`]
//! says, so that all of it is tested without a window.

pub mod account;
pub mod broker;
#[cfg(any(test, feature = "mock"))]
pub mod mock;
pub mod mqtt;
pub mod send;
pub mod service;
