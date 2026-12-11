# Graphit

Ein moderner SSH-Client mit Tabs, gespeicherten Sessions, Sprung-Hosts und
SFTP-Dateibrowser – komplett in Rust, für Linux und macOS (Windows läuft mit).

*A modern SSH client with tabs, saved sessions, jump hosts and an SFTP file
browser, written in Rust.*

## Screenshot

*(folgt)*

## Bauen

```sh
cargo run --release
```

Unter Linux werden zusätzlich die Entwicklerpakete für das Fenstersystem
benötigt, z. B. unter Debian/Ubuntu:

```sh
sudo apt-get install libxkbcommon-dev libgtk-3-dev
```

## Lizenz

Graphit steht unter `MIT OR Apache-2.0` (siehe `LICENSE-MIT`,
`LICENSE-APACHE`). Die eingebetteten Schriften Inter und JetBrains Mono stehen
unter der SIL Open Font License (siehe `assets/fonts/`).
