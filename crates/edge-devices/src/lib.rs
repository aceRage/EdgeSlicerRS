//! The connections to printers, without a window and without the slicing
//! engine: what a printer can show and be told on its Device page
//! ([`device`]), sending to print hosts ([`hosts`]), the Snapmaker account
//! ([`snapmaker`]), Bambu Lab printers through the UltraNet bridge
//! ([`ultranet`]) and where passwords are kept ([`secrets`]). A copy of the
//! app that an agent drives reaches none of them ([`test_mode`]).
//!
//! The desktop app and the phone hub both use it. Nothing here looks for a
//! printer or speaks to one unless it is asked to.

pub mod desk;
pub mod device;
pub mod hosts;
pub mod secrets;
pub mod snapmaker;
pub mod test_mode;
pub mod ultranet;
pub mod web;
pub mod words;

/// Whether this is built for tests, its own or (with the feature `mock`) of
/// a program that uses it: mock printers on 127.0.0.1 are taken, the
/// system's keychain and the network's announcements are not.
pub const MOCKED: bool = cfg!(any(test, feature = "mock"));
