//! Core of borderust: wire protocol, encrypted link and handover of mouse,
//! keyboard and clipboard.

pub mod autostart;
pub mod awake;
pub mod clipboard;
pub mod config;
pub mod desktop;
#[cfg(target_os = "linux")]
pub mod desktop_entry;
pub mod device;
pub mod dim;
pub mod discovery;
pub mod engine;
pub mod files;
pub mod firewall;
pub mod identity;
pub mod journal;
pub mod keys;
pub mod lang;
pub mod link;
pub mod lock;
pub mod meeting;
pub mod notice;
pub mod pairing;
pub mod plan;
pub mod protocol;
pub mod ring;
pub mod screen;
pub mod selftest;
pub mod session;
pub mod share;
pub mod tls;
pub mod touched;
pub mod transfer;
pub mod update;
pub mod wake;

/// Test builds carry a fourth part that counts the changes since the release.
pub const VERSION: &str = match option_env!("BORDERUST_BUILD_NAME") {
    Some(name) => name,
    None => env!("CARGO_PKG_VERSION"),
};
