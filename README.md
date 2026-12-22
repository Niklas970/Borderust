<p align="center"><b>English</b> · <a href="README.de.md">Deutsch</a></p>

<p align="center"><img src="assets/logo.svg" width="112" alt="Borderust logo"></p>

<h1 align="center">Borderust</h1>

<p align="center">
  <a href="https://github.com/Niklas970/Borderust/releases/latest"><img src="https://img.shields.io/github/v/release/Niklas970/Borderust?label=Download" alt="Latest version"></a>
  <a href="https://github.com/Niklas970/Borderust/actions/workflows/ci.yml"><img src="https://github.com/Niklas970/Borderust/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Niklas970/Borderust" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011%20%7C%20Linux%20(KDE)-0078d4" alt="Windows 10 | 11 | Linux (KDE)">
  <img src="https://img.shields.io/badge/status-alpha-e2793f" alt="Alpha">
  <img src="https://img.shields.io/badge/Rust-stable-dea584?logo=rust&logoColor=white" alt="Rust">
</p>

<p align="center">
  One mouse for Windows and Linux.<br>
  Push it over the edge of the screen and it controls the other computer.
</p>

<p align="center"><b><a href="https://github.com/Niklas970/Borderust/releases/latest">⬇ Download</a></b> · <a href="#installation">Installation</a> · <a href="#getting-started">Getting started</a></p>

<p align="center"><img src="assets/home.png" width="440" alt="Borderust is connected and shows both screens side by side"></p>

> **Alpha.** The mouse moves between the computers, the keyboard does not yet. Borderust has hardly been tested on real hardware. Please report problems as an [issue](https://github.com/Niklas970/Borderust/issues). The window is in German for now.

## What Borderust does

- **Push it over the edge.** The mouse switches on the side where the other screen stands: left, right, top or bottom. Clicks and scrolling go along.
- **Pairing by code.** Both computers find each other in the network and show the same six digits. There are no addresses or keys to type.
- **Encrypted.** From then on Borderust accepts only the paired computer.
- **Shows where the mouse is.** The window shows both screens and the one you are working on.
- **Always comes back.** If the connection breaks, the mouse returns within three seconds. An emergency key brings it back at once.
- **Dragging stays safe.** The mouse does not switch while a button is held.

## Window

<table>
  <tr>
    <td width="50%" valign="top"><img src="assets/code.png" alt="Compare the code"><br><b>Compare the code</b><br>Both computers show the same digits.</td>
    <td width="50%" valign="top"><img src="assets/side.png" alt="Choose the side"><br><b>Choose the side</b><br>One click says where the other screen stands.</td>
  </tr>
</table>

## Installation

**Windows:** download `Borderust_*_x64-setup.exe` from [Releases](https://github.com/Niklas970/Borderust/releases/latest) and run it. The setup needs no admin rights. It is not signed, so SmartScreen warns: "More info" → "Run anyway". If Windows asks about the firewall on the first start, allow the access.

**Linux:** download `borderust-linux-x86_64` and start it:

```sh
chmod +x borderust-linux-x86_64
./borderust-linux-x86_64
```

Requirements: Windows 10 or 11, and Linux with KDE Plasma 6.1 or later on Wayland. Both computers need the same version and the same network.

## Getting started

1. Start Borderust on both computers.
2. If both show the same code, choose **Ja, gleich** (yes, the same) on both.
3. One computer asks where the other screen stands: **Oben** (top), **Links** (left), **Rechts** (right) or **Unten** (bottom). The other one takes the opposite side.
4. On Linux, confirm the questions from KDE.

Next time, starting it on both computers is enough.

**Emergency key:** Win+Shift+Esc on Windows, Meta+Shift+Esc on KDE.

### The other computer is not found

Enter its address in the window. On at least one computer the firewall has to let UDP port 24850 through. If a computer was paired before, choose **Neu koppeln** (pair again) there.

## Privacy

Borderust works in your own network only, with no account, no telemetry and no ads. Visible in the network are the computer name and the fingerprint of the public key. Keys and settings are stored in `%APPDATA%\borderust` or `~/.config/borderust`. More under [Security](SECURITY.md).

## Limits

- The keyboard stays with its own computer. On KDE it is silent while the mouse is away.
- On Windows the own pointer stays visible in the middle of the screen meanwhile.
- Windows running as administrator and the Windows sign-in screen cannot be controlled.
- Without a mouse attached, the pointer may be invisible on Windows.
- Linux desktops other than KDE are untested.
- Two computers, not more.

## Development

Rust for the core and the interface ([iced](https://iced.rs)).

| Path | Contents |
|---|---|
| `crates/core` | Discovery, pairing, encrypted link, handover, access to the mouse |
| `crates/gui` | The `borderust` program: window |
| `installer` | Windows setup |

```sh
cargo test
cargo run --release -p borderust
```

Before a commit: `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test`. New dependencies need a permissive license (`cargo deny check`). Please do not take code from GPL projects, because Borderust is MIT-licensed.

The pictures in `assets` come from the test `pictures`:

```sh
BORDERUST_PICTURES=/tmp/pictures cargo test -p borderust pictures -- --ignored
```

### Versions

- **Release:** `0.1.0`, `0.1.1` and so on. Raise the version in `Cargo.toml`, rewrite `.github/release-notes.md`, then run the "Release" workflow.
- **Test version:** `0.1.0.1`, `0.1.0.2` and so on, counted from the latest release. The "Test build" workflow builds them for every pull request and for `main`. The files are attached to the run under "Artifacts".

## License

[MIT](LICENSE)
