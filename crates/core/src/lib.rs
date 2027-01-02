//! Core of borderust: wire protocol, encrypted link and handover of mouse,
//! keyboard and clipboard. The app for phones leaves out what only a desktop
//! has.

#[cfg(not(target_os = "android"))]
pub mod autostart;
pub mod awake;
pub mod clipboard;
pub mod config;
#[cfg(target_os = "linux")]
pub mod desktop_entry;
pub mod device;
#[cfg(not(target_os = "android"))]
pub mod dim;
pub mod discovery;
pub mod engine;
#[cfg(not(target_os = "android"))]
pub mod files;
#[cfg(not(target_os = "android"))]
pub mod firewall;
pub mod identity;
pub mod journal;
pub mod keys;
pub mod lang;
pub mod link;
pub mod lock;
pub mod meeting;
#[cfg(not(target_os = "android"))]
pub mod notice;
pub mod pairing;
pub mod plan;
pub mod protocol;
#[cfg(not(target_os = "android"))]
pub mod ring;
pub mod screen;
#[cfg(not(target_os = "android"))]
pub mod selftest;
#[cfg(not(target_os = "android"))]
pub mod session;
pub mod share;
pub mod tls;
#[cfg(not(target_os = "android"))]
pub mod touched;
pub mod transfer;
#[cfg(not(target_os = "android"))]
pub mod update;
#[cfg(not(target_os = "android"))]
pub mod wake;

/// Test builds carry a fourth part that counts the changes since the release.
pub const VERSION: &str = match option_env!("BORDERUST_BUILD_NAME") {
    Some(name) => name,
    None => env!("CARGO_PKG_VERSION"),
};
