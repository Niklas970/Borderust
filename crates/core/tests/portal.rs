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
    config::Config,
    device::{self, Step, Watch},
    protocol::Edge,
};
use tokio::{sync::mpsc::unbounded_channel, time::timeout};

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
            let watch = Watch {
                edges: vec![Edge::Right],
                ..Watch::new(&Config::default())
            };
            let (steps_in, mut steps) = unbounded_channel();
            let opening = device::open(watch, dir.path(), steps_in);
            let opened = timeout(Duration::from_secs(10), opening).await;
            assert_eq!(steps.recv().await, Some(Step::Connect));
            assert_eq!(steps.recv().await, Some(Step::Read));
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
