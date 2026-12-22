# Borderust

Eine Maus für einen Windows- und einen Linux-Rechner im selben Netzwerk. Schieb sie über den Bildschirmrand, und sie steuert den anderen Rechner.

**Stand:** Die Maus wechselt hin und zurück. Die Tastatur wird noch nicht übertragen.

## Einrichten

1. Borderust auf beiden Rechnern starten. Unter Windows per Doppelklick auf `borderust.exe`, unter Linux im Terminal:

   ```bash
   chmod +x borderust && ./borderust
   ```

   Fragt Windows nach der Firewall, den Zugriff erlauben.
2. Beide Rechner zeigen einen sechsstelligen Code. Ist er gleich, auf beiden mit `j` bestätigen.
3. Ein Rechner fragt, auf welcher Seite der andere Bildschirm steht.
4. Unter Linux die Abfragen von KDE bestätigen.

Ab dann genügt der Start auf beiden Rechnern, ganz ohne Fragen. KDE fragt je nach Version erneut.

## Benutzen

- Maus über den Rand schieben. Mit gedrückter Maustaste wechselt sie nicht.
- **Notfall:** Win+Umschalt+Esc holt die Maus sofort zurück, unter KDE heißt die Taste Meta statt Win.
- Bricht die Verbindung ab, kommt die Maus nach höchstens drei Sekunden von selbst zurück.

## Wenn etwas nicht klappt

- **Der andere Rechner wird nicht gefunden:** `borderust pair --address 192.168.1.20` mit der Adresse des anderen Rechners. Auf mindestens einem Rechner muss der UDP-Port 24850 offen sein.
- **Neu koppeln oder Seite ändern:** auf beiden Rechnern `borderust pair` starten.

## Voraussetzungen und Grenzen

- Windows 10 oder 11 und Linux mit KDE Plasma ab 6.1 unter Wayland. Andere Desktops sind nicht getestet.
- Unter KDE bleibt die Tastatur stumm, solange die Maus auf dem anderen Rechner ist. Unter Windows tippt sie weiter auf dem eigenen Rechner.
- Unter Windows steht der eigene Mauszeiger währenddessen sichtbar in der Bildschirmmitte.
- Fenster mit Administratorrechten und der Anmeldebildschirm von Windows lassen sich nicht steuern.
- Ohne angeschlossene Maus kann der Zeiger unter Windows unsichtbar sein.

## Sicherheit

- Jeder Rechner erzeugt beim ersten Start ein eigenes Schlüsselpaar. Der private Schlüssel verlässt den Rechner nie.
- Der Code ist nur gleich, wenn niemand dazwischensitzt. Danach wird nur noch der gekoppelte Rechner angenommen.
- Alles läuft verschlüsselt über QUIC mit TLS 1.3.
- Tastatureingaben erscheinen nie in Protokollausgaben.
- Im lokalen Netzwerk sichtbar sind der Rechnername und der Fingerabdruck des öffentlichen Schlüssels.

## Entwicklung

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

| Datei | Aufgabe |
| --- | --- |
| `src/main.rs` | Kommandozeile und Fragen |
| `src/config.rs` | Gekoppelter Rechner |
| `src/discovery.rs` | Suche im Netzwerk |
| `src/pairing.rs` | Kopplung per Code |
| `src/meeting.rs` | Verbindungsaufbau in beide Richtungen |
| `src/protocol.rs` | Nachrichten zwischen den Rechnern |
| `src/identity.rs` | Schlüsselpaar und Fingerabdruck |
| `src/tls.rs` | Prüfung der Gegenstelle |
| `src/link.rs` | Verschlüsselte Verbindung |
| `src/screen.rs` | Lage der Bildschirme und Ränder |
| `src/engine.rs` | Entscheidet, welchen Rechner die Maus steuert |
| `src/share.rs` | Verbindet Maus, Entscheidung und Netzwerk |
| `src/device/` | Zugriff auf die Maus unter Linux und Windows |

Das Projekt ist eigenständig geschrieben. Bitte keinen Code aus GPL-Projekten wie Lan Mouse oder Deskflow übernehmen, weil Borderust unter der MIT-Lizenz steht.

## Lizenz

[MIT](LICENSE)
