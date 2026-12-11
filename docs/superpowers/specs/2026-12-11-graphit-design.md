# Graphit – SSH-Client mit Tabs und SFTP in Rust

Stand: 2026-12-11 · Status: Entwurf zur Freigabe (Fragen der Builder-Prüfung eingearbeitet)

## Absicht und Warum

Ein moderner, aufgeräumter Ersatz für den Kern von MobaXterm: SSH-Terminal mit
Tabs, gespeicherte Sessions und ein SFTP-Dateibrowser neben dem Terminal. Der
Hauptgrund ist, dass es MobaXterm für Linux und macOS nicht gibt. Die App soll
dort nativ laufen, als eine einzige ausführbare Datei, komplett in Rust und
mit einem schlichten, modernen Design statt der überladenen
MobaXterm-Oberfläche.

## Ziele (Version 1)

1. **Session-Verwaltung** (linke Seitenleiste)
   - Sessions anlegen, bearbeiten, duplizieren und löschen. Felder: Name,
     Gruppe, Host, Port, Benutzer, Authentifizierung und Farbe.
   - Sessions sind in Gruppen eingeteilt, die sich auf- und zuklappen lassen.
   - Jede Session zeigt ein farbiges Kürzel (zwei Buchstaben auf
     Farbfläche).
   - Suchfeld oben in der Leiste. `Strg/⌘+K` öffnet eine Schnellsuche, mit
     der man sich auch direkt per `user@host[:port]` verbinden kann.
   - Doppelklick auf eine Session öffnet einen neuen Tab.
   - Hosts aus `~/.ssh/config` werden nur gelesen und als eigene Gruppe
     angezeigt („SSH-Config“). Unterstützt werden `Host`, `HostName`, `User`,
     `Port`, `IdentityFile` und `ProxyJump`.
2. **Authentifizierung**
   - Reihenfolge der Versuche: zuerst ssh-agent, dann die angegebene
     Schlüsseldatei, zuletzt ein Passwort.
   - Passphrasen für Schlüssel und Passwörter werden in einem Dialog
     abgefragt. Mit der Option „Merken“ landen sie im
     Betriebssystem-Schlüsselbund (Crate `keyring`), niemals im Klartext in
     der Konfiguration.
   - Keyboard-Interactive wird unterstützt, damit 2FA-Abfragen
     funktionieren.
   - **Sprung-Hosts (ProxyJump):** Eine Session kann über einen oder mehrere
     Sprung-Hosts laufen, entweder über das Feld „Über“ (Verweis auf andere
     Sessions oder `user@host:port`, auch als Kette) oder über `ProxyJump`
     aus `~/.ssh/config`. Technisch öffnet Graphit auf dem Sprung-Host einen
     `direct-tcpip`-Kanal und führt darüber die nächste SSH-Verbindung.
     Jeder Hop durchläuft dieselbe Host-Key-Prüfung und Authentifizierung.
     Die Verbindungsschicht wird von Anfang an als Kette von Hops gebaut;
     eine direkte Verbindung ist einfach eine Kette mit nur einem Hop.
     `ProxyCommand` wird nicht unterstützt.
3. **Host-Key-Prüfung**
   - Geprüft wird gegen `~/.ssh/known_hosts` (lesen und schreiben, im
     OpenSSH-Format).
   - Bei einem unbekannten Host erscheint ein Dialog mit dem
     SHA256-Fingerprint und den Optionen „Vertrauen“ und „Abbrechen“.
   - Hat sich der Schlüssel geändert, wird die Verbindung blockiert und eine
     deutliche Warnung angezeigt. Es gibt bewusst keinen Ein-Klick-Weg, die
     Prüfung zu übergehen.
4. **Terminal-Tabs**
   - Die Emulation übernimmt `alacritty_terminal`: xterm-256color,
     Truecolor, Alternate Screen (vim, htop), Maus-Reporting, Bracketed
     Paste und Unicode sowie Zeichen doppelter Breite.
   - Scrollback von standardmäßig 10.000 Zeilen.
   - Text markieren und kopieren: `Strg+Shift+C/V` unter Linux, `⌘C/V` unter
     macOS. Rechtsklick fügt ein.
   - Ändert sich die Fenstergröße, wird `window-change` an den Server
     gesendet.
   - Tabs lassen sich schließen, per Ziehen umsortieren und mit
     `Strg/⌘+1…9` ansteuern. Ein Punkt im Tab zeigt den Status: verbunden,
     verbindet oder getrennt.
   - Bricht eine Verbindung ab, bleibt der Tab offen und zeigt „Getrennt –
     Neu verbinden (R)“.
5. **SFTP-Dateibrowser** (rechte Spalte, ein- und ausblendbar)
   - Er folgt immer dem aktiven Tab und nutzt einen SFTP-Kanal über
     dieselbe SSH-Verbindung, sodass keine zweite Anmeldung nötig ist.
   - Er startet im Home-Verzeichnis. Eine Pfadzeile ist editierbar, dazu
     gibt es „Hoch“ und „Neu laden“.
   - Die Liste zeigt Name, Größe und Änderungsdatum. Ordner stehen zuerst,
     versteckte Dateien lassen sich ein- und ausblenden.
   - Aktionen: Upload per Drag & Drop aus dem Dateimanager des Systems,
     Download über einen Speichern-Dialog, Umbenennen, Löschen (mit
     Rückfrage), neuer Ordner.
   - Übertragungen laufen im Hintergrund. Fortschritt und Abbrechen sitzen
     unten in der Dateispalte.
6. **Statuszeile**
   - Verbindungsstatus, SSH-Version und Host-Key-Typ, gemessene Latenz,
     Terminalgröße.
7. **Design „Graphit“** (gewählt am 2026-12-11, Referenz:
   https://claude.ai/artifact/5DzWXCvGkmn32QBAhFFj7p)
   - Fast schwarzer Hintergrund mit einem einzigen Akzent in Türkis.
     Abgerundete Ecken, kaum Linien.
   - Schriften: Inter für die Oberfläche, JetBrains Mono fürs Terminal.
     Beide werden eingebettet, die Lizenz ist OFL.
   - Farbwerte (Design-Tokens):

     | Rolle | Farbe |
     |---|---|
     | Hintergrund | `#14161b` |
     | Fenster-Chrome | `#111317` |
     | Seitenleiste | `#16181e` |
     | Terminal | `#0e1014` |
     | Text | `#e6e8ec` |
     | gedämpfter Text | `#8b919c` |
     | Kanten | `#24272e` |
     | Eingabefelder | `#1c1f26` |
     | Akzent / Auswahl | `#22c3a6` (Prompt-Akzent `#2ee6c4`) |
     | ok | `#3ddc84` |
     | Warnung | `#f5c26b` |
     | Info/Blau | `#6cb6ff` |

   - Die ANSI-Palette des Terminals wird passend zu diesen Tokens
     abgestimmt.
8. **Persistenz**
   - Sessions und Einstellungen liegen in `sessions.toml` und
     `settings.toml` im Konfigurationsverzeichnis des Systems (Crate
     `directories`).
   - Fenstergröße, Breite der Seitenleiste und Breite der Dateispalte
     werden gespeichert.

## Nicht-Ziele (Version 1)

X11-Forwarding beziehungsweise X-Server, RDP, VNC, Port-Tunnel, Multi-Exec
(gleiche Eingabe an mehrere Tabs), serielle Verbindungen, lokale Shell-Tabs,
geteilte Ansichten (Split Panes), ein helles Theme, Plugins und
Sync zwischen Geräten. Das sind Kandidaten für spätere Versionen.

## Anti-Ziele

Diese Punkte würden das Projekt scheitern lassen, auch wenn die Funktionen
technisch laufen:

- **Überladene Oberfläche:** Toolbar-Wüste, Icon-Leisten, Menüs im Stil von
  MobaXterm.
- **Passwörter im Klartext** auf der Festplatte.
- **Laxe Host-Key-Prüfung**, also Verbindungen trotz geänderten Schlüssels.
- **Träger Start** (mehr als etwa 1 Sekunde) oder spürbare Eingabelatenz im
  Terminal.
- **Abhängigkeit von C-Bibliotheken** wie OpenSSL oder libssh, die den
  Build auf macOS oder Linux erschweren.

## Rahmenbedingungen

- Sprache: Rust (stable). Eine Binärdatei.
- Plattformen: Linux (X11 und Wayland) und macOS haben Vorrang. Windows
  soll kompilieren und laufen, aber ohne eigenen Testaufwand.
- Wer die App entwickelt und baut: zuerst der Nutzer selbst, lokal mit
  `cargo`.
- **Soll später veröffentlicht werden.** Daraus folgt schon für Version 1:
  - Open-Source-Lizenz: MIT oder Apache-2.0 (Rust-üblich), meine Wahl.
    Alle Abhängigkeiten und die eingebetteten Schriften (OFL) müssen dazu
    passen.
  - Git-Repository von Anfang an, README mit Screenshot und Bauanleitung.
  - CI (GitHub Actions) baut und testet auf Linux, macOS und Windows. Das
    Ausliefern als `.app` oder Paket kommt erst mit der Veröffentlichung.
  - Keine Annahmen über die Umgebung des Nutzers, also keine fest
    eingebauten Pfade oder Hosts. Funktionen wie Sprung-Hosts, die andere
    Nutzer erwarten, werden mitgedacht.

## Ansätze

| Ansatz | Kurz | Abwägung |
|---|---|---|
| **A: egui/eframe + alacritty_terminal + russh** ✅ gewählt | Reines Rust, Immediate-Mode-UI | Am schnellsten nutzbar. Seitenleiste, Tabs und Listen sind einfach. Für den modernen Look muss man egui stark stylen. |
| B: iced + iced_term + russh | Reines Rust, Elm-Architektur | Etwas polierter, aber Layouts sind aufwendiger und die API ändert sich häufig. |
| C: Tauri + xterm.js | Rust-Backend, Web-Oberfläche | Bestes Terminal mit wenig Aufwand, aber die Oberfläche ist nicht in Rust. Widerspricht damit dem Wunsch. |

Der Nutzer hat A gewählt, mit der Vorgabe „schön cleanes, modernes Design“.
Von den Designrichtungen hat er A „Graphit“ gewählt.

## Festgelegtes zum Wie

- UI: `eframe`/`egui` (aktuelle stabile Version). Die Optik wird über einen
  eigenen `egui::Style` mit den Graphit-Tokens erreicht, nicht über das
  Standard-Theme.
- Terminal: `alacritty_terminal` für den Zustand des Terminals und das
  Parsen der Escape-Sequenzen. Gezeichnet wird in egui.
- SSH und SFTP: `russh`, `russh-keys` (bzw. was russh dafür aktuell nutzt)
  und `russh-sftp`, alles auf `tokio`.
- Geheimnisse: `keyring`. Konfiguration: `serde` und `toml`. Pfade:
  `directories`.

### Grobe Architektur

Die egui-Oberfläche läuft im Haupt-Thread, eine tokio-Laufzeit in eigenen
Threads.

Jeder Tab besitzt einen Verbindungs-Task. Dieser hält die `russh`-Sitzung,
einen Shell-Kanal (PTY) und bei Bedarf einen SFTP-Kanal.

Kommunikation zwischen Oberfläche und Tasks:
- von der Oberfläche zum Task: Tastatureingaben, Größenänderungen und
  SFTP-Befehle über Kanäle;
- vom Task zur Oberfläche: Terminal-Bytes, die direkt in das gemeinsame
  `Term`-Objekt geschrieben werden (`Arc<Mutex<…>>`), sowie Statusereignisse.
  Danach ruft der Task `ctx.request_repaint()` auf.

Rückfragen wie Host-Key, Passwort oder Passphrase schickt der Task als
Anfrage an die Oberfläche und wartet per oneshot-Kanal auf die Antwort.

## Dem Builder überlassen

- Genaue Crate-Versionen und Modulaufteilung.
- Ob `egui_term` übernommen, geforkt oder ein eigenes Terminal-Widget
  geschrieben wird. Ausschlaggebend sind Qualität und Wartungsstand.
- Die genaue ANSI-Palette, Abstände und Animationen. Sie müssen nur zum
  Entwurf passen.
- Teststrategie. Vorschlag: Unit-Tests für Konfiguration, das Parsen der
  ssh-config und known_hosts. Integrationstest gegen einen lokalen
  OpenSSH-Server in einem Container.
- Arbeitsname „Graphit“. Das ist meine Wahl, der Name ist jederzeit
  änderbar.

## Annahmen, die ich getroffen habe (bitte prüfen)

- **Name und Ort:** Arbeitsname „Graphit“, Projekt unter `/home/user/graphit`.
- **Integration der ssh-config:** `~/.ssh/config` wird nur gelesen und als
  eigene Gruppe angezeigt. Es gibt keinen Import, die Datei wird nie
  beschrieben.
- **known_hosts:** Graphit schreibt in die echte `~/.ssh/known_hosts`
  statt in eine eigene Datei, damit Graphit und OpenSSH sich gegenseitig
  vertrauen.
- **Passwörter:** werden nur gespeichert, wenn „Merken“ angehakt ist.
- **Lizenz:** MIT oder Apache-2.0.
- **Dateibrowser:** ist pro Tab an dieselbe Verbindung gebunden. Es gibt
  keinen separaten SFTP-Tab.
