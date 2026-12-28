<p align="center"><a href="README.md">English</a> · <b>Deutsch</b></p>

<p align="center"><img src="assets/logo.svg" width="112" alt="Borderust logo"></p>

<h1 align="center">Borderust</h1>

<p align="center">
  <a href="https://github.com/Niklas970/Borderust/releases/latest"><img src="https://img.shields.io/github/v/release/Niklas970/Borderust?label=Download" alt="Neueste Version"></a>
  <a href="https://github.com/Niklas970/Borderust/actions/workflows/ci.yml"><img src="https://github.com/Niklas970/Borderust/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Niklas970/Borderust" alt="Lizenz MIT"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011%20%7C%20Linux%20(KDE%20%7C%20GNOME)-0078d4" alt="Windows 10 | 11 | Linux (KDE | GNOME)">
  <img src="https://img.shields.io/badge/status-alpha-e2793f" alt="Alpha">
  <a href="https://github.com/Niklas970/Borderust/stargazers"><img src="https://img.shields.io/github/stars/Niklas970/Borderust?style=flat" alt="Sterne"></a>
  <img src="https://img.shields.io/badge/Rust-stable-dea584?logo=rust&logoColor=white" alt="Rust">
</p>

<p align="center">
  Eine Maus und eine Tastatur für Windows und Linux: ein offener Software-KVM, wie Mouse without Borders mit Linux.<br>
  Schieb die Maus über den Bildschirmrand, und sie steuert den anderen Rechner.
</p>

<p align="center"><b><a href="https://github.com/Niklas970/Borderust/releases/latest">⬇ Download</a></b> · <a href="https://niklas970.github.io/Borderust/">Webseite</a> · <a href="#installation">Installation</a> · <a href="#erste-schritte">Erste Schritte</a></p>

<p align="center"><img src="assets/home.png" width="440" alt="Borderust ist verbunden und zeigt beide Bildschirme nebeneinander"></p>

> **Alpha.** Auf echter Hardware ist Borderust noch kaum erprobt. Fehler bitte als [Issue](https://github.com/Niklas970/Borderust/issues) melden.

## Warum Borderust

| | Borderust | [Mouse without Borders](https://learn.microsoft.com/windows/powertoys/mouse-without-borders) | [Deskflow](https://github.com/deskflow/deskflow) | [Lan Mouse](https://github.com/feschber/lan-mouse) |
|---|---|---|---|---|
| Lizenz | MIT | MIT | GPL-2.0 | GPL-3.0 |
| Windows und Linux zusammen | ja | nein (nur Windows) | ja | ja |
| Gemeinsame Zwischenablage | ja | ja | ja | noch nicht |
| macOS | nein | nein | ja | ja |

Stand Dezember 2026.

## Was Borderust kann

- **Über den Rand schieben.** Die Maus wechselt an der Seite, an der der andere Bildschirm steht: links, rechts, oben oder unten. Klicks und Scrollen gehen mit.
- **Die Tastatur kommt mit, oder bleibt.** Sie schreibt dort, wo die Maus ist. Unter Windows folgt sie auf Wunsch dem letzten Klick, auch auf Touchpad oder Touchscreen des anderen Rechners, oder bleibt auf einem Rechner, und ein Tastenkürzel schickt sie hin und her. So tippst du auf dem einen Rechner, während die Maus auf dem anderen ist.
- **Gemeinsame Zwischenablage.** Kopierte Texte, Bilder und Dateien gehen mit der Maus mit, auf Wunsch nur bei einzelnen Rechnern. Was ein Passwort-Manager als geheim markiert, bleibt da, wo es ist.
- **Dateien direkt senden.** Such Dateien aus, und sie landen im Download-Ordner des anderen Rechners. Ein Kopieren und Einfügen ist nicht nötig.
- **Frei anordnen.** Im Fenster ziehst du jeden einzelnen Bildschirm dorthin, wo er steht, mit Umschalt den ganzen Rechner. Ein Bildschirm darf auch zwischen zwei Bildschirmen eines anderen Rechners stehen, und mehrere Rechner dürfen eine Reihe bilden.
- **Einrichtung per Code.** Beide Rechner finden sich im Netzwerk und zeigen denselben sechsstelligen Code. Adressen und Schlüssel musst du nicht abtippen.
- **Verschlüsselt.** Danach nimmt Borderust nur noch gekoppelte Rechner an.
- **Zeigt, wo die Maus ist.** Das Fenster zeigt alle Bildschirme in ihrer echten Größe und wie schnell die Verbindung ist. Beim Wechsel erscheint kurz ein Hinweis, und ein Ring schließt sich um den Zeiger.
- **Kein Wechsel aus Versehen.** Stell eine Wartezeit am Rand oder eine Taste zum Halten ein, sperre die Ecken, oder lass Spiele im Vollbild die Maus behalten (Windows).
- **Tastenkürzel.** Eine Kombination deiner Wahl wechselt ohne den Rand hin und zurück. Jeder Rechner kann eine eigene haben. Eine weitere hält die Maus auf ihrem Rechner fest, bis du sie noch einmal drückst.
- **Jeder Rechner für sich.** Tempo der Maus und Richtung beim Scrollen stellst du je Rechner ein. Auf Wunsch wechselt die Maus nur dort, wo sich zwei Bildschirme berühren. Auch Tasten lassen sich tauschen, zum Beispiel Alt und Meta.
- **Zeigt, wo die Maus ist.** Auf Wunsch werden die Bildschirme dunkler, die sie verlassen hat, bis sie zurückkommt oder jemand den Rechner direkt benutzt.
- **Sperrt, weckt und hält wach.** Alle Rechner zusammen sperren, die anderen wach halten, solange du an einem arbeitest, und einen schlafenden über das Netzwerk aufwecken.
- **Kommt immer zurück.** Bricht die Verbindung ab, ist die Maus nach höchstens drei Sekunden wieder da. Eine Notfall-Taste holt sie sofort. Nach dem Aufwachen verbinden sich die Rechner in wenigen Sekunden wieder.
- **Ziehen bleibt sicher.** Mit gedrückter Maustaste wechselt die Maus nicht.
- **Hält sich im Hintergrund.** Läuft im Tray, zeigt dort den Zustand und lässt sich dort pausieren, startet auf Wunsch beim Anmelden und aktualisiert sich und die anderen Rechner mit einem Klick.
- **Sieht aus, wie du willst.** Neun Designs, neun Akzentfarben, Deutsch und Englisch.

## Fenster

<table>
  <tr>
    <td width="50%" valign="top"><img src="assets/code.png" alt="Code vergleichen"><br><b>Code vergleichen</b><br>Beide Rechner zeigen dieselben Ziffern.</td>
    <td width="50%" valign="top"><img src="assets/side.png" alt="Seite wählen"><br><b>Seite wählen</b><br>Ein Klick sagt, wo der andere Bildschirm steht.</td>
  </tr>
  <tr>
    <td width="50%" valign="top"><img src="assets/away.png" alt="Mehrere Rechner"><br><b>Mehrere Rechner</b><br>So viele du willst, hier im hellen Design.</td>
    <td width="50%" valign="top"><img src="assets/settings.png" alt="Einstellungen"><br><b>Einstellungen</b><br>Rand, Tastenkürzel, Zwischenablage, Design und mehr.</td>
  </tr>
</table>

## Installation

**Windows:** `Borderust_*_x64-setup.exe` aus den [Releases](https://github.com/Niklas970/Borderust/releases/latest) herunterladen und starten. Das Setup braucht keine Admin-Rechte. Es ist nicht signiert, deshalb warnt SmartScreen: „Weitere Informationen“ → „Trotzdem ausführen“. Fragt Windows beim ersten Start nach der Firewall, den Zugriff erlauben.

**Linux:** `Borderust_*_linux-x86_64-setup.run` aus den [Releases](https://github.com/Niklas970/Borderust/releases/latest) herunterladen und starten:

```sh
sh Borderust_*_linux-x86_64-setup.run
```

Das Setup braucht kein Root, installiert nach `~/.local/bin` und trägt Borderust ins Startmenü ein. `~/.local/bin/borderust-uninstall` entfernt es wieder.

Voraussetzung: Windows 10 oder 11 und Linux mit KDE Plasma ab 6.1 oder GNOME ab 46 unter Wayland. Beide Rechner brauchen dieselbe Version und dasselbe Netzwerk.

## Erste Schritte

1. Borderust auf beiden Rechnern starten.
2. Zeigen beide denselben Code, auf beiden **Ja, gleich** wählen.
3. Ein Rechner fragt, wo der andere Bildschirm steht. Der andere übernimmt die Gegenseite.
4. Unter Linux die Abfragen des Desktops bestätigen. GNOME fragt zweimal, und beide Male muss der Schalter oben an sein.

Beim nächsten Mal genügt der Start auf beiden Rechnern. **Rechner hinzufügen** koppelt einen weiteren. Schließt du das Fenster, läuft Borderust im Tray weiter. Dort kannst du es auch beenden.

**Notfall-Taste:** Win+Umschalt+Esc unter Windows, Meta+Umschalt+Esc unter Linux.

### Der andere Rechner wird nicht gefunden

Trag im Fenster seine Adresse ein. Auf mindestens einem Rechner muss die Firewall den UDP-Port 24850 durchlassen. War ein Rechner schon gekoppelt, wähle dort **Rechner hinzufügen**. Bei gekoppelten Rechnern hilft der Selbsttest: Unter Windows gibt er Borderust in der Firewall frei, unter Linux zeigt er den passenden Befehl für ufw oder firewalld.

### Etwas geht nicht

**Einstellungen → Programm → Selbsttest** prüft das Netzwerk, die Verbindung und was der Desktop erlaubt. **Diagnose kopieren** legt das Ergebnis samt den letzten Fehlern und dem letzten Absturz in die Zwischenablage, zum Beispiel für ein Issue.

## Datenschutz

Maus, Tastatur und Zwischenablage bleiben im eigenen Netzwerk. Es gibt kein Konto, keine Telemetrie und keine Werbung. Borderust fragt nur bei GitHub nach, ob es eine neue Version gibt. Im Netzwerk sichtbar sind der Rechnername und der Fingerabdruck des öffentlichen Schlüssels. Schlüssel und Einstellungen liegen in `%APPDATA%\borderust` oder `~/.config/borderust`. Mehr unter [Sicherheit](SECURITY.md).

## Grenzen

- Unter Linux verlässt die eigene Maus den Rechner nur an den Außenrändern, nicht zwischen zwei seiner eigenen Bildschirme. Eine Maus, die von einem anderen Rechner kommt, kann das auch dort.
- Fenster mit Administratorrechten und der Anmeldebildschirm von Windows lassen sich nicht steuern.
- Ohne angeschlossene Maus kann der Zeiger unter Windows unsichtbar sein.
- Eine Tastatur am Linux-Rechner geht immer mit der Maus mit oder bleibt dort, weil der Desktop nur beide zusammen hergibt.
- Ein Linux-Rechner erfährt nichts von Klicks. Folgt die Tastatur dem letzten Klick, holt sie dort schon eine Bewegung auf dem eigenen Touchpad.
- GNOME zeigt keine Hinweise und keinen Ring, dunkelt seine Bildschirme nicht ab und kennt keine Taste für den Rand. Tastenkürzel brauchen GNOME 48. Das Tray braucht die Erweiterung AppIndicator, die Ubuntu mitbringt. Ohne sie beendet das Schließen des Fensters Borderust.
- Andere Linux-Desktops wie Hyprland, Sway oder COSMIC gehen noch nicht, weil Programme dort die Bildschirmränder nicht beobachten dürfen.
- Kopierte Dateien: zusammen bis 16 GB, ohne Umstellung 1 GB. Verknüpfungen in Ordnern bleiben außen vor.
- Passwörter erkennt Borderust nur, wenn der Passwort-Manager sie markiert. Das tut zum Beispiel KeePassXC, Browser-Erweiterungen meist nicht. Selbst markierter Text wird normal geteilt.
- Unter Linux sperren Spiele im Vollbild die Maus nicht. Die Wartezeit am Rand hilft.
- Aufwecken geht nur über Kabel und wenn es im BIOS und im System erlaubt ist.

## Entwicklung

Rust für Kern und Oberfläche ([iced](https://iced.rs)).

| Pfad | Inhalt |
|---|---|
| `crates/core` | Suche, Kopplung, verschlüsselte Verbindung, Übergabe, Zwischenablage, Updates, Zugriff auf Maus und Tastatur |
| `crates/gui` | Das Programm `borderust`: Fenster, Einstellungen, Tray |
| `installer` | Setups für Windows und Linux |

```sh
cargo test
cargo run --release -p borderust
```

Vor einem Commit: `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test`. Neue Abhängigkeiten brauchen eine freizügige Lizenz (`cargo deny check`). Bitte keinen Code aus GPL-Projekten übernehmen, weil Borderust unter der MIT-Lizenz steht.

Die Bilder in `assets` erzeugt der Test `pictures`:

```sh
BORDERUST_PICTURES=/tmp/bilder cargo test -p borderust pictures -- --ignored
```

Die Webseite liegt in `site`. Der Workflow „Pages“ veröffentlicht sie, wenn sich `site` oder `assets` auf `main` ändern.

### Versionen

- **Release:** `0.1.0`, `0.1.1` und so weiter. Version in `Cargo.toml` erhöhen, `.github/release-notes.md` neu schreiben, dann den Workflow „Release“ starten.
- **Testversion:** `0.1.0.1`, `0.1.0.2` und so weiter, gezählt ab dem letzten Release. Der Workflow „Test build“ baut sie nach jeder Änderung an `main`, nicht für Pull Requests. Die Dateien hängen am jeweiligen Lauf unter „Artifacts“ und landen im Paket `borderust-test`. Dort findet sie das Programm, wenn **Testversionen anbieten** eingeschaltet ist.

Updates sind signiert. Die Workflows brauchen das Secret `TAURI_SIGNING_PRIVATE_KEY`. Es gehört zu `PUBLIC_KEY` in `crates/core/src/update.rs`.

## Lizenz

[MIT](LICENSE)
