//! Printing to Bambu Lab printers on the local network through UltraNet,
//! the owner's own network plug-in, run as a separate process (the
//! bridge). ULTRANET_BRIDGE.md is the contract; this is the app's side of
//! it. Nothing here runs unless the person asks for something that needs a
//! printer, and nothing looks for printers on the network.

pub mod account;
pub mod callback;
pub mod client;
pub mod link;
pub mod live;
pub mod machine;
pub mod mapping;
#[cfg(any(test, feature = "mock"))]
pub mod mock;
pub mod nearby;
pub mod pa_profiles;
pub mod printers;
#[cfg(test)]
mod rack_tests;
#[cfg(any(test, feature = "mock"))]
pub mod samples;
pub mod send;
pub mod sent_parts;
#[cfg(test)]
mod tests;
