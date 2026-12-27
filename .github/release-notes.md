## What's new in 0.2.0

**New**

- **Copy folders and large files** from one computer to the other.
- **More control over the switch:** only while a key is held, a separate edge for each screen, and shortcuts you choose freely.
- **Settings per computer**, a larger screen plan, and the whole window works with the keyboard.
- **Dim the screens without the mouse** and hide the pointer on Windows.
- **Keep the other computers awake** while you work.
- **Tray:** shows the state and pauses Borderust.
- **Update both computers** with one click, once both run 0.2.0.
- **"One moment …" shows the steps** and says what helps when one takes too long. "Copy diagnosis" collects what a bug report needs.

**Fixed**

- **Stuck key on KDE:** the other computer could repeat the first key over and over.
- **Security:** a single D-Bus message could cut Borderust off from the tray and from KDE's prompts (RUSTSEC-2026-0724).

**Update:** right in the settings of Borderust, on **both** computers. 0.2.0 cannot connect to 0.1.x. Version 0.1.0 cannot update itself, so please install by hand once.

## Installation

**Windows:** download and run `Borderust_*_x64-setup.exe` (no admin rights needed). SmartScreen warns because the setup is not signed: "More info" → "Run anyway".

**Linux:** download `Borderust_*_linux-x86_64-setup.run` and run it with `sh Borderust_*_linux-x86_64-setup.run` (no root needed). It needs KDE Plasma 6.1 or later on Wayland. The file without `setup` is the bare program.

Both computers need the same version. A guide is in the [README](https://github.com/Niklas970/Borderust#readme). Please report bugs as an [issue](https://github.com/Niklas970/Borderust/issues).

---

<details>
<summary><b>Deutsch</b> (zum Aufklappen)</summary>

## Neu in 0.2.0

**Neu**

- **Ordner und große Dateien kopieren** von einem Rechner zum anderen.
- **Mehr Kontrolle beim Wechsel:** nur mit gedrückter Taste, ein eigener Rand je Bildschirm und frei wählbare Tastenkürzel.
- **Einstellungen je Rechner**, ein größerer Bildschirmplan, und das ganze Fenster lässt sich mit der Tastatur bedienen.
- **Bildschirme ohne Maus abdunkeln** und den Zeiger unter Windows verstecken.
- **Andere Rechner wach halten**, solange du arbeitest.
- **Tray:** zeigt den Zustand und pausiert Borderust.
- **Beide Rechner aktualisieren** mit einem Klick, sobald auf beiden 0.2.0 läuft.
- **„Einen Moment …“ zeigt die Schritte** und sagt, was hilft, wenn einer zu lange dauert. „Diagnose kopieren“ sammelt, was in eine Fehlermeldung gehört.

**Behoben**

- **Hängende Taste unter KDE:** Der andere Rechner konnte die erste Taste endlos wiederholen.
- **Sicherheit:** Eine einzelne D-Bus-Nachricht konnte Borderust vom Tray und von den KDE-Abfragen trennen (RUSTSEC-2026-0724).

**Update:** direkt in den Einstellungen von Borderust, auf **beiden** Rechnern. 0.2.0 kann sich nicht mit 0.1.x verbinden. Version 0.1.0 kann sich nicht selbst aktualisieren, installiere bitte einmal von Hand.

## Installation (DE)

**Windows:** `Borderust_*_x64-setup.exe` herunterladen und starten (keine Admin-Rechte nötig). SmartScreen warnt, weil das Setup nicht signiert ist: „Weitere Informationen“ → „Trotzdem ausführen“.

**Linux:** `Borderust_*_linux-x86_64-setup.run` herunterladen und mit `sh Borderust_*_linux-x86_64-setup.run` starten (kein Root nötig). Nötig ist KDE Plasma ab 6.1 unter Wayland. Die Datei ohne `setup` ist das Programm allein.

Beide Rechner brauchen dieselbe Version. Eine Anleitung steht in der [README](https://github.com/Niklas970/Borderust/blob/main/README.de.md). Fehler bitte als [Issue](https://github.com/Niklas970/Borderust/issues) melden.

</details>
