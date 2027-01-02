//! Several computers with simulated mice, joined by real encrypted links.

use std::{
    net::{Ipv4Addr, SocketAddrV4},
    sync::{Arc, Mutex, mpsc as blocking},
    thread,
    time::Duration,
};

use borderust_core::{
    clipboard::{Clipboard, Content, Request},
    config::{Config, Feel, Peer},
    device::{CaptureEvent, DeviceCommand, Mouse},
    engine::Place,
    identity::{Fingerprint, Identity},
    link::Port,
    meeting::Arrival,
    plan::Placed,
    protocol::{Button, Edge, Key},
    screen::{Point, Rect, Screen},
    share::{self, Event, LinkState, Order, Overview, Tools},
    tls::Trust,
};
use tokio::{
    sync::{
        mpsc::{self, UnboundedReceiver, UnboundedSender, unbounded_channel},
        watch,
    },
    task::JoinHandle,
    time::timeout,
};

type Shared = Arc<Mutex<Content>>;

/// Stands in for the clipboard of the desktop.
fn clipboard(content: &Shared) -> Clipboard {
    let content = content.clone();
    let (requests_in, requests) = blocking::channel();
    let mark = |content: &Content| match content {
        Content::Text(text) => text.len() as u64,
        _ => 0,
    };
    thread::spawn(move || {
        for request in requests {
            match request {
                Request::Read { known, reply, .. } => {
                    let now = content.lock().unwrap().clone();
                    let mark = mark(&now);
                    let _ = reply.send((known != Some(mark)).then_some((mark, now)));
                }
                Request::Write {
                    content: new,
                    reply,
                } => {
                    let _ = reply.send(Some(mark(&new)));
                    *content.lock().unwrap() = new;
                }
            }
        }
    });
    Clipboard(requests_in)
}

struct Computer {
    port: Port,
    config: Arc<Mutex<Config>>,
    mouse: UnboundedSender<CaptureEvent>,
    commands: UnboundedReceiver<DeviceCommand>,
    links: mpsc::Sender<Arrival>,
    orders: UnboundedSender<Order>,
    events: UnboundedReceiver<Event>,
    clipboard: Shared,
    active: watch::Sender<bool>,
    kept_awake: UnboundedReceiver<()>,
    dimmed: watch::Receiver<u8>,
    used: UnboundedSender<()>,
    downloads: tempfile::TempDir,
    task: JoinHandle<anyhow::Result<()>>,
}

fn screen() -> Screen {
    let monitor = Rect {
        x: 0,
        y: 0,
        width: 1000,
        height: 500,
    };
    Screen::new(vec![monitor]).unwrap()
}

impl Computer {
    fn start(identity: &Identity, peers: &[(&Identity, Edge)]) -> Self {
        let mut config = Config::default();
        for (peer, edge) in peers {
            config.add(Peer {
                name: format!("{edge:?}"),
                fingerprint: peer.fingerprint(),
                edge: *edge,
                address: "127.0.0.1:1".parse().unwrap(),
                mac: None,
                feel: Feel::default(),
                phone: false,
                passage: None,
                shortcut: None,
                clipboard: true,
            });
        }
        let trusted = peers.iter().map(|(peer, _)| peer.fingerprint()).collect();
        let port = Port::open(0, identity, Trust::Only(trusted)).unwrap();
        let (mouse, events) = unbounded_channel();
        let (commands_in, commands) = unbounded_channel();
        let (links, arrivals) = mpsc::channel(1);
        let (orders, orders_out) = unbounded_channel();
        let (events_in, events_out) = unbounded_channel();
        let clipboard_content = Arc::new(Mutex::new(Content::Text(String::new())));
        let device = Mouse {
            screen: screen(),
            events,
            commands: commands_in,
        };
        let (active, active_out) = watch::channel(false);
        let (keep_awake, kept_awake) = unbounded_channel();
        let (dim, dimmed) = watch::channel(0);
        let (used, used_out) = unbounded_channel();
        let downloads = tempfile::tempdir().unwrap();
        let tools = Tools {
            dim,
            used: used_out,
            clipboard: Some(clipboard(&clipboard_content)),
            locked: unbounded_channel().1,
            active: active_out,
            touched: watch::channel(()).1,
            keep_awake,
            folder: "unused".into(),
            downloads: downloads.path().into(),
        };
        let start = config.clone();
        let config = Arc::new(Mutex::new(config));
        let watcher = {
            let (config, orders) = (config.clone(), orders.clone());
            // The rest of the program does the same.
            move |event| {
                let mut config = config.lock().unwrap();
                let before = config.clone();
                match &event {
                    Event::Arrange(plan) => config.follow(plan),
                    Event::Screens(who, monitors) => config.see(*who, monitors),
                    _ => {}
                }
                if *config != before {
                    let _ = orders.send(Order::Configure(config.clone().into()));
                }
                let _ = events_in.send(event);
            }
        };
        let own = identity.fingerprint();
        let task = share::run(own, device, tools, start, arrivals, orders_out, watcher);
        Self {
            port,
            config,
            mouse,
            commands,
            links,
            orders,
            events: events_out,
            clipboard: clipboard_content,
            active,
            kept_awake,
            dimmed,
            used,
            downloads,
            task: tokio::spawn(task),
        }
    }

    /// The next command, apart from settings.
    async fn next(&mut self) -> DeviceCommand {
        loop {
            let command = timeout(Duration::from_secs(5), self.commands.recv());
            match command.await.expect("no command").expect("sharing ended") {
                DeviceCommand::Watch(_) => {}
                command => return command,
            }
        }
    }

    async fn until(&mut self, what: impl Fn(&Overview) -> bool) -> Overview {
        loop {
            let event = timeout(Duration::from_secs(5), self.events.recv());
            if let Event::Overview(overview) = event.await.expect("no news").unwrap()
                && what(&overview)
            {
                return overview;
            }
        }
    }

    async fn hears(&mut self, what: &Event) {
        loop {
            let event = timeout(Duration::from_secs(5), self.events.recv());
            if event.await.expect("not heard").as_ref() == Some(what) {
                return;
            }
        }
    }

    fn change(&self, change: impl FnOnce(&mut Config)) {
        let mut config = self.config.lock().unwrap();
        change(&mut config);
        self.orders
            .send(Order::Configure(config.clone().into()))
            .unwrap();
    }

    fn peer(&self, number: usize) -> Fingerprint {
        self.config.lock().unwrap().peers[number].fingerprint
    }

    /// The device finds the first way at this edge.
    fn cross(&self, edge: Edge) {
        let ways = self.config.lock().unwrap().plan.ways();
        let mut own = ways.iter().filter(|w| w.from.is_none());
        let way = own.find(|w| w.exit.edge == edge).expect("nobody is there");
        let (to, at) = (way.to.unwrap(), way.entrance.entry(0.5));
        self.send(CaptureEvent::Crossed { to, at });
    }

    /// Everyone has a place on the desk, and the others have heard of it.
    async fn settled(&mut self) {
        self.until(complete).await;
        let is_placed = || {
            let config = self.config.lock().unwrap();
            let mut peers = config.peers.iter();
            peers.all(|p| config.plan.knows(Some(p.fingerprint)))
        };
        while !is_placed() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        while self.commands.try_recv().is_ok() {}
    }

    fn send(&self, event: CaptureEvent) {
        self.mouse.send(event).unwrap();
    }

    fn copy(&self, text: &str) {
        *self.clipboard.lock().unwrap() = Content::Text(text.into());
    }

    async fn has(&self, text: &str) {
        for _ in 0..250 {
            if *self.clipboard.lock().unwrap() == Content::Text(text.into()) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the clipboard never arrived");
    }
}

/// Everyone in `overview` is connected and has shown its screens.
fn complete(overview: &Overview) -> bool {
    let ready = |c: &share::Computer| c.state == LinkState::Linked && !c.monitors.is_empty();
    overview.computers.iter().all(ready)
}

async fn join(a: &Computer, b: &Computer) {
    let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, a.port.number().unwrap());
    let (accepted, connected) = tokio::join!(a.port.accept(), b.port.connect(addr));
    a.links
        .send(Arrival::Link(accepted.unwrap()))
        .await
        .unwrap();
    b.links
        .send(Arrival::Link(connected.unwrap()))
        .await
        .unwrap();
}

fn identity() -> Identity {
    Identity::generate().unwrap()
}

/// The first one has the second one on its right.
async fn pair() -> (Computer, Computer) {
    let (id_a, id_b) = (identity(), identity());
    let mut a = Computer::start(&id_a, &[(&id_b, Edge::Right)]);
    let mut b = Computer::start(&id_b, &[(&id_a, Edge::Left)]);
    join(&a, &b).await;
    a.settled().await;
    b.settled().await;
    (a, b)
}

#[tokio::test]
async fn mouse_and_keyboard_visit_and_return() {
    let (mut a, mut b) = pair().await;
    a.cross(Edge::Right);
    assert!(matches!(b.next().await, DeviceCommand::MoveTo(_)));
    a.until(|o| matches!(o.place, Place::Away(_))).await;
    b.until(|o| matches!(o.place, Place::Visited(_))).await;

    let (button, key) = (Button::Left, Key(30));
    for pressed in [true, false] {
        a.send(CaptureEvent::Button { button, pressed });
        assert_eq!(b.next().await, DeviceCommand::Button { button, pressed });
        a.send(CaptureEvent::Key { key, pressed });
        assert_eq!(b.next().await, DeviceCommand::Key { key, pressed });
    }

    a.send(CaptureEvent::Motion { dx: -50.0, dy: 0.0 });
    let back = a.next().await;
    assert!(matches!(back, DeviceCommand::Release { at: Some(_) }));
    a.until(|o| o.place == Place::Home).await;
}

#[tokio::test]
async fn the_clipboard_goes_along() {
    let (a, mut b) = pair().await;
    a.copy("von a");
    a.cross(Edge::Right);
    b.has("von a").await;

    b.next().await;
    b.copy("und zurück");
    a.send(CaptureEvent::Motion { dx: -50.0, dy: 0.0 });
    a.has("und zurück").await;
}

#[tokio::test]
async fn the_clipboard_can_stay_at_home() {
    let (mut a, mut b) = pair().await;
    a.change(|config| {
        config.settings.clipboard = false;
        config.settings.edge_delay_ms = 50;
    });
    // The change of the edge shows that the settings have arrived.
    a.commands.recv().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    a.copy("geheim");
    a.cross(Edge::Right);
    b.next().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    b.has("").await;
}

#[tokio::test]
async fn a_dead_peer_gives_the_mouse_back() {
    let (mut a, mut b) = pair().await;
    a.cross(Edge::Right);
    b.next().await;
    b.port.close().await;
    assert_eq!(a.next().await, DeviceCommand::Release { at: None });
    let overview = a.until(|o| !complete(o)).await;
    assert_eq!(overview.computers[0].state, LinkState::Waiting);
}

/// Otherwise the pointer jumps each time it touches the edge.
#[tokio::test]
async fn nothing_is_watched_where_nobody_is_there() {
    async fn watches(computer: &mut Computer, count: usize) {
        loop {
            let command = timeout(Duration::from_secs(5), computer.commands.recv());
            if let Some(DeviceCommand::Watch(watch)) = command.await.expect("no change")
                && (watch.ways.len(), watch.peers.len()) == (count, count)
            {
                return;
            }
        }
    }
    let (id_a, id_b) = (identity(), identity());
    let mut a = Computer::start(&id_a, &[(&id_b, Edge::Bottom)]);
    let b = Computer::start(&id_b, &[(&id_a, Edge::Top)]);
    join(&a, &b).await;
    watches(&mut a, 1).await;
    b.port.close().await;
    watches(&mut a, 0).await;
}

#[tokio::test]
async fn sharing_ends_without_a_mouse() {
    let id = identity();
    let a = Computer::start(&id, &[]);
    drop(a.mouse);
    let result = timeout(Duration::from_secs(5), a.task).await;
    assert!(result.unwrap().unwrap().is_err());
}

#[tokio::test]
async fn a_pause_releases_what_is_held() {
    let (a, mut b) = pair().await;
    a.cross(Edge::Right);
    b.next().await;
    let (key, pressed) = (Key(29), true);
    a.send(CaptureEvent::Key { key, pressed });
    b.next().await;
    drop(b.links);
    b.task.await.unwrap().unwrap();
    let pressed = false;
    assert_eq!(
        b.commands.recv().await,
        Some(DeviceCommand::Key { key, pressed })
    );
}

#[tokio::test]
async fn moving_a_screen_moves_it_on_both_sides() {
    let (mut a, mut b) = pair().await;
    let who = a.peer(0);
    a.change(|config| config.move_to(who, Edge::Top));
    a.until(|o| o.computers[0].edge == Edge::Top).await;
    b.until(|o| o.computers[0].edge == Edge::Bottom).await;
    a.cross(Edge::Top);
    assert!(matches!(b.next().await, DeviceCommand::MoveTo(_)));
    // It leaves over the new edge, too.
    a.send(CaptureEvent::Motion { dx: -90.0, dy: 0.0 });
    assert!(matches!(b.next().await, DeviceCommand::MoveTo(_)));
    a.send(CaptureEvent::Motion { dx: 0.0, dy: 90.0 });
    a.until(|o| o.place == Place::Home).await;
}

#[tokio::test]
async fn an_update_is_passed_on() {
    let (a, mut b) = pair().await;
    a.orders.send(Order::UpdateOthers).unwrap();
    let asked = async { while !matches!(b.events.recv().await, Some(Event::Update)) {} };
    timeout(Duration::from_secs(5), asked).await.unwrap();
}

#[tokio::test]
async fn working_here_keeps_the_others_awake() {
    let (mut a, mut b) = pair().await;
    a.active.send(true).unwrap();
    let kept = timeout(Duration::from_secs(5), b.kept_awake.recv());
    kept.await.unwrap().unwrap();
    // Being kept awake is not the same as being used.
    let back = timeout(Duration::from_secs(3), a.kept_awake.recv());
    assert!(back.await.is_err());
}

#[tokio::test]
async fn only_the_screen_with_the_mouse_is_bright() {
    async fn is(computer: &mut Computer, percent: u8) {
        let dimmed = computer.dimmed.wait_for(|now| *now == percent);
        timeout(Duration::from_secs(5), dimmed)
            .await
            .expect("not dimmed")
            .unwrap();
    }

    let (mut a, mut b) = pair().await;
    for computer in [&mut a, &mut b] {
        computer.change(|config| {
            config.settings.dim = 50;
            // Shows that the settings have arrived.
            config.settings.edge_delay_ms = 50;
        });
        computer.commands.recv().await;
        assert_eq!(*computer.dimmed.borrow(), 0);
    }
    a.cross(Edge::Right);
    is(&mut a, 50).await;
    b.next().await;
    // Captured movements are no use of this computer.
    a.used.send(()).unwrap();
    a.send(CaptureEvent::Motion { dx: -50.0, dy: 0.0 });
    is(&mut a, 0).await;
    is(&mut b, 50).await;
    // Somebody takes the other mouse.
    b.used.send(()).unwrap();
    is(&mut b, 0).await;

    a.cross(Edge::Right);
    is(&mut a, 50).await;
    b.port.close().await;
    is(&mut a, 0).await;
}

#[tokio::test]
async fn one_mouse_visits_two_computers() {
    let (id_a, id_b, id_c) = (identity(), identity(), identity());
    let sides = [(&id_b, Edge::Right), (&id_c, Edge::Left)];
    let mut a = Computer::start(&id_a, &sides);
    let mut b = Computer::start(&id_b, &[(&id_a, Edge::Left)]);
    let mut c = Computer::start(&id_c, &[(&id_a, Edge::Right)]);
    join(&a, &b).await;
    join(&a, &c).await;
    a.settled().await;
    b.settled().await;
    c.settled().await;

    a.cross(Edge::Right);
    assert!(matches!(b.next().await, DeviceCommand::MoveTo(_)));
    a.send(CaptureEvent::Motion { dx: -50.0, dy: 0.0 });
    a.next().await;
    a.cross(Edge::Left);
    assert!(matches!(c.next().await, DeviceCommand::MoveTo(_)));
    a.until(|o| matches!(o.place, Place::Away(_))).await;
}

/// Two screens with the one of another computer between them, and one computer
/// behind the other.
#[tokio::test]
async fn the_mouse_crosses_a_whole_row() {
    let (id_a, id_b, id_c) = (identity(), identity(), identity());
    let mut a = Computer::start(&id_a, &[(&id_b, Edge::Right), (&id_c, Edge::Top)]);
    let mut b = Computer::start(&id_b, &[(&id_a, Edge::Left)]);
    let mut c = Computer::start(&id_c, &[(&id_a, Edge::Bottom)]);
    join(&a, &b).await;
    join(&a, &c).await;
    a.settled().await;
    b.settled().await;
    c.settled().await;
    let who = a.peer(1);
    a.change(|config| {
        let own = |s: &Placed| s.who == Some(who);
        let screens = config.plan.screens().filter(|s| own(s)).cloned().collect();
        let far = Point {
            x: 9000.0,
            y: 250.0,
        };
        let plan = config.plan.lift(own).put(screens, far, |_, _| true);
        config.arrange(plan);
    });
    // `b` does not know `c`, but the mouse leaves it on both sides.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let push = |dx| CaptureEvent::Motion { dx, dy: 0.0 };
    a.copy("from a");
    a.cross(Edge::Right);
    b.next().await;
    b.has("from a").await;
    b.copy("from b!");
    a.send(push(2000.0));
    assert!(matches!(c.next().await, DeviceCommand::MoveTo(_)));
    a.until(|o| o.place == Place::Away(who)).await;
    b.until(|o| o.place == Place::Home).await;
    c.has("from b!").await;
    a.send(push(-2000.0));
    let last = Point { x: 997.0, y: 249.5 };
    assert_eq!(b.next().await, DeviceCommand::MoveTo(last));
    a.send(push(-2000.0));
    assert_eq!(a.next().await, DeviceCommand::Release { at: Some(last) });
}

#[tokio::test]
async fn the_clipboard_can_stay_away_from_one_computer() {
    let (mut a, mut b) = pair().await;
    // Either side can refuse, and the other one hears of it.
    b.change(|config| config.peers[0].clipboard = false);
    tokio::time::sleep(Duration::from_millis(200)).await;
    a.copy("from a");
    b.copy("from b");
    a.cross(Edge::Right);
    a.until(|o| matches!(o.place, Place::Away(_))).await;
    b.until(|o| matches!(o.place, Place::Visited(_))).await;
    a.send(CaptureEvent::Stopped);
    b.until(|o| o.place == Place::Home).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    a.has("from a").await;
    b.has("from b").await;

    b.change(|config| config.peers[0].clipboard = true);
    tokio::time::sleep(Duration::from_millis(200)).await;
    a.cross(Edge::Right);
    b.has("from a").await;
}

#[tokio::test]
async fn files_go_straight_to_the_downloads() {
    let (a, mut b) = pair().await;
    let source = tempfile::tempdir().unwrap();
    let file = source.path().join("a.txt");
    std::fs::write(&file, "content").unwrap();
    b.copy("still there");
    // Works without the shared clipboard, too.
    b.change(|config| config.settings.clipboard = false);
    let who = a.peer(0);
    a.orders.send(Order::SendFiles(who, vec![file])).unwrap();
    b.hears(&Event::FilesSaved).await;
    let arrived = std::fs::read(b.downloads.path().join("a.txt"));
    assert_eq!(arrived.unwrap(), b"content");
    b.has("still there").await;

    let mut a = a;
    a.hears(&Event::FilesSent).await;
    let missing = source.path().join("missing");
    a.orders.send(Order::SendFiles(who, vec![missing])).unwrap();
    loop {
        let event = timeout(Duration::from_secs(5), a.events.recv()).await;
        if matches!(event.unwrap(), Some(Event::NotSent(_))) {
            break;
        }
    }
}

#[tokio::test]
async fn a_shortcut_keeps_the_mouse() {
    let (mut a, mut b) = pair().await;
    a.send(CaptureEvent::Stay);
    a.until(|o| o.stay).await;
    let watch = loop {
        if let Some(DeviceCommand::Watch(watch)) = a.commands.recv().await
            && watch.stay
        {
            break watch;
        }
    };
    assert_eq!(watch.ways.len(), 1);
    // Other settings do not end it.
    a.change(|config| config.settings.corner = 5);
    loop {
        if let Some(DeviceCommand::Watch(watch)) = a.commands.recv().await {
            assert!(watch.stay && watch.corner == 5);
            break;
        }
    }
    a.send(CaptureEvent::Stay);
    a.until(|o| !o.stay).await;

    // Both see where the mouse arrives.
    a.cross(Edge::Right);
    let entry = Point { x: 2.0, y: 249.5 };
    b.hears(&Event::Shown(entry)).await;
}
