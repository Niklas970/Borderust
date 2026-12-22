# grenzmaus

Eine Maus und Tastatur für einen Windows- und einen Linux-Rechner im selben Netzwerk.

**Stand:** Die Maus wechselt am Bildschirmrand auf den anderen Rechner und zurück. Die Tastatur wird noch nicht übertragen.

## Voraussetzungen

- Linux mit KDE Plasma ab 6.1 unter Wayland. Andere Desktops sind nicht getestet.
- Windows 10 oder 11
- Beide Rechner im selben Netzwerk. Beim wartenden Rechner muss der UDP-Port 24850 offen sein.

## Maus teilen

1. Auf beiden Rechnern den Fingerabdruck anzeigen:

   ```bash
   grenzmaus id
   ```

2. Auf dem Windows-Rechner starten. `--edge` ist die Seite, auf der der andere Bildschirm steht:

   ```powershell
   .\grenzmaus.exe share --edge rechts --trust FINGERABDRUCK_VON_LINUX
   ```

3. Auf dem Linux-Rechner starten und die Abfragen von KDE bestätigen:

   ```bash
   grenzmaus share --edge links --connect 192.168.1.20:24850 --trust FINGERABDRUCK_VON_WINDOWS
   ```

Jetzt die Maus über den Rand schieben. Mit gedrückter Maustaste wechselt sie nicht.

**Notfall:** Win+Umschalt+Esc holt die Maus sofort zurück, unter KDE heißt die Taste Meta statt Win. Bricht die Verbindung ab, kommt die Maus nach höchstens drei Sekunden von selbst zurück.

## Bekannte Grenzen

- Unter KDE bleibt die Tastatur stumm, solange die Maus auf dem anderen Rechner ist. Unter Windows tippt sie weiter auf dem eigenen Rechner.
- Unter Windows steht der eigene Mauszeiger währenddessen sichtbar in der Bildschirmmitte.
- Fenster mit Administratorrechten und der Anmeldebildschirm von Windows lassen sich nicht steuern.
- Ohne angeschlossene Maus kann der Zeiger unter Windows unsichtbar sein.

## Nur die Verbindung prüfen

`grenzmaus listen --trust …` wartet auf dem einen Rechner, `grenzmaus check ADRESSE:24850 --trust …` misst auf dem anderen die Antwortzeit.

## Sicherheit

- Jeder Rechner erzeugt beim ersten Start ein eigenes Schlüsselpaar. Der private Schlüssel verlässt den Rechner nie.
- Verbunden wird nur, wenn beide Seiten den Fingerabdruck der anderen kennen.
- Alles läuft verschlüsselt über QUIC mit TLS 1.3.
- Tastatureingaben erscheinen nie in Protokollausgaben.

## Entwicklung

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

| Datei | Aufgabe |
| --- | --- |
| `src/protocol.rs` | Nachrichten zwischen den Rechnern |
| `src/identity.rs` | Schlüsselpaar und Fingerabdruck |
| `src/tls.rs` | Prüfung der Gegenstelle |
| `src/link.rs` | Verschlüsselte Verbindung |
| `src/screen.rs` | Lage der Bildschirme und Ränder |
| `src/engine.rs` | Entscheidet, welchen Rechner die Maus steuert |
| `src/share.rs` | Verbindet Maus, Entscheidung und Netzwerk |
| `src/device/` | Zugriff auf die Maus unter Linux und Windows |
| `src/main.rs` | Kommandozeile |

Das Projekt ist eigenständig geschrieben. Bitte keinen Code aus GPL-Projekten wie Lan Mouse oder Deskflow übernehmen, weil grenzmaus unter der MIT-Lizenz steht.

## Lizenz

[MIT](LICENSE)
