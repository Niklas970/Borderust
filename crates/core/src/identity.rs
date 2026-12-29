//! The long-lived key pair of this computer and the fingerprints of others.

use std::{fmt, fs, io::Write, path::Path, str::FromStr};

use anyhow::{Context, Result, bail, ensure};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};

const CERT_FILE: &str = "identity.crt";
const KEY_FILE: &str = "identity.key";

/// SHA-256 of a certificate. Two computers trust each other by fingerprint.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    pub fn of(cert: &CertificateDer<'_>) -> Self {
        Self(Sha256::digest(cert).into())
    }

    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, byte) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(":")?;
            }
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl FromStr for Fingerprint {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let mut bytes = [0; 32];
        let mut parts = text.trim().split(':');
        for byte in &mut bytes {
            let part = parts.next().context("fingerprint is too short")?;
            ensure!(
                part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit()),
                "fingerprint contains invalid characters"
            );
            *byte = u8::from_str_radix(part, 16)?;
        }
        ensure!(parts.next().is_none(), "fingerprint is too long");
        Ok(Self(bytes))
    }
}

pub struct Identity {
    pub(crate) cert: CertificateDer<'static>,
    pub(crate) key: PrivateKeyDer<'static>,
}

impl Identity {
    pub fn generate() -> Result<Self> {
        let pair = rcgen::generate_simple_self_signed(["borderust".to_owned()])
            .context("cannot create a key pair")?;
        Ok(Self {
            cert: pair.cert.der().clone(),
            key: PrivatePkcs8KeyDer::from(pair.signing_key.serialize_der()).into(),
        })
    }

    /// Reads the identity from `dir`, creating it on first use.
    pub fn load_or_create(dir: &Path) -> Result<Self> {
        let (cert_path, key_path) = (dir.join(CERT_FILE), dir.join(KEY_FILE));
        match (cert_path.exists(), key_path.exists()) {
            (true, true) => {
                let key = fs::read(&key_path).context("cannot read the key")?;
                Ok(Self {
                    cert: fs::read(&cert_path)
                        .context("cannot read the certificate")?
                        .into(),
                    key: PrivatePkcs8KeyDer::from(key).into(),
                })
            }
            (false, false) => {
                let identity = Self::generate()?;
                fs::create_dir_all(dir)
                    .with_context(|| format!("cannot create the folder {}", dir.display()))?;
                write_new(&key_path, identity.key.secret_der())?;
                write_new(&cert_path, &identity.cert)?;
                Ok(identity)
            }
            // Replacing half an identity would silently break existing pairings.
            _ => bail!(
                "In {} fehlt {CERT_FILE} oder {KEY_FILE}. Stelle die Datei wieder her \
                 oder lösche beide, um neu zu koppeln.",
                dir.display()
            ),
        }
    }

    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint::of(&self.cert)
    }
}

/// Creates a file that only the current user can read. On Windows the user's
/// profile folder already restricts access.
fn write_new(path: &Path, content: &[u8]) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .and_then(|mut file| file.write_all(content))
        .with_context(|| format!("cannot write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_survives_a_round_trip() {
        let fingerprint = Identity::generate().unwrap().fingerprint();
        let parsed: Fingerprint = fingerprint.to_string().parse().unwrap();
        assert_eq!(parsed, fingerprint);
    }

    #[test]
    fn malformed_fingerprints_are_refused() {
        let valid = Identity::generate().unwrap().fingerprint().to_string();
        for text in ["", "ab:cd", &format!("{valid}:00"), &valid.replace(':', "")] {
            assert!(text.parse::<Fingerprint>().is_err(), "{text}");
        }
        assert!(format!("+1{}", &valid[2..]).parse::<Fingerprint>().is_err());
    }

    #[test]
    fn identity_is_kept_between_starts() {
        let dir = tempfile::tempdir().unwrap();
        let first = Identity::load_or_create(dir.path()).unwrap().fingerprint();
        let second = Identity::load_or_create(dir.path()).unwrap().fingerprint();
        assert_eq!(first, second);
    }

    #[test]
    fn half_an_identity_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        Identity::load_or_create(dir.path()).unwrap();
        fs::remove_file(dir.path().join(CERT_FILE)).unwrap();
        assert!(Identity::load_or_create(dir.path()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn key_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        Identity::load_or_create(dir.path()).unwrap();
        let mode = fs::metadata(dir.path().join(KEY_FILE)).unwrap();
        assert_eq!(mode.permissions().mode() & 0o777, 0o600);
    }
}
