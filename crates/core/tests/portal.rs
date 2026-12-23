//! The access to the desktop on Linux. Alone in this file, because it changes
//! the environment of the whole process.
#![cfg(target_os = "linux")]

use std::{
    env,
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    time::Duration,
};

use borderust_core::{
    config::Settings,
    device::{self, Watch},
    protocol::Edge,
};
use tokio::time::timeout;

/// Every pause and every change of the computers asks the desktop again.
#[test]
fn the_desktop_answers_more_than_once() {
    // A bus without a portal: the answer is an error, but it comes.
    let mut bus = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("dbus-daemon is installed");
    let mut address = String::new();
    let output = bus.stdout.take().unwrap();
    BufReader::new(output).read_line(&mut address).unwrap();
    // SAFETY: no other thread runs yet.
    unsafe { env::set_var("DBUS_SESSION_BUS_ADDRESS", address.trim()) };

    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let answered = runtime.block_on(async {
        for _ in 0..3 {
            let watch = Watch::new(vec![Edge::Right], &Settings::default());
            let opened = timeout(Duration::from_secs(10), device::open(watch, dir.path())).await;
            match opened {
                Ok(answer) => assert!(answer.is_err()),
                Err(_) => return false,
            }
        }
        true
    });
    bus.kill().unwrap();
    bus.wait().unwrap();
    assert!(answered, "the desktop was asked, but no answer came");
}
