//! PC Remote core: protocol, auth, server and OS backends.

pub mod auth;
pub mod backend;
pub mod encode;
pub mod net;
pub mod protocol;
pub mod server;
pub mod shared;
pub mod stats;

#[cfg(feature = "os")]
pub mod os;
