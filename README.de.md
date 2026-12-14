# Graphit

*[English](README.md) · Deutsch*

Ein moderner SSH-Client mit Tabs, gespeicherten Sessions, Sprung-Hosts und
SFTP-Dateibrowser – komplett in Rust, für Linux und macOS (Windows läuft mit).

[![Unterstütze Graphit auf Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/xnicoo48)

![Graphit mit zwei Tabs, Session-Liste und Dateibrowser](docs/screenshot.png)

Graphit spricht Englisch und Deutsch: Es richtet sich nach der Systemsprache,
umschalten lässt sich jederzeit über den Knopf `EN`/`DE` in der Statuszeile
oder in der Befehlspalette („Sprache“ tippen). Weitere Sprachen brauchen nur
eine Übersetzungsdatei in [`locales/`](locales/) – Beiträge willkommen.

## Download

Die aktuelle Version gibt es auf der
[Releases-Seite](https://github.com/xNicoo48/graphit/releases/latest):

| System | Datei | Installation |
| --- | --- | --- |
| macOS (Apple Silicon und Intel) | `Graphit-…-macos.dmg` | Öffnen und Graphit in „Programme“ ziehen. |
| Windows 10/11 | `Graphit-…-windows-x64.zip` | Entpacken und `graphit.exe` starten. |
| Debian, Ubuntu und Ableger | `graphit_…_amd64.deb` | `sudo apt install ./graphit_…_amd64.deb` |
| Andere Linux-Distributionen | `graphit-…-linux-x86_64.tar.gz` | Entpacken und `./install.sh` ausführen (installiert für deinen Benutzer, ohne root). |

**Die Downloads sind noch nicht signiert**, daher warnt das System beim ersten
Start:

- **macOS:** In „Programme“ Rechtsklick auf Graphit → *Öffnen* → *Öffnen*. Bei
  neueren macOS-Versionen: einmal öffnen versuchen, dann unter
  *Systemeinstellungen → Datenschutz & Sicherheit* auf *Dennoch öffnen* klicken.
- **Windows:** Im SmartScreen-Fenster auf *Weitere Informationen* →
  *Trotzdem ausführen* klicken.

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
- **Update-Prüfung** – einmal am Tag fragt Graphit bei GitHub nach, ob es eine
  neuere Version gibt, und zeigt dann einen Link in der Statuszeile. Es wird
  nichts automatisch heruntergeladen oder installiert. Gesendet wird nur diese
  eine Anfrage an `api.github.com`; abschalten lässt sie sich in der
  Befehlspalette („Automatische Update-Prüfung“) oder mit
  `check_updates = false` in der `settings.toml`.

| Tastenkürzel | macOS | Linux / Windows |
| --- | --- | --- |
| Schnellverbindung | ⌘K | Strg+Shift+K |
| Tab schließen | ⌘W | Strg+Shift+W |
| Zu Tab 1–9 | ⌘1 … ⌘9 | Strg+1 … Strg+9 |
| Kopieren | ⌘C | Strg+Shift+C |
| Einfügen | ⌘V | Strg+Shift+V oder Rechtsklick |

Unter Linux und Windows bleiben Strg+C, Strg+K und Strg+W bei der Shell
(Abbrechen, Zeile löschen, Wort löschen); deshalb nutzt Graphit dort Strg+Shift.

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
