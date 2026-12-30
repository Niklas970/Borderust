## What's new in 0.3.0

**New**

- **Arrange screens freely** by drag and drop, each one on its own. A screen can stand between two screens of another computer, several computers can stand in a row, and all of them share one plan.
- **Choose where the keyboard types** (on Windows): where the mouse is, where you clicked last, always here or always on one computer. A shortcut sends only the keyboard back and forth. After "Where I clicked last", using the touchpad or touchscreen of the other computer fetches the keyboard, too.
- **Send files directly** to the downloads folder of the other computer.
- **Keep the mouse** on its computer with a shortcut.
- **A ring shows** where the mouse arrives.
- **Per computer:** switch off the clipboard, or swap keys such as Alt and Meta.
- **Passwords stay private:** what a password manager marks as secret is not sent.
- **Update both computers** also works when their versions do not match, from this version on.
- **The self-test helps with the firewall** on Windows and Linux.

**Fixed**

- **Jumping pointer:** the mouse no longer jumps to the middle of the screen when the other computer is off.
- **Swapped mouse buttons on Windows:** clicks from the other computer arrive correctly.
- **After standby** the computers connect again at once.
- **Security:** a single D-Bus message could cut Borderust off from the desktop on Linux or use up its memory (RUSTSEC-2026-0740).

**Update:** right in the settings of Borderust, on **both** computers. 0.3.0 cannot connect to 0.2.0.

## Installation

**Windows:** download and run `Borderust_*_x64-setup.exe` (no admin rights needed). SmartScreen warns because the setup is not signed: "More info" → "Run anyway".

**Linux:** download `Borderust_*_linux-x86_64-setup.run` and run it with `sh Borderust_*_linux-x86_64-setup.run` (no root needed). It needs KDE Plasma 6.1 or later on Wayland. The file without `setup` is the bare program.

Both computers need the same version. A guide is in the [README](https://github.com/Niklas970/Borderust#readme). Please report bugs as an [issue](https://github.com/Niklas970/Borderust/issues).

---

<details>
<summary><b>Deutsch</b> (zum Aufklappen)</summary>

## Neu in 0.3.0

**Neu**

- **Bildschirme frei anordnen** per Drag & Drop, jeden für sich. Ein Bildschirm darf zwischen zwei Bildschirmen eines anderen Rechners stehen, mehrere Rechner dürfen eine Reihe bilden, und alle nutzen denselben Plan.
- **Wähle, wo die Tastatur schreibt** (unter Windows): wo die Maus ist, wo du zuletzt klickst, immer hier oder immer auf einem Rechner. Ein Tastenkürzel schickt nur die Tastatur hin und her. Mit „Wo ich zuletzt klicke“ holt auch das Touchpad oder der Touchscreen des anderen Rechners die Tastatur.
- **Dateien direkt senden** in den Download-Ordner des anderen Rechners.
- **Maus festhalten:** Ein Tastenkürzel hält sie auf ihrem Rechner.
- **Ein Ring zeigt**, wo die Maus ankommt.
- **Je Rechner:** Zwischenablage abschalten oder Tasten wie Alt und Meta tauschen.
- **Passwörter bleiben privat:** Was ein Passwort-Manager als geheim markiert, wird nicht mitgeschickt.
- **Beide Rechner aktualisieren** klappt ab dieser Version auch, wenn die Versionen nicht zusammenpassen.
- **Der Selbsttest hilft bei der Firewall** unter Windows und Linux.

**Behoben**

- **Springender Zeiger:** Die Maus springt nicht mehr in die Bildschirmmitte, wenn der andere Rechner aus ist.
- **Vertauschte Maustasten unter Windows:** Klicks vom anderen Rechner kommen richtig an.
- **Nach dem Standby** verbinden sich die Rechner sofort wieder.
- **Sicherheit:** Eine einzelne D-Bus-Nachricht konnte Borderust unter Linux vom Desktop trennen oder viel Speicher belegen lassen (RUSTSEC-2026-0740).

**Update:** direkt in den Einstellungen von Borderust, auf **beiden** Rechnern. 0.3.0 kann sich nicht mit 0.2.0 verbinden.

## Installation (DE)

**Windows:** `Borderust_*_x64-setup.exe` herunterladen und starten (keine Admin-Rechte nötig). SmartScreen warnt, weil das Setup nicht signiert ist: „Weitere Informationen“ → „Trotzdem ausführen“.

**Linux:** `Borderust_*_linux-x86_64-setup.run` herunterladen und mit `sh Borderust_*_linux-x86_64-setup.run` starten (kein Root nötig). Nötig ist KDE Plasma ab 6.1 unter Wayland. Die Datei ohne `setup` ist das Programm allein.

Beide Rechner brauchen dieselbe Version. Eine Anleitung steht in der [README](https://github.com/Niklas970/Borderust/blob/main/README.de.md). Fehler bitte als [Issue](https://github.com/Niklas970/Borderust/issues) melden.

</details>
