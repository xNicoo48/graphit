//! Addresses and hop-chain resolution.
use std::path::PathBuf;

use uuid::Uuid;

use crate::config::ssh_config::SshConfigHost;
use crate::config::{JumpRef, Session};

/// One SSH connection in a chain.
#[derive(Clone, Debug, PartialEq)]
pub struct HopSpec {
    /// `user@host:port`
    pub label: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub identity_file: Option<PathBuf>,
}

impl HopSpec {
    pub fn new(user: String, host: String, port: u16, identity_file: Option<PathBuf>) -> Self {
        let shown = if host.contains(':') {
            format!("[{host}]")
        } else {
            host.clone()
        };
        Self {
            label: format!("{user}@{shown}:{port}"),
            host,
            port,
            user,
            identity_file,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum ResolveError {
    BadAddress(String),
    UnknownSession(Uuid),
    Cycle,
    ProxyCommand,
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use rust_i18n::t;
        f.write_str(&match self {
            Self::BadAddress(a) => t!("resolve.bad_address", address = a),
            Self::UnknownSession(_) => t!("resolve.unknown_session"),
            Self::Cycle => t!("resolve.cycle"),
            Self::ProxyCommand => t!("resolve.proxy_command"),
        })
    }
}

impl std::error::Error for ResolveError {}

const MAX_DEPTH: usize = 8;

/// Split `[user@]host[:port]` keeping track of what was given explicitly.
fn parse_parts(s: &str) -> Result<(Option<String>, String, Option<u16>), ResolveError> {
    let bad = || ResolveError::BadAddress(s.to_owned());
    let t = s.trim();
    if t.is_empty() || t.contains(char::is_whitespace) {
        return Err(bad());
    }
    let (user, rest) = match t.rsplit_once('@') {
        Some((u, r)) if !u.is_empty() => (Some(u.to_owned()), r),
        Some(_) => return Err(bad()),
        None => (None, t),
    };
    let (host, port) = if let Some(r) = rest.strip_prefix('[') {
        let (h, after) = r.split_once(']').ok_or_else(bad)?;
        let port = match after {
            "" => None,
            p => Some(p.strip_prefix(':').ok_or_else(bad)?),
        };
        (h, port)
    } else if rest.matches(':').count() == 1 {
        let (h, p) = rest.split_once(':').expect("one colon");
        (h, Some(p))
    } else {
        (rest, None)
    };
    if host.is_empty() {
        return Err(bad());
    }
    let port = match port {
        Some(p) => Some(p.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(bad)?),
        None => None,
    };
    Ok((user, host.to_owned(), port))
}

/// Parse `[user@]host[:port]` (IPv6 in brackets).
pub fn parse_address(s: &str, default_user: &str) -> Result<(String, String, u16), ResolveError> {
    let (u, h, p) = parse_parts(s)?;
    Ok((
        u.unwrap_or_else(|| default_user.to_owned()),
        h,
        p.unwrap_or(22),
    ))
}

/// Current OS user name.
pub fn local_user() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "root".into())
}

struct Ctx<'a> {
    sessions: &'a [Session],
    ssh_hosts: &'a [SshConfigHost],
    default_user: &'a str,
}

impl Ctx<'_> {
    fn session_chain(&self, s: &Session, depth: usize) -> Result<Vec<HopSpec>, ResolveError> {
        if depth > MAX_DEPTH {
            return Err(ResolveError::Cycle);
        }
        if self
            .ssh_hosts
            .iter()
            .any(|h| h.has_proxy_command && h.to_session(self.default_user).id == s.id)
        {
            return Err(ResolveError::ProxyCommand);
        }
        let mut hops = Vec::new();
        for j in &s.via {
            match j {
                JumpRef::Session(id) => {
                    let js = self
                        .find_session(*id)
                        .ok_or(ResolveError::UnknownSession(*id))?;
                    hops.extend(self.session_chain(&js, depth + 1)?);
                }
                JumpRef::Address(a) => hops.extend(self.address_chain(a, depth + 1)?),
            }
        }
        let user = if s.user.is_empty() {
            self.default_user.to_owned()
        } else {
            s.user.clone()
        };
        hops.push(HopSpec::new(
            user,
            s.host.clone(),
            s.port,
            s.identity_file.clone(),
        ));
        Ok(hops)
    }

    fn find_session(&self, id: Uuid) -> Option<Session> {
        self.sessions
            .iter()
            .find(|s| s.id == id)
            .cloned()
            .or_else(|| {
                self.ssh_hosts
                    .iter()
                    .map(|h| h.to_session(self.default_user))
                    .find(|s| s.id == id)
            })
    }

    fn address_chain(&self, a: &str, depth: usize) -> Result<Vec<HopSpec>, ResolveError> {
        if depth > MAX_DEPTH {
            return Err(ResolveError::Cycle);
        }
        let (user, host, port) = parse_parts(a)?;
        let Some(cfg) = self.ssh_hosts.iter().find(|h| h.alias == host) else {
            let user = user.unwrap_or_else(|| self.default_user.to_owned());
            return Ok(vec![HopSpec::new(user, host, port.unwrap_or(22), None)]);
        };
        if cfg.has_proxy_command {
            return Err(ResolveError::ProxyCommand);
        }
        let mut hops = Vec::new();
        for j in &cfg.proxy_jump {
            hops.extend(self.address_chain(j, depth + 1)?);
        }
        hops.push(HopSpec::new(
            user.or_else(|| cfg.user.clone())
                .unwrap_or_else(|| self.default_user.to_owned()),
            cfg.host_name.clone().unwrap_or_else(|| cfg.alias.clone()),
            port.or(cfg.port).unwrap_or(22),
            cfg.identity_file.clone(),
        ));
        Ok(hops)
    }
}

/// Resolve the full chain for `target`: first element is the outermost jump,
/// last is the target itself.
pub fn resolve_chain(
    target: &Session,
    sessions: &[Session],
    ssh_hosts: &[SshConfigHost],
    default_user: &str,
) -> Result<Vec<HopSpec>, ResolveError> {
    Ctx {
        sessions,
        ssh_hosts,
        default_user,
    }
    .session_chain(target, 0)
}

/// Resolve a typed address (quick connect), honouring ssh-config aliases.
pub fn resolve_address(
    addr: &str,
    sessions: &[Session],
    ssh_hosts: &[SshConfigHost],
    default_user: &str,
) -> Result<Vec<HopSpec>, ResolveError> {
    Ctx {
        sessions,
        ssh_hosts,
        default_user,
    }
    .address_chain(addr, 0)
}

#[cfg(test)]
#[allow(clippy::cloned_ref_to_slice_refs)]
mod tests {
    use super::*;
    use crate::config::ssh_config::parse_ssh_config;
    use crate::config::{JumpRef, Session};
    use std::path::Path;
    use uuid::Uuid;

    fn sess(name: &str, host: &str, via: Vec<JumpRef>) -> Session {
        Session {
            id: Uuid::new_v4(),
            name: name.into(),
            group: String::new(),
            host: host.into(),
            port: 22,
            user: "u".into(),
            identity_file: None,
            color: "#e5484d".into(),
            via,
        }
    }

    fn labels(h: &[HopSpec]) -> Vec<String> {
        h.iter().map(|h| h.label.clone()).collect()
    }

    #[test]
    fn parse_address_forms() {
        let p = |s| parse_address(s, "def");
        assert_eq!(p("h"), Ok(("def".into(), "h".into(), 22)));
        assert_eq!(p("u@h"), Ok(("u".into(), "h".into(), 22)));
        assert_eq!(p("u@h:2200"), Ok(("u".into(), "h".into(), 2200)));
        assert_eq!(p("[::1]:2222"), Ok(("def".into(), "::1".into(), 2222)));
        assert_eq!(p("u@[fe80::1]"), Ok(("u".into(), "fe80::1".into(), 22)));
        assert_eq!(p("  u@h  "), Ok(("u".into(), "h".into(), 22)));
        for bad in ["", "u@", "h:abc", "h:70000", "@h", "[::1", "a b"] {
            assert!(matches!(p(bad), Err(ResolveError::BadAddress(_))), "{bad}");
        }
    }

    #[test]
    fn direct_session_is_one_hop() {
        let t = sess("t", "target", vec![]);
        let h = resolve_chain(&t, &[t.clone()], &[], "me").unwrap();
        assert_eq!(labels(&h), ["u@target:22"]);
        assert_eq!(h[0].host, "target");
        assert_eq!(h[0].user, "u");
    }

    #[test]
    fn via_session_then_address_order() {
        let b = sess("b", "bastion", vec![]);
        let t = sess(
            "t",
            "target",
            vec![
                JumpRef::Session(b.id),
                JumpRef::Address("x@inner:2200".into()),
            ],
        );
        let h = resolve_chain(&t, &[b.clone(), t.clone()], &[], "me").unwrap();
        assert_eq!(labels(&h), ["u@bastion:22", "x@inner:2200", "u@target:22"]);
    }

    #[test]
    fn nested_via() {
        let b = sess("b", "bastion", vec![JumpRef::Address("edge".into())]);
        let t = sess("t", "target", vec![JumpRef::Session(b.id)]);
        let h = resolve_chain(&t, &[b.clone(), t.clone()], &[], "me").unwrap();
        assert_eq!(labels(&h), ["me@edge:22", "u@bastion:22", "u@target:22"]);
    }

    #[test]
    fn alias_resolves_through_ssh_config() {
        let cfg = parse_ssh_config(
            "Host j1\n HostName 10.0.0.9\n User ops\n ProxyJump j0\n IdentityFile /k\nHost j0\n HostName 10.0.0.1\n",
            Path::new("/home/me"),
        );
        let t = sess("t", "target", vec![JumpRef::Address("j1".into())]);
        let h = resolve_chain(&t, &[t.clone()], &cfg, "me").unwrap();
        assert_eq!(
            labels(&h),
            ["me@10.0.0.1:22", "ops@10.0.0.9:22", "u@target:22"]
        );
        assert_eq!(h[1].identity_file.as_deref(), Some(Path::new("/k")));
        let h = resolve_chain(
            &sess("t", "target", vec![JumpRef::Address("root@j1:2022".into())]),
            &[],
            &cfg,
            "me",
        )
        .unwrap();
        assert_eq!(h[1].label, "root@10.0.0.9:2022");
    }

    #[test]
    fn cycle_detected() {
        let mut a = sess("a", "a", vec![]);
        let mut b = sess("b", "b", vec![]);
        a.via = vec![JumpRef::Session(b.id)];
        b.via = vec![JumpRef::Session(a.id)];
        assert_eq!(
            resolve_chain(&a, &[a.clone(), b.clone()], &[], "me"),
            Err(ResolveError::Cycle)
        );
        let cfg = parse_ssh_config(
            "Host x\n ProxyJump y\nHost y\n ProxyJump x\n",
            Path::new("/h"),
        );
        let t = sess("t", "t", vec![JumpRef::Address("x".into())]);
        assert_eq!(resolve_chain(&t, &[], &cfg, "me"), Err(ResolveError::Cycle));
    }

    #[test]
    fn resolve_address_plain_and_alias() {
        let cfg = parse_ssh_config("Host lab\n HostName 10.1.1.1\n User ops\n", Path::new("/h"));
        assert_eq!(
            labels(&resolve_address("x@h:2", &[], &cfg, "me").unwrap()),
            ["x@h:2"]
        );
        assert_eq!(
            labels(&resolve_address("lab", &[], &cfg, "me").unwrap()),
            ["ops@10.1.1.1:22"]
        );
        assert_eq!(
            labels(&resolve_address("[::1]", &[], &[], "me").unwrap()),
            ["me@[::1]:22"]
        );
    }

    #[test]
    fn unknown_session() {
        let id = Uuid::new_v4();
        let t = sess("t", "t", vec![JumpRef::Session(id)]);
        assert_eq!(
            resolve_chain(&t, &[t.clone()], &[], "me"),
            Err(ResolveError::UnknownSession(id))
        );
    }

    #[test]
    fn proxy_command_rejected() {
        let cfg = parse_ssh_config("Host pc\n ProxyCommand nc %h %p\n", Path::new("/h"));
        let t = cfg[0].to_session("me");
        assert_eq!(
            resolve_chain(&t, &[], &cfg, "me"),
            Err(ResolveError::ProxyCommand)
        );
        let t2 = sess("t", "t", vec![JumpRef::Address("pc".into())]);
        assert_eq!(
            resolve_chain(&t2, &[], &cfg, "me"),
            Err(ResolveError::ProxyCommand)
        );
    }
}
