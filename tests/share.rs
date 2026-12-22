//! Two computers with simulated mice, joined by a real encrypted link.

use std::{net::Ipv4Addr, time::Duration};

use grenzmaus::{
    device::{CaptureEvent, DeviceCommand, Mouse},
    identity::Identity,
    link,
    protocol::{Button, Edge},
    screen::{Rect, Screen},
    share,
};
use tokio::{
    sync::mpsc::{self, UnboundedReceiver, UnboundedSender, unbounded_channel},
    task::JoinHandle,
    time::timeout,
};

struct Computer {
    mouse: UnboundedSender<CaptureEvent>,
    commands: UnboundedReceiver<DeviceCommand>,
    links: mpsc::Sender<link::Link>,
    task: JoinHandle<anyhow::Result<()>>,
}

impl Computer {
    fn start(edge: Edge) -> Self {
        let monitor = Rect {
            x: 0,
            y: 0,
            width: 1000,
            height: 500,
        };
        let (events_in, events) = unbounded_channel();
        let (commands_in, commands) = unbounded_channel();
        let (links, links_out) = mpsc::channel(1);
        let mouse = Mouse {
            screen: Screen::new(vec![monitor]).unwrap(),
            events,
            commands: commands_in,
        };
        Self {
            mouse: events_in,
            commands,
            links,
            task: tokio::spawn(share::run(mouse, edge, links_out)),
        }
    }

    async fn next(&mut self) -> DeviceCommand {
        timeout(Duration::from_secs(5), self.commands.recv())
            .await
            .expect("no command arrived")
            .expect("sharing ended")
    }

    /// Crosses the edge, again and again until the link is up.
    async fn cross(&mut self, other: &mut Self) -> DeviceCommand {
        for _ in 0..50 {
            let crossed = CaptureEvent::Crossed { position: 0.5 };
            self.mouse.send(crossed).unwrap();
            tokio::select! {
                command = other.next() => return command,
                command = self.next() => {
                    assert_eq!(command, DeviceCommand::Release { at: None });
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
        }
        panic!("the link never came up");
    }
}

async fn join(a: &Computer, b: &Computer) -> (quinn::Endpoint, quinn::Endpoint) {
    let (id_a, id_b) = (Identity::generate().unwrap(), Identity::generate().unwrap());
    let localhost = (Ipv4Addr::LOCALHOST, 0).into();
    let server = link::listen(localhost, &id_a, id_b.fingerprint()).unwrap();
    let addr = server.local_addr().unwrap();
    let (accepted, connected) = tokio::join!(
        async { link::accept(server.accept().await.unwrap()).await.unwrap() },
        async {
            link::connect(addr, &id_b, id_a.fingerprint())
                .await
                .unwrap()
        },
    );
    a.links.send(accepted).await.unwrap();
    b.links.send(connected.1).await.unwrap();
    (server, connected.0)
}

#[tokio::test]
async fn the_mouse_visits_and_returns() {
    let (mut a, mut b) = (Computer::start(Edge::Right), Computer::start(Edge::Left));
    let _endpoints = join(&a, &b).await;
    assert!(matches!(a.cross(&mut b).await, DeviceCommand::MoveTo(_)));

    let click = |pressed| CaptureEvent::Button {
        button: Button::Left,
        pressed,
    };
    for pressed in [true, false] {
        a.mouse.send(click(pressed)).unwrap();
        let expected = DeviceCommand::Button {
            button: Button::Left,
            pressed,
        };
        assert_eq!(b.next().await, expected);
    }

    a.mouse
        .send(CaptureEvent::Motion { dx: -50.0, dy: 0.0 })
        .unwrap();
    assert!(matches!(
        a.next().await,
        DeviceCommand::Release { at: Some(_) }
    ));
}

#[tokio::test]
async fn a_dead_peer_gives_the_mouse_back() {
    let (mut a, mut b) = (Computer::start(Edge::Right), Computer::start(Edge::Left));
    let (_server, client) = join(&a, &b).await;
    a.cross(&mut b).await;
    client.close(0u32.into(), b"");
    assert_eq!(a.next().await, DeviceCommand::Release { at: None });
}

#[tokio::test]
async fn sharing_ends_without_a_mouse() {
    let a = Computer::start(Edge::Right);
    drop(a.mouse);
    let result = timeout(Duration::from_secs(5), a.task).await;
    assert!(result.unwrap().unwrap().is_err());
}
