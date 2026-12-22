//! The encrypted connection between two computers, built on QUIC.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use quinn::{Connection, Endpoint, Incoming, RecvStream, SendStream, TransportConfig};

use crate::{
    identity::{Fingerprint, Identity},
    protocol::{self, MAX_MESSAGE_SIZE, Message, Motion, PROTOCOL_VERSION},
    tls,
};

/// After this long without a sign of life the link counts as lost. Kept short
/// because the pointer must return to its own screen when the peer vanishes.
const IDLE_TIMEOUT: Duration = Duration::from_secs(3);
const KEEP_ALIVE: Duration = Duration::from_millis(800);
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

/// An established link whose peer has proven its identity.
#[derive(Debug)]
pub struct Link {
    pub peer_name: String,
    pub sender: Sender,
    pub receiver: Receiver,
    pub motion: MotionChannel,
}

#[derive(Debug)]
pub struct Sender(SendStream);

#[derive(Debug)]
pub struct Receiver(RecvStream);

#[derive(Debug, Clone)]
pub struct MotionChannel(Connection);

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
}

impl Receiver {
    /// Not cancel safe: do not drop the future halfway and call it again.
    pub async fn receive(&mut self) -> Result<Message> {
        let mut length = [0; 2];
        self.read(&mut length).await?;
        let length = usize::from(u16::from_be_bytes(length));
        ensure!(length <= MAX_MESSAGE_SIZE, "Nachricht ist zu groß");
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

impl MotionChannel {
    pub fn send(&self, motion: Motion) -> Result<()> {
        self.0
            .send_datagram(protocol::encode(&motion)?.into())
            .context("Bewegung nicht gesendet")
    }

    pub async fn receive(&self) -> Result<Motion> {
        let bytes = self.0.read_datagram().await.context("Verbindung beendet")?;
        protocol::decode(&bytes)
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
        .max_concurrent_uni_streams(0u32.into());
    Ok(Arc::new(config))
}

/// Opens a port that accepts only the computer with the `trusted` fingerprint.
pub fn listen(addr: SocketAddr, identity: &Identity, trusted: Fingerprint) -> Result<Endpoint> {
    let tls = tls::server_config(identity, trusted)?;
    let mut config = quinn::ServerConfig::with_crypto(Arc::new(tls));
    config.transport_config(transport()?);
    Endpoint::server(config, addr).with_context(|| format!("Port {addr} nicht verfügbar"))
}

pub async fn accept(incoming: Incoming) -> Result<Link> {
    let connection = incoming.await.context("Gegenstelle abgelehnt")?;
    within_hello_timeout(async {
        let (send, receive) = connection.accept_bi().await?;
        greet(connection.clone(), send, receive).await
    })
    .await
}

/// The endpoint must stay alive as long as the link is in use.
pub async fn connect(
    addr: SocketAddr,
    identity: &Identity,
    trusted: Fingerprint,
) -> Result<(Endpoint, Link)> {
    let mut config = quinn::ClientConfig::new(Arc::new(tls::client_config(identity, trusted)?));
    config.transport_config(transport()?);
    let local: SocketAddr = if addr.is_ipv4() {
        ([0, 0, 0, 0], 0).into()
    } else {
        ([0u16; 8], 0).into()
    };
    let endpoint = Endpoint::client(local)?;
    let connection = endpoint
        .connect_with(config, addr, "grenzmaus")?
        .await
        .with_context(|| format!("{addr} nicht erreichbar oder nicht vertraut"))?;
    let link = within_hello_timeout(async {
        let (send, receive) = connection.open_bi().await?;
        greet(connection.clone(), send, receive).await
    })
    .await?;
    Ok((endpoint, link))
}

async fn within_hello_timeout(greeting: impl Future<Output = Result<Link>>) -> Result<Link> {
    match tokio::time::timeout(HELLO_TIMEOUT, greeting).await {
        Ok(result) => result.context("Begrüßung fehlgeschlagen"),
        Err(_) => bail!("Gegenstelle antwortet nicht"),
    }
}

async fn greet(connection: Connection, send: SendStream, receive: RecvStream) -> Result<Link> {
    let (mut sender, mut receiver) = (Sender(send), Receiver(receive));
    sender
        .send(&Message::Hello {
            version: PROTOCOL_VERSION,
            name: host_name(),
        })
        .await?;
    let Message::Hello { version, name } = receiver.receive().await? else {
        bail!("Gegenstelle hat sich nicht vorgestellt");
    };
    ensure!(
        version == PROTOCOL_VERSION,
        "Protokollversion {version} passt nicht zu {PROTOCOL_VERSION}. \
         Installiere auf beiden Rechnern dieselbe Version."
    );
    Ok(Link {
        // The name ends up in a terminal, so it must not carry control codes.
        peer_name: name.chars().filter(|c| !c.is_control()).take(64).collect(),
        sender,
        receiver,
        motion: MotionChannel(connection),
    })
}

fn host_name() -> String {
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    #[cfg(not(windows))]
    let name = std::fs::read_to_string("/proc/sys/kernel/hostname").ok();
    name.map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "unbenannt".to_owned())
}
