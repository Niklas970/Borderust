//! Makes two strangers trust each other with a short code.
//!
//! Both sides show the same six digits if, and only if, nobody sits between
//! them. The digits depend on a random number from each side. The caller has to
//! commit to its number before it sees the other one, so an attacker cannot
//! search for numbers that produce a matching code. One guess in a million is
//! all that is left.

use anyhow::{Result, bail, ensure};
use rustls::crypto::aws_lc_rs;
use sha2::{Digest, Sha256};

use crate::{
    config::{Feel, Peer},
    identity::Fingerprint,
    link::Link,
    protocol::{Edge, Message},
    tr,
};

/// The questions the user has to answer.
pub trait Ask {
    fn same_code(&mut self, peer: &str, code: &str) -> impl Future<Output = Result<bool>>;
    fn edge(&mut self, peer: &str) -> impl Future<Output = Result<Edge>>;
    /// Everything is answered here, only the other user is still missing.
    fn wait_for_peer(&mut self, peer: &str);
}

/// Runs on both sides at once. The caller is the one who opened the link.
pub async fn pair(
    mut link: Link,
    own: Fingerprint,
    is_caller: bool,
    ask: &mut impl Ask,
) -> Result<Peer> {
    let nonce = random()?;
    let peer_nonce = if is_caller {
        let hash = commitment(own, &nonce);
        link.sender.send(&Message::PairCommit { hash }).await?;
        let peer_nonce = receive_nonce(&mut link).await?;
        link.sender.send(&Message::PairNonce { nonce }).await?;
        peer_nonce
    } else {
        let Message::PairCommit { hash } = link.receiver.receive().await? else {
            let name = &link.peer_name;
            bail!(
                "{}",
                tr!(
                    "{name} ist nicht im Kopplungsmodus",
                    "{name} is not ready for pairing"
                )
            );
        };
        link.sender.send(&Message::PairNonce { nonce }).await?;
        let peer_nonce = receive_nonce(&mut link).await?;
        ensure!(
            commitment(link.peer, &peer_nonce) == hash,
            tr!(
                "Die Kopplung wurde manipuliert",
                "Somebody interfered with the pairing"
            )
        );
        peer_nonce
    };
    let code = if is_caller {
        code([own, link.peer], [&nonce, &peer_nonce])
    } else {
        code([link.peer, own], [&peer_nonce, &nonce])
    };

    let name = link.peer_name.clone();
    let answers = async {
        ensure!(
            ask.same_code(&name, &code).await?,
            tr!(
                "Kopplung abgebrochen, weil die Codes verschieden sind",
                "Pairing cancelled because the codes differ"
            )
        );
        // One side is enough, the other follows from it.
        anyhow::Ok(if is_caller {
            Some(ask.edge(&name).await?)
        } else {
            None
        })
    };
    // The peer may confirm first or give up while the user is still reading.
    let mut early = None;
    let own_edge = {
        let mut answers = Box::pin(answers);
        let confirmation = link.receiver.receive();
        tokio::pin!(confirmation);
        loop {
            tokio::select! {
                own_edge = &mut answers => {
                    let own_edge = own_edge?;
                    link.sender.send(&Message::PairConfirm { edge: own_edge }).await?;
                    if early.is_none() {
                        drop(answers);
                        ask.wait_for_peer(&name);
                        early = Some(confirmation.await);
                    }
                    break own_edge;
                }
                message = &mut confirmation, if early.is_none() => {
                    if message.is_err() {
                        bail!(tr!("{name} hat die Kopplung abgebrochen", "{name} cancelled the pairing"));
                    }
                    early = Some(message);
                }
            }
        }
    };
    let peer_edge = match early {
        Some(Ok(Message::PairConfirm { edge })) => edge,
        _ => bail!(tr!(
            "{name} hat die Kopplung abgebrochen",
            "{name} cancelled the pairing"
        )),
    };
    let Some(edge) = own_edge.or(peer_edge.map(Edge::opposite)) else {
        bail!("{name} named no side of the screen");
    };
    let peer = Peer {
        name,
        fingerprint: link.peer,
        edge,
        address: link.address,
        mac: None,
        feel: Feel::default(),
        phone: false,
        passage: None,
        shortcut: None,
        clipboard: true,
    };
    // Closing right away could swallow our confirmation.
    link.sender.finish().await;
    link.channel.close();
    Ok(peer)
}

async fn receive_nonce(link: &mut Link) -> Result<[u8; 32]> {
    match link.receiver.receive().await? {
        Message::PairNonce { nonce } => Ok(nonce),
        _ => bail!("Unerwartete Antwort von {}", link.peer_name),
    }
}

fn random() -> Result<[u8; 32]> {
    let mut bytes = [0; 32];
    let source = aws_lc_rs::default_provider().secure_random;
    ensure!(source.fill(&mut bytes).is_ok(), "Keine Zufallszahlen");
    Ok(bytes)
}

fn commitment(caller: Fingerprint, nonce: &[u8; 32]) -> [u8; 32] {
    Sha256::new()
        .chain_update(b"borderust commitment")
        .chain_update(caller.as_bytes())
        .chain_update(nonce)
        .finalize()
        .into()
}

/// Six digits from both identities and both random numbers, caller first.
fn code(identities: [Fingerprint; 2], nonces: [&[u8; 32]; 2]) -> String {
    let hash = Sha256::new()
        .chain_update(b"borderust code")
        .chain_update(identities[0].as_bytes())
        .chain_update(identities[1].as_bytes())
        .chain_update(nonces[0])
        .chain_update(nonces[1])
        .finalize();
    let number = u64::from_be_bytes(hash[..8].try_into().expect("eight bytes")) % 1_000_000;
    format!("{:03} {:03}", number / 1000, number % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::Identity;

    #[test]
    fn the_code_depends_on_everything() {
        let id = || Identity::generate().unwrap().fingerprint();
        let (a, b, c) = (id(), id(), id());
        let (x, y) = (random().unwrap(), random().unwrap());
        let expected = code([a, b], [&x, &y]);
        assert_eq!(expected.len(), 7);
        for other in [
            code([a, c], [&x, &y]),
            code([c, b], [&x, &y]),
            code([a, b], [&y, &y]),
            code([a, b], [&x, &x]),
        ] {
            assert_ne!(other, expected);
        }
    }
}
