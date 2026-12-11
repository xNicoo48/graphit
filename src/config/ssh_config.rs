//! Read-only parser for the subset of `~/.ssh/config` Graphit understands.
use std::path::{Path, PathBuf};

use uuid::Uuid;

use super::{JumpRef, SESSION_COLORS, Session};

/// A concrete host alias from the ssh config with its effective values.
#[derive(Clone, Debug, PartialEq)]
pub struct SshConfigHost {
    pub alias: String,
    pub host_name: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_file: Option<PathBuf>,
    pub proxy_jump: Vec<String>,
    pub has_proxy_command: bool,
}

struct Block {
    patterns: Vec<String>,
    entries: Vec<(String, String)>,
}

fn is_wildcard(p: &str) -> bool {
    p.contains(['*', '?']) || p.starts_with('!')
}

fn glob(pat: &str, s: &str) -> bool {
    fn go(p: &[char], s: &[char]) -> bool {
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some('*'), _) => go(&p[1..], s) || (!s.is_empty() && go(p, &s[1..])),
            (Some('?'), Some(_)) => go(&p[1..], &s[1..]),
            (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => go(&p[1..], &s[1..]),
            _ => false,
        }
    }
    let p: Vec<char> = pat.chars().collect();
    let s: Vec<char> = s.chars().collect();
    go(&p, &s)
}

fn block_matches(patterns: &[String], alias: &str) -> bool {
    let mut hit = false;
    for p in patterns {
        if let Some(neg) = p.strip_prefix('!') {
            if glob(neg, alias) {
                return false;
            }
        } else if glob(p, alias) {
            hit = true;
        }
    }
    hit
}

fn expand_home(v: &str, home: &Path) -> PathBuf {
    match v.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(v),
    }
}

fn split_line(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let idx = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let key = line[..idx].to_ascii_lowercase();
    let rest = line[idx..]
        .trim_start_matches(|c: char| c.is_whitespace() || c == '=')
        .trim();
    let value = rest.trim_matches('"').to_owned();
    Some((key, value))
}

/// Parse config text. `home` expands `~/` in paths.
pub fn parse_ssh_config(text: &str, home: &Path) -> Vec<SshConfigHost> {
    // Lines before the first Host apply to every host.
    let mut blocks = vec![Block {
        patterns: vec!["*".into()],
        entries: vec![],
    }];
    let mut in_match = false;
    for line in text.lines() {
        let Some((key, value)) = split_line(line) else {
            continue;
        };
        match key.as_str() {
            "host" => {
                in_match = false;
                blocks.push(Block {
                    patterns: value.split_whitespace().map(str::to_owned).collect(),
                    entries: vec![],
                });
            }
            "match" => in_match = true,
            _ if in_match => {}
            _ => blocks
                .last_mut()
                .expect("at least one block")
                .entries
                .push((key, value)),
        }
    }
    let mut aliases: Vec<String> = Vec::new();
    for b in &blocks[1..] {
        for p in &b.patterns {
            if !is_wildcard(p) && !aliases.contains(p) {
                aliases.push(p.clone());
            }
        }
    }
    aliases
        .into_iter()
        .map(|alias| {
            let mut h = SshConfigHost {
                alias: alias.clone(),
                host_name: None,
                user: None,
                port: None,
                identity_file: None,
                proxy_jump: vec![],
                has_proxy_command: false,
            };
            let mut jump_set = false;
            for b in blocks.iter().filter(|b| block_matches(&b.patterns, &alias)) {
                for (k, v) in &b.entries {
                    match k.as_str() {
                        "hostname" if h.host_name.is_none() => h.host_name = Some(v.clone()),
                        "user" if h.user.is_none() => h.user = Some(v.clone()),
                        "port" if h.port.is_none() => h.port = v.parse().ok(),
                        "identityfile" if h.identity_file.is_none() => {
                            h.identity_file = Some(expand_home(v, home))
                        }
                        "proxyjump" if !jump_set => {
                            jump_set = true;
                            if !v.eq_ignore_ascii_case("none") {
                                h.proxy_jump = v.split(',').map(|s| s.trim().to_owned()).collect();
                            }
                        }
                        "proxycommand" if !v.eq_ignore_ascii_case("none") => {
                            h.has_proxy_command = true
                        }
                        _ => {}
                    }
                }
            }
            h
        })
        .collect()
}

/// Read `~/.ssh/config`; empty on any error.
pub fn load_ssh_config() -> Vec<SshConfigHost> {
    let Some(home) = directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf()) else {
        return Vec::new();
    };
    load_ssh_config_from(&home.join(".ssh").join("config"), &home)
}

/// Read a specific ssh config file; empty on any error.
pub fn load_ssh_config_from(path: &Path, home: &Path) -> Vec<SshConfigHost> {
    std::fs::read_to_string(path)
        .map(|t| parse_ssh_config(&t, home))
        .unwrap_or_default()
}

impl SshConfigHost {
    /// Session view of this host for the sidebar (group "SSH-Config").
    pub fn to_session(&self, default_user: &str) -> Session {
        let hash = self
            .alias
            .bytes()
            .fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
        Session {
            id: Uuid::new_v5(
                &Uuid::NAMESPACE_URL,
                format!("ssh-config:{}", self.alias).as_bytes(),
            ),
            name: self.alias.clone(),
            group: "SSH-Config".into(),
            host: self.host_name.clone().unwrap_or_else(|| self.alias.clone()),
            port: self.port.unwrap_or(22),
            user: self.user.clone().unwrap_or_else(|| default_user.to_owned()),
            identity_file: self.identity_file.clone(),
            color: SESSION_COLORS[hash % SESSION_COLORS.len()].to_owned(),
            via: self
                .proxy_jump
                .iter()
                .cloned()
                .map(JumpRef::Address)
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn home() -> &'static Path {
        Path::new("/home/me")
    }

    #[test]
    fn basic_host_block() {
        let h = parse_ssh_config(
            "Host web\n  HostName 10.0.0.1\n  User deploy\n  Port 2222\n  IdentityFile ~/.ssh/id_web\n",
            home(),
        );
        assert_eq!(
            h,
            vec![SshConfigHost {
                alias: "web".into(),
                host_name: Some("10.0.0.1".into()),
                user: Some("deploy".into()),
                port: Some(2222),
                identity_file: Some("/home/me/.ssh/id_web".into()),
                proxy_jump: vec![],
                has_proxy_command: false,
            }]
        );
    }

    #[test]
    fn wildcards_skipped_but_star_defaults_apply() {
        let h = parse_ssh_config("Host *\n User me\nHost db\n HostName db.lan\n", home());
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].alias, "db");
        assert_eq!(h[0].user.as_deref(), Some("me"));
        assert_eq!(h[0].host_name.as_deref(), Some("db.lan"));
    }

    #[test]
    fn first_obtained_value_wins() {
        let h = parse_ssh_config(
            "Host db\n User first\nHost *\n User second\n Port 2200\n",
            home(),
        );
        assert_eq!(h[0].user.as_deref(), Some("first"));
        assert_eq!(h[0].port, Some(2200));
    }

    #[test]
    fn multiple_aliases_one_block() {
        let h = parse_ssh_config("Host a b\n HostName x\n", home());
        assert_eq!(
            h.iter().map(|h| h.alias.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert!(h.iter().all(|h| h.host_name.as_deref() == Some("x")));
    }

    #[test]
    fn proxyjump_list() {
        let h = parse_ssh_config(
            "Host a\n ProxyJump j1,user@j2:2200\nHost b\n ProxyJump none\n",
            home(),
        );
        assert_eq!(h[0].proxy_jump, ["j1", "user@j2:2200"]);
        assert!(h[1].proxy_jump.is_empty());
    }

    #[test]
    fn proxycommand_flagged() {
        let h = parse_ssh_config("Host a\n ProxyCommand ssh -W %h:%p jump\n", home());
        assert!(h[0].has_proxy_command);
    }

    #[test]
    fn case_insensitive_keys_and_equals() {
        let h = parse_ssh_config(
            "# comment\n\nHOST a\n  hostname=foo\n  PORT = 2022\n",
            home(),
        );
        assert_eq!(h[0].host_name.as_deref(), Some("foo"));
        assert_eq!(h[0].port, Some(2022));
    }

    #[test]
    fn match_blocks_ignored() {
        let h = parse_ssh_config(
            "Host a\n User u\nMatch host a\n User other\n Port 1\nHost b\n",
            home(),
        );
        assert_eq!(h[0].user.as_deref(), Some("u"));
        assert_eq!(h[0].port, None);
        assert_eq!(h[1].alias, "b");
    }

    #[test]
    fn include_ignored() {
        let h = parse_ssh_config("Include ~/.ssh/config.d/*\nHost a\n", home());
        assert_eq!(h.len(), 1);
    }

    #[test]
    fn to_session_maps_fields() {
        let h = &parse_ssh_config("Host lab\n HostName 1.2.3.4\n ProxyJump j1\n", home())[0];
        let s = h.to_session("me");
        assert_eq!(s.group, "SSH-Config");
        assert_eq!(s.name, "lab");
        assert_eq!(s.host, "1.2.3.4");
        assert_eq!(s.user, "me");
        assert_eq!(s.port, 22);
        assert_eq!(s.via, vec![crate::config::JumpRef::Address("j1".into())]);
        assert_eq!(s.id, h.to_session("me").id);
    }
}
