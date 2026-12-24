//! Core of borderust: wire protocol, encrypted link and handover of mouse,
//! keyboard and clipboard.

pub mod autostart;
pub mod clipboard;
pub mod config;
#[cfg(target_os = "linux")]
pub mod desktop_entry;
pub mod device;
pub mod discovery;
pub mod engine;
pub mod identity;
pub mod journal;
pub mod keys;
pub mod lang;
pub mod link;
pub mod lock;
pub mod meeting;
pub mod notice;
pub mod pairing;
pub mod protocol;
pub mod screen;
pub mod selftest;
pub mod session;
pub mod share;
pub mod tls;
pub mod transfer;
pub mod update;
pub mod wake;
