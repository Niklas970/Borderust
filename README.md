# grenzmaus

Eine Maus und Tastatur für einen Windows- und einen Linux-Rechner im selben Netzwerk.

**Stand:** Grundgerüst. Die verschlüsselte Verbindung steht, Maus und Tastatur werden noch nicht übertragen.

## Verbindung testen

1. Auf beiden Rechnern den Fingerabdruck anzeigen:

   ```bash
   grenzmaus id
   ```

2. Auf dem ersten Rechner warten. Dafür muss der UDP-Port 24850 in der Firewall offen sein:

   ```bash
   grenzmaus listen --trust FINGERABDRUCK_DES_ZWEITEN
   ```

3. Auf dem zweiten Rechner die Verbindung prüfen:

   ```bash
   grenzmaus check 192.168.1.20:24850 --trust FINGERABDRUCK_DES_ERSTEN
   ```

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
| `src/main.rs` | Kommandozeile |

Das Projekt ist eigenständig geschrieben. Bitte keinen Code aus GPL-Projekten wie Lan Mouse oder Deskflow übernehmen, weil grenzmaus unter der MIT-Lizenz steht.

## Lizenz

[MIT](LICENSE)
