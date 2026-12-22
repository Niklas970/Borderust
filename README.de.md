<p align="center"><a href="README.md">English</a> · <b>Deutsch</b></p>

<p align="center"><img src="assets/logo.svg" width="112" alt="Borderust logo"></p>

<h1 align="center">Borderust</h1>

<p align="center">
  <a href="https://github.com/Niklas970/Borderust/releases/latest"><img src="https://img.shields.io/github/v/release/Niklas970/Borderust?label=Download" alt="Neueste Version"></a>
  <a href="https://github.com/Niklas970/Borderust/actions/workflows/ci.yml"><img src="https://github.com/Niklas970/Borderust/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Niklas970/Borderust" alt="Lizenz MIT"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011%20%7C%20Linux%20(KDE)-0078d4" alt="Windows 10 | 11 | Linux (KDE)">
  <img src="https://img.shields.io/badge/status-alpha-e2793f" alt="Alpha">
  <img src="https://img.shields.io/badge/Rust-stable-dea584?logo=rust&logoColor=white" alt="Rust">
</p>

<p align="center">
  Eine Maus für Windows und Linux.<br>
  Schieb sie über den Bildschirmrand, und sie steuert den anderen Rechner.
</p>

<p align="center"><b><a href="https://github.com/Niklas970/Borderust/releases/latest">⬇ Download</a></b> · <a href="#installation">Installation</a> · <a href="#erste-schritte">Erste Schritte</a></p>

<p align="center"><img src="assets/home.png" width="440" alt="Borderust ist verbunden und zeigt beide Bildschirme nebeneinander"></p>

> **Alpha.** Die Maus wechselt zwischen den Rechnern, die Tastatur noch nicht. Auf echter Hardware ist Borderust noch kaum erprobt. Fehler bitte als [Issue](https://github.com/Niklas970/Borderust/issues) melden.

## Was Borderust kann

- **Über den Rand schieben.** Die Maus wechselt an der Seite, an der der andere Bildschirm steht: links, rechts, oben oder unten. Klicks und Scrollen gehen mit.
- **Einrichtung per Code.** Beide Rechner finden sich im Netzwerk und zeigen denselben sechsstelligen Code. Adressen und Schlüssel musst du nicht abtippen.
- **Verschlüsselt.** Danach nimmt Borderust nur noch den gekoppelten Rechner an.
- **Zeigt, wo die Maus ist.** Das Fenster zeigt beide Bildschirme und auf welchem du gerade arbeitest.
- **Kommt immer zurück.** Bricht die Verbindung ab, ist die Maus nach höchstens drei Sekunden wieder da. Eine Notfall-Taste holt sie sofort.
- **Ziehen bleibt sicher.** Mit gedrückter Maustaste wechselt die Maus nicht.

## Fenster

<table>
  <tr>
    <td width="50%" valign="top"><img src="assets/code.png" alt="Code vergleichen"><br><b>Code vergleichen</b><br>Beide Rechner zeigen dieselben Ziffern.</td>
    <td width="50%" valign="top"><img src="assets/side.png" alt="Seite wählen"><br><b>Seite wählen</b><br>Ein Klick sagt, wo der andere Bildschirm steht.</td>
  </tr>
</table>

## Installation

**Windows:** `Borderust_*_x64-setup.exe` aus den [Releases](https://github.com/Niklas970/Borderust/releases/latest) herunterladen und starten. Das Setup braucht keine Admin-Rechte. Es ist nicht signiert, deshalb warnt SmartScreen: „Weitere Informationen“ → „Trotzdem ausführen“. Fragt Windows beim ersten Start nach der Firewall, den Zugriff erlauben.

**Linux:** `borderust-linux-x86_64` herunterladen und starten:

```sh
chmod +x borderust-linux-x86_64
./borderust-linux-x86_64
```

Voraussetzung: Windows 10 oder 11 und Linux mit KDE Plasma ab 6.1 unter Wayland. Beide Rechner brauchen dieselbe Version und dasselbe Netzwerk.

## Erste Schritte

1. Borderust auf beiden Rechnern starten.
2. Zeigen beide denselben Code, auf beiden **Ja, gleich** wählen.
3. Ein Rechner fragt, wo der andere Bildschirm steht. Der andere übernimmt die Gegenseite.
4. Unter Linux die Abfragen von KDE bestätigen.

Beim nächsten Mal genügt der Start auf beiden Rechnern.

**Notfall-Taste:** Win+Umschalt+Esc unter Windows, Meta+Umschalt+Esc unter KDE.

### Der andere Rechner wird nicht gefunden

Trag im Fenster seine Adresse ein. Auf mindestens einem Rechner muss die Firewall den UDP-Port 24850 durchlassen. War ein Rechner schon gekoppelt, wähle dort **Neu koppeln**.

## Datenschutz

Borderust arbeitet nur im eigenen Netzwerk, ohne Konto, Telemetrie und Werbung. Im Netzwerk sichtbar sind der Rechnername und der Fingerabdruck des öffentlichen Schlüssels. Schlüssel und Einstellungen liegen in `%APPDATA%\borderust` oder `~/.config/borderust`. Mehr unter [Sicherheit](SECURITY.md).

## Grenzen

- Die Tastatur bleibt beim eigenen Rechner. Unter KDE ist sie stumm, solange die Maus drüben ist.
- Unter Windows steht der eigene Mauszeiger währenddessen sichtbar in der Bildschirmmitte.
- Fenster mit Administratorrechten und der Anmeldebildschirm von Windows lassen sich nicht steuern.
- Ohne angeschlossene Maus kann der Zeiger unter Windows unsichtbar sein.
- Andere Linux-Desktops als KDE sind nicht getestet.
- Zwei Rechner, nicht mehr.

## Entwicklung

Rust für Kern und Oberfläche ([iced](https://iced.rs)).

| Pfad | Inhalt |
|---|---|
| `crates/core` | Suche, Kopplung, verschlüsselte Verbindung, Mausübergabe, Zugriff auf die Maus |
| `crates/gui` | Das Programm `borderust`: Fenster |
| `installer` | Windows-Setup |

```sh
cargo test
cargo run --release -p borderust
```

Vor einem Commit: `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test`. Neue Abhängigkeiten brauchen eine freizügige Lizenz (`cargo deny check`). Bitte keinen Code aus GPL-Projekten übernehmen, weil Borderust unter der MIT-Lizenz steht.

Die Bilder in `assets` erzeugt der Test `pictures`:

```sh
BORDERUST_PICTURES=/tmp/bilder cargo test -p borderust pictures -- --ignored
```

### Versionen

- **Release:** `0.1.0`, `0.1.1` und so weiter. Version in `Cargo.toml` erhöhen, `.github/release-notes.md` neu schreiben, dann den Workflow „Release“ starten.
- **Testversion:** `0.1.0.1`, `0.1.0.2` und so weiter, gezählt ab dem letzten Release. Der Workflow „Test build“ baut sie für jeden Pull Request und für `main`. Die Dateien hängen am jeweiligen Lauf unter „Artifacts“.

## Lizenz

[MIT](LICENSE)
