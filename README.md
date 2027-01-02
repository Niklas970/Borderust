<p align="center"><b>English</b> · <a href="README.de.md">Deutsch</a></p>

<p align="center"><img src="assets/logo.svg" width="112" alt="Borderust logo"></p>

<h1 align="center">Borderust</h1>

<p align="center">
  <a href="https://github.com/Niklas970/Borderust/releases/latest"><img src="https://img.shields.io/github/v/release/Niklas970/Borderust?label=Download" alt="Latest version"></a>
  <a href="https://github.com/Niklas970/Borderust/actions/workflows/ci.yml"><img src="https://github.com/Niklas970/Borderust/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Niklas970/Borderust" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011%20%7C%20Linux%20(KDE)-0078d4" alt="Windows 10 | 11 | Linux (KDE)">
  <img src="https://img.shields.io/badge/status-alpha-e2793f" alt="Alpha">
  <a href="https://github.com/Niklas970/Borderust/stargazers"><img src="https://img.shields.io/github/stars/Niklas970/Borderust?style=flat" alt="Stars"></a>
  <img src="https://img.shields.io/badge/Rust-stable-dea584?logo=rust&logoColor=white" alt="Rust">
</p>

<p align="center">
  One mouse and one keyboard for Windows and Linux: an open software KVM, like Mouse without Borders with Linux.<br>
  Push the mouse over the edge of the screen and it controls the other computer.
</p>

<p align="center"><b><a href="https://github.com/Niklas970/Borderust/releases/latest">⬇ Download</a></b> · <a href="https://niklas970.github.io/Borderust/">Website</a> · <a href="#installation">Installation</a> · <a href="#getting-started">Getting started</a></p>

<p align="center"><img src="assets/home.png" width="440" alt="Borderust is connected and shows both screens side by side"></p>

> **Alpha.** Borderust has hardly been tested on real hardware. Please report problems as an [issue](https://github.com/Niklas970/Borderust/issues).

## Why Borderust

| | Borderust | [Mouse without Borders](https://learn.microsoft.com/windows/powertoys/mouse-without-borders) | [Deskflow](https://github.com/deskflow/deskflow) | [Lan Mouse](https://github.com/feschber/lan-mouse) |
|---|---|---|---|---|
| License | MIT | MIT | GPL-2.0 | GPL-3.0 |
| Windows and Linux together | yes | no (Windows only) | yes | yes |
| Shared clipboard | yes | yes | yes | not yet |
| macOS | no | no | yes | yes |

As of December 2026.

## What Borderust does

- **Push it over the edge.** The mouse switches on the side where the other screen stands: left, right, top or bottom. Clicks and scrolling go along.
- **The keyboard follows, or stays.** It types where the mouse is. On Windows you can also let it follow the last click, also on the touchpad or touchscreen of the other computer, or stay on one computer, and a shortcut sends it back and forth. So you can type on one computer while the mouse is on the other.
- **Shared clipboard.** Copied texts, pictures and files go along with the mouse, if you like only for some computers. What a password manager marks as secret stays where it is.
- **Send files directly.** Choose files and they end up in the downloads folder of the other computer, without copy and paste.
- **From the phone, too.** The Android app is a touchpad and a keyboard for the computer and sends texts and files back and forth. More under [Phone](#phone).
- **Arrange freely.** Drag every single screen in the window to where it stands, with Shift the whole computer. A screen can also stand between two screens of another computer, and several computers can stand in a row.
- **Pairing by code.** Both computers find each other in the network and show the same six digits. There are no addresses or keys to type.
- **Encrypted.** From then on Borderust accepts only paired computers.
- **Shows where the mouse is.** The window shows all screens with their real sizes, and how fast the connection is. A short note appears when the mouse switches, and a ring closes around the pointer.
- **No switching by accident.** Set a delay at the edge or a key to hold, lock the corners, or let fullscreen games keep the mouse (Windows).
- **Keyboard shortcuts.** Any combination switches back and forth without the edge. Every computer can have its own. One more keeps the mouse on its computer until you press it again.
- **Every computer its own way.** Set the speed of the mouse and the direction of scrolling for each computer. If you like, the mouse switches only where two screens touch. Keys can trade places, too, for example Alt and Meta.
- **Shows where the mouse is.** If you like, the screens it has left get darker, until it comes back or somebody uses that computer directly.
- **Locks, wakes and keeps awake.** Lock all computers together, keep the others awake while you work on one, and wake a sleeping one over the network.
- **Always comes back.** If the connection breaks, the mouse returns within three seconds. An emergency key brings it back at once. After waking up, the computers connect again within a few seconds.
- **Dragging stays safe.** The mouse does not switch while a button is held.
- **Stays out of the way.** Lives in the tray, shows its state and can be paused there, starts when you sign in if you like, and updates itself and the other computers with one click.
- **Looks like you want.** Nine looks, nine accent colours, German and English.

## Window

<table>
  <tr>
    <td width="50%" valign="top"><img src="assets/code.png" alt="Compare the code"><br><b>Compare the code</b><br>Both computers show the same digits.</td>
    <td width="50%" valign="top"><img src="assets/side.png" alt="Choose the side"><br><b>Choose the side</b><br>One click says where the other screen stands.</td>
  </tr>
  <tr>
    <td width="50%" valign="top"><img src="assets/away.png" alt="Several computers"><br><b>Several computers</b><br>As many as you like, here in the light look.</td>
    <td width="50%" valign="top"><img src="assets/settings.png" alt="Settings"><br><b>Settings</b><br>Edge, shortcut, clipboard, look and more.</td>
  </tr>
</table>

## Installation

**Windows:** download `Borderust_*_x64-setup.exe` from [Releases](https://github.com/Niklas970/Borderust/releases/latest) and run it. The setup needs no admin rights. It is not signed, so SmartScreen warns: "More info" → "Run anyway". If Windows asks about the firewall on the first start, allow the access.

**Linux:** download `Borderust_*_linux-x86_64-setup.run` from [Releases](https://github.com/Niklas970/Borderust/releases/latest) and run it:

```sh
sh Borderust_*_linux-x86_64-setup.run
```

The setup needs no root, installs to `~/.local/bin` and adds Borderust to the start menu. `~/.local/bin/borderust-uninstall` removes it again.

Requirements: Windows 10 or 11, and Linux with KDE Plasma 6.1 or later on Wayland. Both computers need the same version and the same network.

## Getting started

1. Start Borderust on both computers.
2. If both show the same code, choose **Yes, the same** on both.
3. One computer asks where the other screen stands: **Above**, **Left**, **Right** or **Below**. The other one takes the opposite side.
4. On Linux, confirm the questions from KDE.

Next time, starting it on both computers is enough. **Add computer** pairs one more. Closing the window leaves Borderust running in the tray, where you can also quit it.

**Emergency key:** Win+Shift+Esc on Windows, Meta+Shift+Esc on KDE.

### The other computer is not found

Enter its address in the window. On at least one computer the firewall has to let UDP port 24850 through. If a computer was paired before, choose **Add computer** there. For paired computers the self-test helps: on Windows it allows Borderust in the firewall, on Linux it shows the right command for ufw or firewalld.

### Something does not work

**Settings → Program → Self-test** checks the network, the connection and what the desktop allows. **Copy report** puts the result, the latest errors and the last crash into the clipboard, for example for an issue.

## Phone

> The app will come with the version after 0.3.0.

<p align="center"><img src="assets/phone-home.png" width="260" alt="The app is connected to a computer"> <img src="assets/phone-pad.png" width="260" alt="The touchpad with extra keys"></p>

- **Touchpad and keyboard.** One finger moves the mouse, a tap clicks, two fingers scroll or click right. The keyboard of the phone types on the computer, with extra keys like Ctrl, Alt, Esc and the arrows.
- **Texts.** A text from the phone ends up in the clipboard of the computer, and a button brings that clipboard to the phone.
- **Files.** They end up in the downloads folder on both sides. Other apps can send them with **Share**.

To set it up:

1. Open `Borderust_*_android.apk` from [Releases](https://github.com/Niklas970/Borderust/releases/latest) on the phone and allow installing from this source. It needs Android 10 or later.
2. Choose **Add computer** on the computer, and **Pair** in the app.
3. Compare the code on both and confirm it.

The phone and the computer have to be in the same network. In a guest network, devices often cannot see each other. The mouse of the computer cannot move to the phone yet.

## Privacy

Mouse, keyboard and clipboard stay in your own network. There is no account, no telemetry and no ads. Borderust only asks GitHub whether there is a new version. Visible in the network are the computer name and the fingerprint of the public key. Keys and settings are stored in `%APPDATA%\borderust` or `~/.config/borderust`. More under [Security](SECURITY.md).

## Limits

- On KDE, the computer's own mouse leaves at the outer edges only, not between two of its own screens. A mouse that comes from another computer can leave there.
- Windows running as administrator and the Windows sign-in screen cannot be controlled.
- Without a mouse attached, the pointer may be invisible on Windows.
- A keyboard attached to a Linux computer always goes along with the mouse or stays there, because the desktop only hands out both together.
- A Linux computer does not learn about clicks. If the keyboard follows the last click, moving on its own touchpad is enough to fetch it.
- Linux desktops other than KDE are untested.
- Android only hands the clipboard to the app that is open. So with a phone it does not go along by itself, but at the press of a button.
- The keyboard of the phone knows the German and the US layout of the computer. Send other characters as a text.
- Copied files: up to 16 GB together, 1 GB unless you change it. Links inside folders are left out.
- Borderust only recognizes passwords that the password manager marks, as KeePassXC does. Browser extensions mostly do not. Text you select and copy yourself is shared as usual.
- On Linux, fullscreen games do not lock the mouse. The delay at the edge helps.
- Waking works over a cable and only if it is allowed in the BIOS and in the system.

## Development

Rust for the core and the interface ([iced](https://iced.rs)).

| Path | Contents |
|---|---|
| `crates/core` | Discovery, pairing, encrypted link, handover, clipboard, updates, access to mouse and keyboard |
| `crates/gui` | The `borderust` program: window, settings, tray |
| `crates/mobile` | The part of the phone app in Rust |
| `android` | The app for Android in Kotlin with Compose |
| `installer` | Setups for Windows and Linux |

```sh
cargo test
cargo run --release -p borderust
```

Before a commit: `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test`. New dependencies need a permissive license (`cargo deny check`). Please do not take code from GPL projects, because Borderust is MIT-licensed.

The pictures in `assets` come from the test `pictures`:

```sh
BORDERUST_PICTURES=/tmp/pictures cargo test -p borderust pictures -- --ignored
```

The website is in `site`. The "Pages" workflow publishes it when `site` or `assets` change on `main`.

The app for Android needs the Android SDK with the NDK, Java 21 and the Rust targets `aarch64-linux-android`, `armv7-linux-androideabi` and `x86_64-linux-android`:

```sh
cargo install --locked cargo-ndk
cd android
./gradlew :app:testDebugUnitTest :app:lintDebug :app:assembleDebug
```

`-Ptargets=arm64-v8a` builds for common phones only. The tests draw the pictures of the app if `BORDERUST_PICTURES` names a folder.

### Versions

- **Release:** `0.1.0`, `0.1.1` and so on. Raise the version in `Cargo.toml`, rewrite `.github/release-notes.md`, then run the "Release" workflow.
- **Test version:** `0.1.0.1`, `0.1.0.2` and so on, counted from the latest release. The "Test build" workflow builds them after every change to `main`, not for pull requests. The files are attached to the run under "Artifacts" and go to the package `borderust-test`, and programs with **Offer test versions** turned on find them there.

Updates are signed. The workflows need the secret `TAURI_SIGNING_PRIVATE_KEY`. It belongs to `PUBLIC_KEY` in `crates/core/src/update.rs`.

The APK is only built if the secrets `ANDROID_KEYSTORE` (what the second command prints) and `ANDROID_KEYSTORE_PASSWORD` exist, too. The key has to stay the same forever, or Android refuses updates:

```sh
keytool -genkeypair -keystore borderust.p12 -storetype PKCS12 -alias borderust -keyalg RSA -keysize 4096 -validity 10000 -dname CN=Borderust
base64 -w0 borderust.p12
```

## License

[MIT](LICENSE)
