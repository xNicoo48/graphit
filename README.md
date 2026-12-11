# Graphit

Ein moderner SSH-Client mit Tabs, gespeicherten Sessions, Sprung-Hosts und
SFTP-Dateibrowser – komplett in Rust, für Linux und macOS (Windows läuft mit).

*A modern SSH client with tabs, saved sessions, jump hosts and an SFTP file
browser, written in Rust.*

![Graphit mit zwei Tabs, Session-Liste und Dateibrowser](docs/screenshot.png)

## Funktionen

- **Terminal in Tabs** – xterm-256color, Truecolor, Unicode inklusive breiter
  Zeichen, Mausunterstützung (z. B. in vim, htop), Scrollback, Kopieren und
  Einfügen. Tabs lassen sich per Drag & Drop umsortieren.
- **Gespeicherte Sessions** – gruppiert, durchsuchbar, mit Farbe und Kürzel pro
  Server. Anlegen, bearbeiten, duplizieren, löschen.
- **Sprung-Hosts (ProxyJump)** – beliebig viele Zwischenstationen, als
  gespeicherte Session oder als `user@host:port`.
- **`~/.ssh/config`** – Hosts aus der eigenen SSH-Konfiguration erscheinen
  automatisch in der Gruppe „SSH-Config“ (inklusive `ProxyJump`,
  `IdentityFile`, `Port`, `User`).
- **SFTP-Dateibrowser** – neben dem Terminal, für die Verbindung des aktiven
  Tabs: Ordner durchsuchen, hochladen per Drag & Drop, herunterladen,
  umbenennen, löschen, neue Ordner, versteckte Dateien ein-/ausblenden.
  Übertragungen laufen im Hintergrund und lassen sich abbrechen.
- **Schnellverbindung** – ⌘K (macOS) bzw. Strg+Shift+K (Linux/Windows): Session
  suchen oder einfach `user@host:port` tippen.
- **Anmeldung** – SSH-Agent, Schlüsseldateien (auch mit Passphrase), Passwort
  und Keyboard-Interactive (z. B. für 2FA).
- **Statuszeile** – Verbindungsstatus, Schlüsseltyp, Anzahl der Sprünge,
  Latenz und Terminalgröße.
- **Neu verbinden** – nach einem Verbindungsabbruch mit `R`.

| Tastenkürzel | macOS | Linux / Windows |
| --- | --- | --- |
| Schnellverbindung | ⌘K | Strg+Shift+K |
| Tab schließen | ⌘W | Strg+Shift+W |
| Zu Tab 1–9 | ⌘1 … ⌘9 | Strg+1 … Strg+9 |
| Kopieren | ⌘C | Strg+Shift+C |
| Einfügen | ⌘V | Strg+Shift+V oder Rechtsklick |

Unter Linux bleiben Strg+K und Strg+W bei der Shell (Zeile löschen, Wort
löschen); deshalb nutzt Graphit dort Strg+Shift.

## Bauen

Voraussetzung ist eine aktuelle Rust-Toolchain (Edition 2024).

```sh
cargo run --release
```

Unter Linux werden zusätzlich die Entwicklerpakete für das Fenstersystem
benötigt, z. B. unter Debian/Ubuntu:

```sh
sudo apt-get install libxkbcommon-dev libgtk-3-dev
```

Tests: `cargo test`. Die Integrationstests starten einen eigenen `sshd` auf
einem freien Port und werden übersprungen, wenn OpenSSH nicht installiert ist.

Graphit verwendet keine C-Bibliotheken für SSH (kein OpenSSL, kein libssh):
das Protokoll kommt von [russh](https://github.com/Eugeny/russh).

## Sicherheit

- **Host-Keys** – Graphit prüft jeden Server (auch jeden Sprung-Host) gegen
  `~/.ssh/known_hosts`. Bei einem unbekannten Host zeigt es den
  SHA256-Fingerabdruck und fragt nach; erst nach „Vertrauen“ wird der Schlüssel
  angehängt. Enter allein bestätigt nie.
- **Geänderter Host-Key** – die Verbindung wird blockiert. Es gibt keinen
  Knopf „trotzdem verbinden“. Graphit zeigt die betroffene Zeile in
  `known_hosts` und den Befehl zum Entfernen (`ssh-keygen -R …`), nachdem der
  neue Schlüssel geprüft wurde.
- **Passwörter und Passphrasen** – werden nie im Klartext gespeichert. Nur
  wenn „Merken“ angehakt ist, landen sie im Schlüsselbund des Systems (macOS
  Keychain, Secret Service unter Linux, Windows Credential Manager).
- **`known_hosts`** – wird gelesen und nur ergänzt, nie umgeschrieben. Eine
  neu angelegte Datei bekommt die Rechte `0600`, der Ordner `0700`.
- **`~/.ssh/config`** – wird nur gelesen. Sessions aus der SSH-Config lassen
  sich in Graphit nicht bearbeiten oder löschen.
- **Eigene Dateien** – Sessions und Einstellungen liegen als TOML im
  Konfigurationsordner (z. B. `~/.config/graphit/` unter Linux). Eine
  beschädigte `sessions.toml` wird beiseitegelegt
  (`sessions.toml.broken-<Zeit>`), nicht überschrieben.

## Nicht enthalten

Version 1 bietet bewusst kein X11-Forwarding beziehungsweise keinen X-Server,
kein RDP, kein VNC, keine Port-Tunnel, kein Multi-Exec (gleiche Eingabe an
mehrere Tabs), keine seriellen Verbindungen, keine lokalen Shell-Tabs, keine
geteilten Ansichten (Split Panes), kein helles Theme, keine Plugins und keinen
Sync zwischen Geräten. Das sind Kandidaten für spätere Versionen.

## Lizenz

Graphit steht unter `MIT OR Apache-2.0` (siehe `LICENSE-MIT`,
`LICENSE-APACHE`). Die eingebetteten Schriften Inter und JetBrains Mono stehen
unter der SIL Open Font License (siehe `assets/fonts/`).
