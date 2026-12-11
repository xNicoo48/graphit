//! Saved sessions (`sessions.toml`).
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Default session colours (badge backgrounds).
pub const SESSION_COLORS: [&str; 8] = [
    "#e5484d", "#f76b15", "#ffc53d", "#30a46c", "#12a594", "#3e63dd", "#8e4ec6", "#d6409f",
];

fn default_port() -> u16 {
    22
}

/// A saved SSH session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub group: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub user: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_file: Option<PathBuf>,
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub via: Vec<JumpRef>,
}

fn default_color() -> String {
    SESSION_COLORS[5].to_owned()
}

/// One element of a jump chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum JumpRef {
    Session(Uuid),
    Address(String),
}

#[derive(Serialize, Deserialize)]
struct FileFormat {
    #[serde(default = "one")]
    version: u32,
    #[serde(default, rename = "session")]
    sessions: Vec<Session>,
}

fn one() -> u32 {
    1
}

/// All saved sessions plus the file they live in.
#[derive(Clone, Debug)]
pub struct SessionStore {
    pub sessions: Vec<Session>,
    path: PathBuf,
}

/// Result of loading: the store and an optional message for the user.
#[derive(Debug)]
pub struct LoadOutcome {
    pub store: SessionStore,
    pub notice: Option<String>,
}

impl SessionStore {
    /// Load from `path`. Never panics: a missing file gives an empty store, a
    /// broken one is moved aside to `sessions.toml.broken-<unix-ts>`.
    pub fn load(path: &Path) -> LoadOutcome {
        let empty = |notice| LoadOutcome {
            store: SessionStore {
                sessions: Vec::new(),
                path: path.to_path_buf(),
            },
            notice,
        };
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return empty(None),
            Err(e) => {
                return empty(Some(format!(
                    "sessions.toml konnte nicht gelesen werden: {e}"
                )));
            }
        };
        match toml::from_str::<FileFormat>(&text) {
            Ok(f) => LoadOutcome {
                store: SessionStore {
                    sessions: f.sessions,
                    path: path.to_path_buf(),
                },
                notice: None,
            },
            Err(e) => {
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let mut backup = path.as_os_str().to_owned();
                backup.push(format!(".broken-{ts}"));
                let backup = PathBuf::from(backup);
                let moved = std::fs::rename(path, &backup).is_ok();
                let msg = if moved {
                    format!(
                        "sessions.toml war fehlerhaft und wurde nach {} verschoben (broken): {e}",
                        backup.display()
                    )
                } else {
                    format!(
                        "sessions.toml ist fehlerhaft (broken) und konnte nicht gesichert werden: {e}"
                    )
                };
                empty(Some(msg))
            }
        }
    }

    /// Write atomically (temp file + rename).
    pub fn save(&self) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(&FileFormat {
            version: 1,
            sessions: self.sessions.clone(),
        })
        .map_err(io::Error::other)?;
        let mut tmp = self.path.as_os_str().to_owned();
        tmp.push(".tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.path)
    }

    pub fn upsert(&mut self, s: Session) {
        match self.sessions.iter_mut().find(|x| x.id == s.id) {
            Some(x) => *x = s,
            None => self.sessions.push(s),
        }
    }

    pub fn remove(&mut self, id: Uuid) {
        self.sessions.retain(|s| s.id != id);
    }

    pub fn duplicate(&mut self, id: Uuid) -> Option<Uuid> {
        let mut copy = self.get(id)?.clone();
        copy.id = Uuid::new_v4();
        copy.name.push_str(" (Kopie)");
        let new_id = copy.id;
        self.sessions.push(copy);
        Some(new_id)
    }

    pub fn get(&self, id: Uuid) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }

    /// Sorted unique group names; the empty group is called "Allgemein".
    pub fn groups(&self) -> Vec<String> {
        let mut g: Vec<String> = self
            .sessions
            .iter()
            .map(|s| display_group(&s.group).to_owned())
            .collect();
        g.sort();
        g.dedup();
        g
    }
}

/// Name under which a group is shown.
pub fn display_group(group: &str) -> &str {
    if group.trim().is_empty() {
        "Allgemein"
    } else {
        group
    }
}

/// Two-letter badge text for a session name.
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | '.'))
        .filter(|w| w.chars().next().is_some_and(char::is_alphabetic))
        .collect();
    let chars: Vec<char> = if words.len() >= 2 {
        words
            .iter()
            .take(2)
            .filter_map(|w| w.chars().next())
            .collect()
    } else {
        name.chars()
            .filter(|c| c.is_alphanumeric())
            .take(2)
            .collect()
    };
    if chars.is_empty() {
        return "?".into();
    }
    chars.iter().flat_map(|c| c.to_uppercase()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn sample(name: &str) -> Session {
        Session {
            id: Uuid::new_v4(),
            name: name.into(),
            group: "Produktion".into(),
            host: "10.0.4.21".into(),
            port: 22,
            user: "deploy".into(),
            identity_file: Some("/home/me/.ssh/id_ed25519".into()),
            color: "#e5484d".into(),
            via: vec![],
        }
    }

    #[test]
    fn roundtrip_preserves_everything() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.toml");
        let mut store = SessionStore::load(&path).store;
        let a = sample("bastion");
        let mut b = sample("web-01");
        b.via = vec![
            JumpRef::Session(a.id),
            JumpRef::Address("bastion@1.2.3.4:2222".into()),
        ];
        b.port = 2200;
        store.upsert(a.clone());
        store.upsert(b.clone());
        store.save().unwrap();
        let out = SessionStore::load(&path);
        assert_eq!(out.notice, None);
        assert_eq!(out.store.sessions, vec![a, b]);
    }

    #[test]
    fn missing_file_gives_empty_store() {
        let dir = tempfile::tempdir().unwrap();
        let out = SessionStore::load(&dir.path().join("nope.toml"));
        assert!(out.store.sessions.is_empty());
        assert_eq!(out.notice, None);
    }

    #[test]
    fn corrupt_file_is_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.toml");
        let bad = "[[session]\nname=";
        std::fs::write(&path, bad).unwrap();
        let out = SessionStore::load(&path);
        assert!(out.store.sessions.is_empty());
        assert!(out.notice.as_deref().unwrap().contains("broken"));
        assert!(!path.exists());
        let backup = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("sessions.toml.broken-")
            })
            .expect("backup file");
        assert_eq!(std::fs::read_to_string(backup).unwrap(), bad);
    }

    #[test]
    fn duplicate_gets_new_id_and_suffix() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::load(&dir.path().join("s.toml")).store;
        let a = sample("web-01");
        store.upsert(a.clone());
        let id = store.duplicate(a.id).unwrap();
        let d = store.get(id).unwrap();
        assert_ne!(d.id, a.id);
        assert_eq!(d.name, "web-01 (Kopie)");
        assert_eq!(
            Session {
                id: a.id,
                name: a.name.clone(),
                ..d.clone()
            },
            a
        );
    }

    #[test]
    fn upsert_replaces_and_remove_deletes() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::load(&dir.path().join("s.toml")).store;
        let mut a = sample("a");
        store.upsert(a.clone());
        a.host = "changed".into();
        store.upsert(a.clone());
        assert_eq!(store.sessions.len(), 1);
        assert_eq!(store.get(a.id).unwrap().host, "changed");
        store.remove(a.id);
        assert!(store.sessions.is_empty());
    }

    #[test]
    fn groups_sorted_unique() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = SessionStore::load(&dir.path().join("s.toml")).store;
        for g in ["Kunden", "Homelab", "Kunden", ""] {
            let mut s = sample("x");
            s.group = g.into();
            store.upsert(s);
        }
        assert_eq!(store.groups(), vec!["Allgemein", "Homelab", "Kunden"]);
    }

    #[test]
    fn initials_cases() {
        assert_eq!(initials("web-01"), "WE");
        assert_eq!(initials("db primary"), "DP");
        assert_eq!(initials("x"), "X");
        assert_eq!(initials("ä-server"), "ÄS");
        assert_eq!(initials(""), "?");
    }

    #[test]
    fn port_defaults_to_22() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.toml");
        let id = Uuid::new_v4();
        std::fs::write(
            &path,
            format!(
                "version = 1\n[[session]]\nid = \"{id}\"\nname = \"a\"\ngroup = \"\"\nhost = \"h\"\nuser = \"u\"\ncolor = \"#e5484d\"\n"
            ),
        )
        .unwrap();
        let out = SessionStore::load(&path);
        assert_eq!(out.notice, None);
        assert_eq!(out.store.sessions[0].port, 22);
    }
}
