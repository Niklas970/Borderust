//! The phone and a computer with a simulated mouse, joined by a real link.

use std::{
    path::Path,
    sync::{Arc, Mutex, mpsc as blocking},
    thread,
    time::{Duration, Instant},
};

use borderust_core::{
    clipboard::{Clipboard, Content, Request},
    config::{Config, Peer},
    device::{DeviceCommand, Mouse},
    engine::Place,
    identity::Identity,
    link::Port,
    meeting,
    pairing::{self, Ask},
    protocol::{Button, Edge, Key},
    screen::{Point, Rect, Screen},
    share::{self, Event, Order, Overview, Tools},
    tls::Trust,
};
use borderust_mobile::{
    phone::{Click, Command, News, Phone, Setup, Stage, State},
    typing::Layout,
};
use tokio::{
    sync::{
        mpsc::{self, UnboundedReceiver, UnboundedSender, unbounded_channel},
        watch,
    },
    task::JoinHandle,
    time::timeout,
};

const SOON: Duration = Duration::from_secs(10);

/// Waits until the phone says something that `pick` likes.
fn hear<T>(phone: &Phone, pick: impl Fn(News) -> Option<T>) -> T {
    let end = Instant::now() + SOON;
    while let Some(news) = phone.next(end.saturating_duration_since(Instant::now())) {
        if let Some(found) = pick(news) {
            return found;
        }
    }
    panic!("the phone did not say it");
}

fn state(phone: &Phone, what: impl Fn(&State) -> bool) -> State {
    hear(phone, |news| match news {
        News::State(state) if what(&state) => Some(state),
        _ => None,
    })
}

fn start(folder: &Path) -> Phone {
    let setup = Setup {
        config: folder.join("config"),
        received: folder.join("received"),
        downloads: folder.join("downloads"),
        name: "Telefon".into(),
        german: true,
        port: 0,
    };
    Phone::start(setup).unwrap()
}

struct Yes;

impl Ask for Yes {
    async fn same_code(&mut self, _: &str, _: &str) -> anyhow::Result<bool> {
        Ok(true)
    }

    async fn edge(&mut self, _: &str) -> anyhow::Result<Edge> {
        panic!("only the phone knows that it stands nowhere")
    }

    fn wait_for_peer(&mut self, _: &str) {}
}

type Copied = Arc<Mutex<(u64, Content)>>;

struct Computer {
    commands: UnboundedReceiver<DeviceCommand>,
    orders: UnboundedSender<Order>,
    events: UnboundedReceiver<Event>,
    copied: Copied,
    config: Arc<Mutex<Config>>,
    dimmed: watch::Receiver<u8>,
    downloads: tempfile::TempDir,
    tasks: [JoinHandle<()>; 2],
}

fn clipboard(copied: Copied) -> Clipboard {
    let (requests_in, requests) = blocking::channel();
    thread::spawn(move || {
        for request in requests {
            let mut now = copied.lock().unwrap();
            match request {
                Request::Read { known, reply, .. } => {
                    let _ = reply.send((known != Some(now.0)).then(|| now.clone()));
                }
                Request::Write { content, reply } => {
                    *now = (now.0 + 1, content);
                    let _ = reply.send(Some(now.0));
                }
            }
        }
    });
    Clipboard(requests_in)
}

impl Computer {
    /// With two monitors, of which the first one is the main one.
    fn start(identity: &Identity, port: Port, peer: Peer) -> Self {
        let monitor = |x| Rect {
            x,
            y: 0,
            width: 1000,
            height: 500,
        };
        let (commands_in, commands) = unbounded_channel();
        let (never, events) = unbounded_channel();
        let mouse = Mouse {
            screen: Screen::new(vec![monitor(0), monitor(1000)]).unwrap(),
            events,
            commands: commands_in,
        };
        let copied = Arc::new(Mutex::new((1, Content::Text("vom Rechner".into()))));
        let downloads = tempfile::tempdir().unwrap();
        let (dim, dimmed) = watch::channel(0);
        let tools = Tools {
            clipboard: Some(clipboard(copied.clone())),
            locked: unbounded_channel().1,
            active: watch::channel(false).1,
            touched: watch::channel(()).1,
            dim,
            used: unbounded_channel().1,
            keep_awake: unbounded_channel().0,
            folder: downloads.path().join("copied"),
            downloads: downloads.path().join("sent"),
        };
        let mut config = Config::default();
        config.add(peer.clone());
        config.settings.dim = 80;
        let start = config.clone();
        let config = Arc::new(Mutex::new(config));
        let (orders, orders_out) = unbounded_channel();
        let (events_in, events) = unbounded_channel();
        let watcher = {
            let (config, orders) = (config.clone(), orders.clone());
            move |event| {
                if let Event::Screens(who, monitors) = &event {
                    let mut config = config.lock().unwrap();
                    config.see(*who, monitors);
                    let _ = orders.send(Order::Configure(config.clone().into()));
                }
                let _ = events_in.send(event);
            }
        };
        let own = identity.fingerprint();
        let (links_in, links) = mpsc::channel(1);
        let sharing = async move {
            let _never = never;
            let run = share::run(own, mouse, tools, start, links, orders_out, watcher);
            run.await.unwrap();
        };
        let connecting = async move {
            let (_follow, follow) = watch::channel(());
            let nobody = watch::channel(vec![]).1;
            let peers = [peer];
            let run = meeting::stay_connected(&port, own, nobody, &peers, follow, links_in);
            let _ = run.await;
        };
        Self {
            commands,
            orders,
            events,
            copied,
            config,
            dimmed,
            downloads,
            tasks: [tokio::spawn(sharing), tokio::spawn(connecting)],
        }
    }

    async fn next(&mut self) -> DeviceCommand {
        loop {
            let command = timeout(SOON, self.commands.recv());
            match command.await.expect("no command").expect("sharing ended") {
                DeviceCommand::Watch(_) => {}
                command => return command,
            }
        }
    }

    async fn hears(&mut self, what: impl Fn(&Event) -> bool) {
        while !what(&timeout(SOON, self.events.recv()).await.unwrap().unwrap()) {}
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// Pairs both through the questions in the app.
async fn pair(phone: &Phone) -> (Computer, String) {
    let identity = Identity::generate().unwrap();
    let port = Port::open(0, &identity, Trust::Anyone).unwrap();
    let address = format!("127.0.0.1:{}", port.number().unwrap());
    state(phone, |s| s.stage == Stage::Alone);
    phone.send(Command::Pair {
        address: Some(address.clone()),
    });
    let (own, accepting) = (identity.fingerprint(), port.clone());
    let pairing = tokio::spawn(async move {
        let link = accepting.accept().await.unwrap();
        assert_eq!(link.peer_name, "Telefon");
        pairing::pair(link, own, false, &mut Yes).await.unwrap()
    });
    let code = |s: &State| matches!(&s.stage, Stage::CompareCode { code, .. } if code.len() == 7);
    tokio::task::block_in_place(|| state(phone, code));
    phone.send(Command::SameCode { same: true });
    let peer = timeout(SOON, pairing).await.unwrap().unwrap();
    let who = peer.fingerprint;
    port.close().await;
    drop(port);

    let number = address.rsplit(':').next().unwrap().parse().unwrap();
    let open = || Port::open(number, &identity, Trust::Only([who].into()));
    let end = Instant::now() + SOON;
    // The system frees it a moment later.
    let port = loop {
        match open() {
            Ok(port) => break port,
            Err(error) => assert!(Instant::now() < end, "{error:#}"),
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let mut computer = Computer::start(&identity, port, peer);
    let linked = |s: &State| s.computers.iter().any(|c| c.linked);
    let state = tokio::task::block_in_place(|| state(phone, linked));
    let here = |o: &Overview| o.computers[0].latency.is_some();
    computer
        .hears(|event| matches!(event, Event::Overview(o) if here(o)))
        .await;
    (computer, state.computers[0].id.clone())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_finger_controls_the_computer() {
    let folder = tempfile::tempdir().unwrap();
    let phone = start(folder.path());
    let (mut computer, id) = pair(&phone).await;

    // Without a screen, no mouse finds the way to the phone.
    let config = || computer.config.lock().unwrap().clone();
    let end = Instant::now() + SOON;
    while !config().peers[0].phone {
        assert!(Instant::now() < end, "the phone did not tell its screens");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(config().plan.ways().is_empty());

    phone.send(Command::Control {
        id: Some(id.clone()),
    });
    let middle = Point { x: 500.0, y: 250.0 };
    assert_eq!(computer.next().await, DeviceCommand::MoveTo(middle));
    phone.send(Command::Move { x: 30.0, y: -10.0 });
    let moved = Point { x: 530.0, y: 240.0 };
    assert_eq!(computer.next().await, DeviceCommand::MoveTo(moved));
    // Edges are walls.
    phone.send(Command::Move { x: 9000.0, y: 0.0 });
    let DeviceCommand::MoveTo(at) = computer.next().await else {
        panic!("no movement");
    };
    assert!(at.x < 2000.0);

    let (button, pressed) = (Button::Right, true);
    phone.send(Command::Press {
        button: Click::Right,
        down: true,
    });
    assert_eq!(
        computer.next().await,
        DeviceCommand::Button { button, pressed }
    );
    phone.send(Command::Scroll { x: 0, y: 120 });
    assert_eq!(
        computer.next().await,
        DeviceCommand::Scroll { x: 0, y: 120 }
    );
    phone.send(Command::Type {
        text: "Z".into(),
        layout: Layout::German,
        held: vec![],
    });
    for (key, pressed) in [(42, true), (21, true), (21, false), (42, false)] {
        let key = Key(key);
        assert_eq!(computer.next().await, DeviceCommand::Key { key, pressed });
    }
    // Whoever leaves lets go of everything.
    phone.send(Command::Control { id: None });
    let pressed = false;
    assert_eq!(
        computer.next().await,
        DeviceCommand::Button { button, pressed }
    );
    tokio::task::block_in_place(|| state(&phone, |s| s.controls.is_none()));
    computer
        .hears(|event| matches!(event, Event::Overview(o) if o.place == Place::Home))
        .await;
    // The user of a phone still looks at this screen.
    assert!(!computer.dimmed.has_changed().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn files_and_texts_go_both_ways() {
    let folder = tempfile::tempdir().unwrap();
    let phone = start(folder.path());
    let (mut computer, id) = pair(&phone).await;

    let text = |expected: &'static str| {
        move |news| matches!(news, News::Text { text } if text == expected).then_some(())
    };
    phone.send(Command::Fetch { id: id.clone() });
    tokio::task::block_in_place(|| hear(&phone, text("vom Rechner")));
    // The same again is nothing new.
    phone.send(Command::Fetch { id: id.clone() });
    let nothing = |news| (news == News::NothingNew).then_some(());
    tokio::task::block_in_place(|| hear(&phone, nothing));

    for _ in 0..2 {
        computer.copied.lock().unwrap().1 = Content::Text(String::new());
        phone.send(Command::SendText {
            id: id.clone(),
            text: "vom Telefon".into(),
        });
        let sent = Content::Text("vom Telefon".into());
        let end = Instant::now() + SOON;
        while computer.copied.lock().unwrap().1 != sent {
            assert!(Instant::now() < end, "the text did not arrive");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    let file = folder.path().join("Foto.jpg");
    std::fs::write(&file, "ein Foto").unwrap();
    phone.send(Command::SendFiles {
        id: id.clone(),
        paths: vec![file.clone()],
    });
    computer.hears(|event| *event == Event::FilesSaved).await;
    let sent = |news| (news == News::Sent { error: None }).then_some(());
    tokio::task::block_in_place(|| hear(&phone, sent));
    let arrived = computer.downloads.path().join("sent").join("Foto.jpg");
    assert_eq!(std::fs::read_to_string(arrived).unwrap(), "ein Foto");

    let who = computer.config.lock().unwrap().peers[0].fingerprint;
    let order = Order::SendFiles(who, vec![file]);
    computer.orders.send(order).unwrap();
    let saved = |news| (news == News::Saved).then_some(());
    tokio::task::block_in_place(|| hear(&phone, saved));
    assert!(folder.path().join("downloads").join("Foto.jpg").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_phone_remembers_and_forgets() {
    let folder = tempfile::tempdir().unwrap();
    let phone = start(folder.path());
    let (_computer, id) = pair(&phone).await;
    drop(phone);
    let phone = start(folder.path());
    let linked = |s: &State| s.computers.iter().any(|c| c.linked);
    tokio::task::block_in_place(|| state(&phone, linked));
    phone.send(Command::Remove { id });
    tokio::task::block_in_place(|| state(&phone, |s| s.stage == Stage::Alone));
}

#[test]
fn a_wrong_address_is_explained() {
    let folder = tempfile::tempdir().unwrap();
    let phone = start(folder.path());
    phone.send(Command::Pair {
        address: Some("zu Hause".into()),
    });
    state(&phone, |s| matches!(s.stage, Stage::Failed { .. }));
    phone.send(Command::Start);
    state(&phone, |s| s.stage == Stage::Alone);
}
