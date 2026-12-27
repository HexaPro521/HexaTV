//! HexaTV: live television from the internet.

pub mod epg;
pub mod fetch;
#[cfg(not(target_arch = "wasm32"))]
pub mod gpu;
pub mod m3u;
pub mod motion;
pub mod player;
pub mod remote;
#[cfg(not(target_arch = "wasm32"))]
pub mod setup;
pub mod source;
pub mod ui;
#[cfg(target_arch = "wasm32")]
pub mod web;

/// Seconds since 1970.
pub fn now() -> epg::Time {
    chrono::Utc::now().timestamp() as _
}
