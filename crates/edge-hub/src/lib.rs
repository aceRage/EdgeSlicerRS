//! The hub the EdgeSlicer phone apps connect to, as the C++ application's
//! "Mobile Hub" (src/slic3r/GUI/RemoteHub.cpp): a small web server on this
//! computer's network that tells paired phones about the printers and does
//! what they ask of them. The desktop app holds one, and `apps/hub` is one
//! on its own; both are this library. It has no window and no engine.
//!
//! **Nothing listens until it is turned on** ([`Hub::turn`]). What comes in
//! then is trusted by the link alone: every route but the pairing ones is
//! under `/r/<token>/`, and a request without the token learns nothing.

pub mod announce;
mod cameras;
mod events;
mod http;
mod hub;
mod known;
mod mp4;
mod net;
mod pairing;
pub mod printers;
mod push;
pub mod qr;
mod remote;
mod server;
mod settings;
mod video;

pub use hub::{Config, Hub, secret};
pub use push::ADDRESS as PUSH_SERVICE;
pub use remote::left_behind;
pub use server::{Ports, Reach};
