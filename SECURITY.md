# Sicherheit

## Schwachstelle melden

Bitte **nicht** als öffentliches Issue. Nutze stattdessen auf GitHub unter
[Security → Report a vulnerability](https://github.com/Niklas970/Borderust/security/advisories/new)
die private Meldung.

*Please report vulnerabilities privately through GitHub's "Report a vulnerability" form, not as a public issue.*

## Unterstützte Versionen

Nur die neueste Version aus den [Releases](https://github.com/Niklas970/Borderust/releases/latest) bekommt Korrekturen.

## Gut zu wissen

- Jeder Rechner erzeugt beim ersten Start ein eigenes Schlüsselpaar. Der private Schlüssel verlässt den Rechner nie.
- Der sechsstellige Code ist nur gleich, wenn niemand zwischen den Rechnern sitzt. Ein Angreifer hat pro Kopplung eine Chance von eins zu einer Million. Danach nimmt Borderust nur noch den gekoppelten Rechner an.
- Alles läuft verschlüsselt über QUIC mit TLS 1.3.
- Im lokalen Netzwerk sichtbar sind der Rechnername und der Fingerabdruck des öffentlichen Schlüssels.
- Das Setup ist nicht mit einem Windows-Zertifikat signiert, deshalb warnt SmartScreen.
