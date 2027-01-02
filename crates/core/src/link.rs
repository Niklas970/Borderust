//! The encrypted connection between two computers, built on QUIC.

use std::{
    fmt,
    io::ErrorKind,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    sync::{Arc, OnceLock},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use quinn::{Connection, Endpoint, Incoming, RecvStream, SendStream, TransportConfig};
use rustls::pki_types::CertificateDer;
use tokio::{sync::Notify, task::JoinSet};

use crate::{
    identity::{Fingerprint, Identity},
    protocol::{self, MAX_MESSAGE_SIZE, Message, Motion, PROTOCOL_VERSION},
    tls::{self, Trust},
    tr,
};

/// After this long without a sign of life the link counts as lost. Kept short
/// because the pointer must return to its own screen when the peer vanishes.
const IDLE_TIMEOUT: Duration = Duration::from_secs(3);
const KEEP_ALIVE: Duration = Duration::from_millis(800);
const FINISH_TIMEOUT: Duration = Duration::from_secs(1);
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

/// Trying again cannot fix this, so callers should give up and say so.
#[derive(Debug)]
pub struct VersionMismatch {
    /// Where the peer answered.
    pub at: SocketAddrV4,
}

impl fmt::Display for VersionMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&tr!(
            "Auf beiden Rechnern muss dieselbe Version von Borderust laufen",
            "Both computers must run the same version of Borderust"
        ))
    }
}

impl std::error::Error for VersionMismatch {}

/// An established link whose peer has proven its identity.
#[derive(Debug)]
pub struct Link {
    pub peer: Fingerprint,
    pub address: SocketAddrV4,
    pub peer_name: String,
    pub sender: Sender,
    pub receiver: Receiver,
    pub channel: Channel,
}

#[derive(Debug)]
pub struct Sender(SendStream);

#[derive(Debug)]
pub struct Receiver(RecvStream);

/// Everything that does not need the order of the [`Sender`].
#[derive(Debug, Clone)]
pub struct Channel(pub(crate) Connection);

impl Sender {
    pub async fn send(&mut self, message: &Message) -> Result<()> {
        let body = protocol::encode(message)?;
        let mut frame = Vec::with_capacity(2 + body.len());
        frame.extend_from_slice(&u16::try_from(body.len())?.to_be_bytes());
        frame.extend_from_slice(&body);
        self.0
            .write_all(&frame)
            .await
            .context("Verbindung beim Senden verloren")
    }

    /// Waits a moment until everything sent so far has arrived.
    pub async fn finish(&mut self) {
        if self.0.finish().is_ok() {
            let _ = tokio::time::timeout(FINISH_TIMEOUT, self.0.stopped()).await;
        }
    }
}

impl Receiver {
    /// Not cancel safe: do not drop the future halfway and call it again.
    pub async fn receive(&mut self) -> Result<Message> {
        let mut length = [0; 2];
        self.read(&mut length).await?;
        let length = usize::from(u16::from_be_bytes(length));
        ensure!(length <= MAX_MESSAGE_SIZE, "message is too large");
        let mut body = vec![0; length];
        self.read(&mut body).await?;
        protocol::decode(&body)
    }

    async fn read(&mut self, buffer: &mut [u8]) -> Result<()> {
        self.0
            .read_exact(buffer)
            .await
            .context("Verbindung beendet")
    }
}

impl Channel {
    pub fn send_motion(&self, motion: Motion) -> Result<()> {
        self.0
            .send_datagram(protocol::encode(&motion)?.into())
            .context("movement not sent")
    }

    pub async fn receive_motion(&self) -> Result<Motion> {
        let bytes = self.0.read_datagram().await.context("Verbindung beendet")?;
        protocol::decode(&bytes)
    }

    /// Tells links to the same peer apart.
    pub fn id(&self) -> usize {
        self.0.stable_id()
    }

    /// How long a message takes there and back.
    pub fn latency(&self) -> Duration {
        self.0.rtt()
    }

    /// Resolves once the link is gone, for whatever reason.
    pub async fn closed(&self) {
        self.0.closed().await;
    }

    pub fn close(&self) {
        self.0.close(0u32.into(), b"");
    }
}

fn transport() -> Result<Arc<TransportConfig>> {
    let mut config = TransportConfig::default();
    config
        .max_idle_timeout(Some(IDLE_TIMEOUT.try_into()?))
        .keep_alive_interval(Some(KEEP_ALIVE))
        .max_concurrent_bidi_streams(1u32.into())
        // For the clipboard and for files sent directly.
        .max_concurrent_uni_streams(3u32.into());
    Ok(Arc::new(config))
}

/// The network port of this computer. Accepts and opens links alike, so the
/// peer can always call back at the address it sees.
#[derive(Clone)]
pub struct Port {
    endpoint: Endpoint,
    client: quinn::ClientConfig,
    /// A trusted peer with another version asks this computer to update.
    update_wanted: Arc<Notify>,
}

impl Port {
    pub fn open(port: u16, identity: &Identity, trust: Trust) -> Result<Self> {
        let mut server = quinn::ServerConfig::with_crypto(Arc::new(tls::server_config(
            identity,
            trust.clone(),
        )?));
        server.transport_config(transport()?);
        let mut client = quinn::ClientConfig::new(Arc::new(tls::client_config(identity, trust)?));
        client.transport_config(transport()?);
        let endpoint =
            Endpoint::server(server, (Ipv4Addr::UNSPECIFIED, port).into()).map_err(|error| {
                let text = if error.kind() == ErrorKind::AddrInUse {
                    tr!(
                        "Port {port} ist belegt. Läuft Borderust schon?",
                        "Port {port} is in use. Is Borderust already running?"
                    )
                } else {
                    tr!(
                        "Port {port} lässt sich nicht öffnen",
                        "Cannot open port {port}"
                    )
                };
                anyhow::Error::new(error).context(text)
            })?;
        Ok(Self {
            endpoint,
            client,
            update_wanted: Arc::default(),
        })
    }

    pub fn number(&self) -> Result<u16> {
        Ok(self.endpoint.local_addr()?.port())
    }

    /// Waits for the first caller who is trusted.
    pub async fn accept(&self) -> Result<Link> {
        // A stranger who connects slowly must not block the real peer.
        let mut attempts = JoinSet::new();
        loop {
            tokio::select! {
                incoming = self.endpoint.accept() => {
                    let incoming = incoming.context("Netzwerk-Port geschlossen")?;
                    attempts.spawn(accept(incoming, self.update_wanted.clone()));
                }
                // Matching only good links here would stop waiting for all others
                // as soon as one fails.
                Some(attempt) = attempts.join_next() => {
                    if let Ok(Ok(link)) = attempt {
                        return Ok(link);
                    }
                }
            }
        }
    }

    pub async fn connect(&self, addr: SocketAddrV4) -> Result<Link> {
        let connection = self
            .endpoint
            .connect_with(self.client.clone(), addr.into(), "borderust")?
            .await
            .with_context(|| {
                tr!(
                    "{addr} nicht erreichbar oder nicht vertraut",
                    "{addr} cannot be reached or is not trusted"
                )
            })?;
        within_hello_timeout(async {
            let (send, receive) = connection.open_bi().await?;
            match greet(connection.clone(), send, receive).await? {
                Greeting::Link(link) => Ok(*link),
                Greeting::OtherVersion(at, _) => Err(VersionMismatch { at }.into()),
            }
        })
        .await
    }

    /// Asks a peer that runs another version to update.
    pub async fn ask_for_update(&self, addr: SocketAddrV4) -> Result<()> {
        let connection = self
            .endpoint
            .connect_with(self.client.clone(), addr.into(), "borderust")?
            .await?;
        let (send, _receive) = connection.open_bi().await?;
        let mut sender = Sender(send);
        sender.send(&hello()).await?;
        sender.send(&Message::Update).await?;
        sender.finish().await;
        connection.close(0u32.into(), b"");
        Ok(())
    }

    /// Waits until a peer that runs another version asks for an update. Only
    /// means something while [`Port::accept`] is waiting, too.
    pub async fn update_wanted(&self) {
        self.update_wanted.notified().await;
    }

    /// Tells the peer that this computer is leaving.
    pub async fn close(&self) {
        self.endpoint.close(0u32.into(), b"");
        self.endpoint.wait_idle().await;
    }
}

async fn accept(incoming: Incoming, update_wanted: Arc<Notify>) -> Result<Link> {
    let connection = incoming.await?;
    within_hello_timeout(async {
        let (send, receive) = connection.accept_bi().await?;
        match greet(connection.clone(), send, receive).await? {
            Greeting::Link(link) => Ok(*link),
            Greeting::OtherVersion(at, mut receiver) => {
                // Whoever only wanted a link hangs up now.
                if receiver.receive().await? == Message::Update {
                    update_wanted.notify_one();
                }
                Err(VersionMismatch { at }.into())
            }
        }
    })
    .await
}

enum Greeting {
    Link(Box<Link>),
    OtherVersion(SocketAddrV4, Receiver),
}

fn hello() -> Message {
    Message::Hello {
        version: PROTOCOL_VERSION,
        name: host_name(),
    }
}

async fn within_hello_timeout(greeting: impl Future<Output = Result<Link>>) -> Result<Link> {
    match tokio::time::timeout(HELLO_TIMEOUT, greeting).await {
        Ok(result) => result.context("greeting failed"),
        Err(_) => bail!("Gegenstelle antwortet nicht"),
    }
}

async fn greet(connection: Connection, send: SendStream, receive: RecvStream) -> Result<Greeting> {
    let (mut sender, mut receiver) = (Sender(send), Receiver(receive));
    sender.send(&hello()).await?;
    let Message::Hello { version, name } = receiver.receive().await? else {
        bail!("peer did not introduce itself");
    };
    let SocketAddr::V4(address) = connection.remote_address() else {
        bail!("IPv6 is not supported yet");
    };
    if version != PROTOCOL_VERSION {
        return Ok(Greeting::OtherVersion(address, receiver));
    }
    let peer = connection
        .peer_identity()
        .and_then(|identity| identity.downcast::<Vec<CertificateDer>>().ok())
        .and_then(|certs| certs.first().map(Fingerprint::of))
        .context("peer did not identify itself")?;
    Ok(Greeting::Link(Box::new(Link {
        peer,
        address,
        // The name ends up in a terminal, so it must not carry control codes.
        peer_name: name.chars().filter(|c| !c.is_control()).take(64).collect(),
        sender,
        receiver,
        channel: Channel(connection),
    })))
}

/// What this computer is called, where the system does not tell.
static NAME: OnceLock<String> = OnceLock::new();

/// Counts from the first call on.
pub fn set_host_name(name: String) {
    let _ = NAME.set(name);
}

pub fn host_name() -> String {
    if let Some(name) = NAME.get() {
        return name.clone();
    }
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    #[cfg(not(windows))]
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname").ok();
    name.map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "unbenannt".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::{sleep, timeout};

    #[tokio::test]
    async fn a_failed_attempt_does_not_hide_the_next_one() {
        let (a, b) = (Identity::generate().unwrap(), Identity::generate().unwrap());
        let only = |who: &Identity| Trust::Only([who.fingerprint()].into());
        let port = Port::open(0, &a, only(&b)).unwrap();
        let peer = Port::open(0, &b, only(&a)).unwrap();
        let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port.number().unwrap());

        // Nobody answers yet, so the first call is given up.
        assert!(
            timeout(Duration::from_millis(300), peer.connect(addr))
                .await
                .is_err()
        );
        let call = tokio::spawn(async move { peer.connect(addr).await });
        sleep(Duration::from_millis(300)).await;

        let link = timeout(Duration::from_secs(10), port.accept()).await;
        assert_eq!(link.unwrap().unwrap().peer, b.fingerprint());
        call.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn another_version_can_be_asked_to_update() {
        let (a, b) = (Identity::generate().unwrap(), Identity::generate().unwrap());
        let only = |who: &Identity| Trust::Only([who.fingerprint()].into());
        let old = Port::open(0, &a, only(&b)).unwrap();
        let new = Port::open(0, &b, only(&a)).unwrap();
        let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, old.number().unwrap());

        // Says hello like a newer version would.
        let greet = async |words: &[Message]| {
            let connection = new
                .endpoint
                .connect_with(new.client.clone(), addr.into(), "borderust")
                .unwrap()
                .await
                .unwrap();
            let (send, _receive) = connection.open_bi().await.unwrap();
            let mut sender = Sender(send);
            for word in words {
                sender.send(word).await.unwrap();
            }
            sender.finish().await;
        };
        let hello = Message::Hello {
            version: PROTOCOL_VERSION + 1,
            name: "new".into(),
        };
        let wait = Duration::from_millis(300);
        tokio::select! {
            _ = old.accept() => panic!("versions do not match"),
            () = async {
                greet(std::slice::from_ref(&hello)).await;
                let asked = tokio::time::timeout(wait, old.update_wanted()).await;
                assert!(asked.is_err(), "nobody asked");
                greet(&[hello, Message::Update]).await;
                let asked = tokio::time::timeout(wait * 10, old.update_wanted()).await;
                assert!(asked.is_ok(), "nobody heard it");
            } => {}
        }
    }
}
