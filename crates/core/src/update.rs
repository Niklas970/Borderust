//! Updates from inside the program: looks for a newer version, downloads it
//! and checks its signature against the key built into this program.
//!
//! A release carries `latest.json`. Test versions lie in a package of the
//! GitHub container registry.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;

#[cfg(unix)]
use crate::autostart;
use crate::tr;

const RELEASE: &str = "https://github.com/Niklas970/Borderust/releases/latest/download/latest.json";
const REGISTRY: &str = "https://ghcr.io/v2/niklas970/borderust-test";
const TOKEN: &str =
    "https://ghcr.io/token?service=ghcr.io&scope=repository:niklas970/borderust-test:pull";
const MANIFEST_TYPE: &str = "Accept: application/vnd.oci.image.manifest.v1+json";
/// Its private half is the secret `TAURI_SIGNING_PRIVATE_KEY` of the repository.
const PUBLIC_KEY: &str = "RWS3UFYNQF1zHWixKkU25F5dN7I2T/QgklvF33GeDdkr94n0zlKAF5Pt";
const PLATFORM: &str = if cfg!(windows) {
    "windows-x86_64"
} else {
    "linux-x86_64"
};
/// Test versions only come from this branch. Older ones of other branches are
/// still in the package.
const TEST_TAG: &str = "main";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Update {
    pub version: String,
    url: String,
    signature: String,
    /// The registry only answers with a token.
    from_registry: bool,
}

/// What to start after this program has ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Next {
    program: PathBuf,
    arguments: &'static [&'static str],
}

impl Next {
    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(self.arguments);
        command
    }

    #[cfg(windows)]
    pub fn start(&self) -> Result<()> {
        self.command().spawn()?;
        Ok(())
    }

    /// Only comes back if that fails.
    #[cfg(unix)]
    pub fn start(&self) -> Result<()> {
        use std::os::unix::process::CommandExt;
        // It keeps its options, but shows its window: someone just used it.
        let options = std::env::args_os().skip(1);
        let options = options.filter(|o| o != autostart::HIDDEN_ARG);
        // This also frees everything this program holds, such as its port.
        Err(self.command().args(options).exec().into())
    }
}

/// Whether a package manager installed this program and also updates it. Then
/// the file belongs to root. A test version would never come that way.
pub fn is_packaged() -> bool {
    cfg!(unix) && std::env::current_exe().is_ok_and(|program| belongs_to_a_package(&program))
}

fn belongs_to_a_package(program: &Path) -> bool {
    program.starts_with("/usr") && !program.starts_with("/usr/local")
}

/// The newest version, if it is newer than `current`.
pub fn check(current: &str, test_versions: bool) -> Result<Option<Update>> {
    let test_versions = test_versions && !is_packaged();
    let release = fetch(&[RELEASE]).and_then(|json| from_release(&json));
    let newest = if test_versions {
        let test = newest_test();
        // One of the two is enough.
        match (release, test) {
            (Err(error), Err(_)) => return Err(error),
            (release, test) => {
                let found = [release.ok(), test.ok()];
                found
                    .into_iter()
                    .flatten()
                    .max_by_key(|u| parts(&u.version))
            }
        }
    } else {
        Some(release?)
    };
    Ok(newest.filter(|u| newer(&u.version, current)))
}

/// Whether `version` came after `other`.
pub fn newer(version: &str, other: &str) -> bool {
    parts(version) > parts(other)
}

/// `0.1.0.3` is newer than `0.1.0` and older than `0.1.1`.
fn parts(version: &str) -> Vec<u32> {
    let version = version.trim_start_matches('v');
    version.split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

/// Under this name the file was signed.
fn file_name(version: &str) -> String {
    if cfg!(windows) {
        format!("Borderust_{version}_x64-setup.exe")
    } else {
        format!("Borderust_{version}_linux-x86_64")
    }
}

#[derive(Deserialize)]
struct Release {
    version: String,
    platforms: HashMap<String, Platform>,
}

#[derive(Deserialize)]
struct Platform {
    url: String,
    signature: String,
}

fn from_release(json: &[u8]) -> Result<Update> {
    let mut release: Release = serde_json::from_slice(json)?;
    let platform = release.platforms.remove(PLATFORM);
    let platform = platform.context("no file for this system")?;
    Ok(Update {
        version: release.version,
        url: platform.url,
        signature: platform.signature,
        from_registry: false,
    })
}

#[derive(Deserialize)]
struct Manifest {
    annotations: HashMap<String, String>,
    layers: Vec<Layer>,
}

#[derive(Deserialize)]
struct Layer {
    digest: String,
    #[serde(default)]
    annotations: HashMap<String, String>,
}

impl Manifest {
    fn version(&self) -> Option<&str> {
        self.annotations.get("version").map(String::as_str)
    }

    fn file(&self, name: &str) -> Result<String> {
        let title = "org.opencontainers.image.title";
        let named = |l: &&Layer| l.annotations.get(title).is_some_and(|t| t == name);
        let layer = self.layers.iter().find(named);
        let digest = &layer.context("test version without this file")?.digest;
        Ok(format!("{REGISTRY}/blobs/{digest}"))
    }
}

fn token() -> Result<String> {
    #[derive(Deserialize)]
    struct Token {
        token: String,
    }
    let token: Token = serde_json::from_slice(&fetch(&[TOKEN])?)?;
    Ok(format!("Authorization: Bearer {}", token.token))
}

fn newest_test() -> Result<Update> {
    let token = token()?;
    let url = format!("{REGISTRY}/manifests/{TEST_TAG}");
    let json = fetch(&["-H", &token, "-H", MANIFEST_TYPE, &url])?;
    let manifest: Manifest = serde_json::from_slice(&json)?;
    let version = manifest.version().context("test version without number")?;
    let name = file_name(version);
    let signature = manifest.file(&format!("{name}.sig"))?;
    let signature = fetch(&["-H", &token, &signature])?;
    Ok(Update {
        version: version.to_owned(),
        url: manifest.file(&name)?,
        signature: String::from_utf8(signature)?,
        from_registry: true,
    })
}

/// Windows and most Linux systems bring `curl` along.
fn curl() -> Command {
    let mut command = Command::new("curl");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
        .args(["--silent", "--show-error", "--fail", "--location"])
        .args(["--proto", "=https", "--connect-timeout", "15"])
        .args(["--speed-limit", "1000", "--speed-time", "30"])
        .stdin(Stdio::null());
    command
}

fn fetch(arguments: &[&str]) -> Result<Vec<u8>> {
    let output = curl().args(arguments).output().context("curl")?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(output.stdout)
}

fn verify(data: &[u8], signature: &str, name: &str, key: &PublicKey) -> Result<()> {
    let signature = String::from_utf8(STANDARD.decode(signature.trim())?)?;
    let signature = Signature::decode(&signature)?;
    key.verify(data, &signature, false)?;
    // Otherwise an old version could be passed off as a new one.
    let comment = signature.trusted_comment();
    let signed = comment.split('\t').find_map(|p| p.strip_prefix("file:"));
    ensure!(signed == Some(name), "signature of another file");
    Ok(())
}

/// Downloads and checks the update. It takes effect once this program has
/// ended and the returned one has started.
pub fn prepare(update: &Update, folder: &Path) -> Result<Next> {
    let name = file_name(&update.version);
    fs::create_dir_all(folder)?;
    let file = folder.join(&name);
    let mut download = curl();
    download.arg("--output").arg(&file);
    if update.from_registry {
        download.args(["-H", &token()?]);
    }
    let output = download.arg(&update.url).output().context("curl")?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    let key = PublicKey::from_base64(PUBLIC_KEY)?;
    if let Err(error) = verify(&fs::read(&file)?, &update.signature, &name, &key) {
        let _ = fs::remove_file(&file);
        return Err(error).with_context(|| {
            tr!(
                "Das Update ist nicht richtig signiert",
                "The update is not signed correctly"
            )
        });
    }
    replace(&file)
}

#[cfg(windows)]
fn replace(file: &Path) -> Result<Next> {
    Ok(Next {
        program: file.to_owned(),
        // The setup starts the new version afterwards.
        arguments: &["/S", "/UPDATE"],
    })
}

#[cfg(not(windows))]
fn replace(file: &Path) -> Result<Next> {
    use std::os::unix::fs::PermissionsExt;
    let program = std::env::current_exe()?;
    // In the same folder, because only there the last step is all or nothing.
    let draft = program.with_extension("new");
    let place = || -> Result<()> {
        fs::copy(file, &draft)?;
        fs::set_permissions(&draft, fs::Permissions::from_mode(0o755))?;
        Ok(fs::rename(&draft, &program)?)
    };
    place().with_context(|| {
        let program = program.display();
        tr!("{program} nicht ersetzbar", "Cannot replace {program}")
    })?;
    let _ = fs::remove_file(file);
    Ok(Next {
        program,
        arguments: &[],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_ordered() {
        let sorted = ["0.0.1", "0.0.1.9", "0.0.1.10", "0.0.2", "0.1.0", "v1.0.0"];
        assert!(sorted.is_sorted_by_key(|v| parts(v)));
        assert!(parts("0.1.0") == parts("v0.1.0"));
    }

    #[test]
    fn only_system_folders_belong_to_a_package() {
        let packaged = |p| belongs_to_a_package(Path::new(p));
        assert!(packaged("/usr/bin/borderust"));
        assert!(!packaged("/usr/local/bin/borderust"));
        assert!(!packaged("/home/anna/.local/bin/borderust"));
    }

    #[test]
    fn a_release_names_its_files() {
        let json = br#"{"version":"0.2.0","platforms":{
            "windows-x86_64":{"url":"https://a.invalid/w","signature":"s"},
            "linux-x86_64":{"url":"https://a.invalid/l","signature":"s"}}}"#;
        let update = from_release(json).unwrap();
        assert_eq!(update.version, "0.2.0");
        assert!(
            update
                .url
                .ends_with(if cfg!(windows) { "/w" } else { "/l" })
        );
        assert!(from_release(br#"{"version":"0.2.0","platforms":{}}"#).is_err());
    }

    #[test]
    fn a_test_version_names_its_files() {
        let json = r#"{"annotations":{"version":"0.0.1.9"},"layers":[
            {"digest":"sha256:aa","annotations":{"org.opencontainers.image.title":"a"}},
            {"digest":"sha256:bb","annotations":{"org.opencontainers.image.title":"b"}}]}"#;
        let manifest: Manifest = serde_json::from_str(json).unwrap();
        assert_eq!(manifest.version(), Some("0.0.1.9"));
        assert!(manifest.file("b").unwrap().ends_with("/blobs/sha256:bb"));
        assert!(manifest.file("c").is_err());
    }

    /// Test vector of the minisign-verify crate.
    #[test]
    fn only_the_signed_file_is_accepted() {
        let key = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
        let key = PublicKey::from_base64(key).unwrap();
        let signature = STANDARD.encode(
            "untrusted comment: signature from minisign secret key\n\
             RUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\n\
             trusted comment: timestamp:1633700835\tfile:test\tprehashed\n\
             wLMDjy9FLAuxZ3q4NlEvkgtyhrr0gtTu6KC4KBJdITbbOeAi1zBIYo0v4iTgt8jJpIidRJnp94ABQkJAgAooBQ==",
        );
        assert!(verify(b"test", &signature, "test", &key).is_ok());
        assert!(verify(b"tampered", &signature, "test", &key).is_err());
        assert!(verify(b"test", &signature, "another", &key).is_err());
        let ours = PublicKey::from_base64(PUBLIC_KEY).unwrap();
        assert!(verify(b"test", &signature, "test", &ours).is_err());
    }
}
