# Graphit

*English · [Deutsch](README.de.md)*

A modern SSH client with tabs, saved sessions, jump hosts and an SFTP file
browser – written entirely in Rust, for Linux and macOS (Windows works too).

[![Support Graphit on Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/xnicoo48)

![Graphit with two tabs, the session list and the file browser](docs/screenshot.png)

Graphit speaks English and German: it follows your system language, and you
can switch at any time with the `EN`/`DE` button in the status bar or in the
command palette (type “language”). More languages only need a translation file
in [`locales/`](locales/) – contributions welcome.

## Download

Get the latest version from the
[Releases page](https://github.com/xNicoo48/graphit/releases/latest):

| System | File | How to install |
| --- | --- | --- |
| macOS (Apple Silicon and Intel) | `Graphit-…-macos.dmg` | Open it and drag Graphit into Applications. |
| Windows 10/11 | `Graphit-…-windows-x64.zip` | Unzip and start `graphit.exe`. |
| Debian, Ubuntu and derivatives | `graphit_…_amd64.deb` | `sudo apt install ./graphit_…_amd64.deb` |
| Other Linux distributions | `graphit-…-linux-x86_64.tar.gz` | Unpack and run `./install.sh` (installs for your user, no root needed). |

**The downloads are not signed yet**, so your system will warn you the first
time:

- **macOS:** right-click Graphit in Applications → *Open* → *Open*. On newer
  macOS versions: try to open it once, then go to *System Settings → Privacy &
  Security* and click *Open Anyway*.
- **Windows:** in the SmartScreen window click *More info* → *Run anyway*.

## Features

- **Terminal tabs** – xterm-256color, true colour, Unicode including wide
  characters, mouse support (e.g. in vim or htop), scrollback, copy and paste.
  Drag tabs to reorder them.
- **Saved sessions** – grouped, searchable, with a colour and initials per
  server. Create, edit, duplicate, delete.
- **Jump hosts (ProxyJump)** – any number of hops, as saved sessions or as
  `user@host:port`.
- **`~/.ssh/config`** – hosts from your SSH config show up automatically in the
  “SSH-Config” group (including `ProxyJump`, `IdentityFile`, `Port`, `User`).
- **SFTP file browser** – next to the terminal, for the active tab's
  connection: browse, upload by drag & drop, download, rename, delete, create
  folders, show or hide hidden files. Transfers run in the background and can be
  cancelled.
- **Quick connect** – ⌘K (macOS) or Ctrl+Shift+K (Linux/Windows): search a
  session or just type `user@host:port`.
- **Authentication** – SSH agent, key files (with passphrase), password and
  keyboard-interactive (e.g. for 2FA).
- **Status bar** – connection state, key type, number of hops, latency and
  terminal size.
- **Reconnect** – press `R` after a connection drops.
- **Update check** – once a day Graphit asks GitHub whether a newer release
  exists and, if so, shows a link in the status bar. Nothing is downloaded or
  installed automatically. The only data sent is this one request to
  `api.github.com`; switch it off in the command palette (“Turn off automatic
  update check”) or with `check_updates = false` in `settings.toml`.

| Shortcut | macOS | Linux / Windows |
| --- | --- | --- |
| Quick connect | ⌘K | Ctrl+Shift+K |
| Close tab | ⌘W | Ctrl+Shift+W |
| Go to tab 1–9 | ⌘1 … ⌘9 | Ctrl+1 … Ctrl+9 |
| Copy | ⌘C | Ctrl+Shift+C |
| Paste | ⌘V | Ctrl+Shift+V or right-click |

On Linux and Windows, Ctrl+C, Ctrl+K and Ctrl+W stay with the shell (interrupt,
kill line, delete word), which is why Graphit uses Ctrl+Shift there.

## Building from source

You need a recent Rust toolchain (edition 2024), from <https://rustup.rs>.

```sh
git clone https://github.com/xNicoo48/graphit.git
cd graphit
cargo run --release
```

- **Linux:** also install the windowing development packages, e.g. on
  Debian/Ubuntu: `sudo apt-get install libxkbcommon-dev libgtk-3-dev`.
- **macOS:** the Xcode command line tools (`xcode-select --install`).
  `scripts/bundle-macos.sh` builds `target/Graphit.app`.
- **Windows:** the Visual Studio Build Tools, which rustup offers to install.

Tests: `cargo test`. The integration tests start their own `sshd` on a free
port and are skipped when OpenSSH is not installed.

Graphit uses no C libraries for SSH (no OpenSSL, no libssh): the protocol comes
from [russh](https://github.com/Eugeny/russh).

## Security

- **Host keys** – Graphit checks every server (every jump host too) against
  `~/.ssh/known_hosts`. For an unknown host it shows the SHA256 fingerprint and
  asks; the key is only added after you click *Trust*. Enter alone never
  confirms.
- **Changed host key** – the connection is blocked. There is no “connect
  anyway” button. Graphit shows the affected line in `known_hosts` and the
  command to remove it (`ssh-keygen -R …`) once you have checked the new key.
- **Passwords and passphrases** – never stored in plain text. Only when you
  tick *Remember* do they go into the system keychain (macOS Keychain, Secret
  Service on Linux, Windows Credential Manager).
- **`known_hosts`** – read and only appended to, never rewritten. A newly
  created file gets mode `0600`, its folder `0700`.
- **`~/.ssh/config`** – read only. Sessions from the SSH config cannot be edited
  or deleted in Graphit.
- **Graphit's own files** – sessions and settings are TOML files in the config
  folder (e.g. `~/.config/graphit/` on Linux). A damaged `sessions.toml` is set
  aside (`sessions.toml.broken-<time>`), never overwritten.

## Not included

Version 1 deliberately has no X11 forwarding or X server, no RDP, no VNC, no
port tunnels, no multi-exec (same input to several tabs), no serial
connections, no local shell tabs, no split panes, no light theme, no plugins
and no sync between devices. These are candidates for later versions.

## License

Graphit is licensed under `MIT OR Apache-2.0` (see `LICENSE-MIT`,
`LICENSE-APACHE`). The embedded fonts Inter and JetBrains Mono are under the
SIL Open Font License (see `assets/fonts/`).
