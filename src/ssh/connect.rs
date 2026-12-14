//! Hop-chain SSH connections with host-key checks and authentication.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::MethodKind;
use russh::client::{self, AuthResult, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::{PrivateKey, PrivateKeyWithHashAlg, PublicKey};
use tokio::sync::oneshot;

use super::known_hosts::{HostKeyStatus, check_host_key, fingerprint, key_type, learn_host_key};
use super::prompt::{PromptRequest, PromptTx, SecretAnswer};
use super::secrets::{SecretStore, passphrase_account, password_account};
use super::target::HopSpec;

/// Everything a connection attempt needs from the outside world.
#[derive(Clone)]
pub struct ConnectCtx {
    pub known_hosts: PathBuf,
    pub prompts: PromptTx,
    pub secrets: Arc<dyn SecretStore>,
    pub use_agent: bool,
}

/// An established (possibly tunneled) connection.
pub struct Connection {
    pub handle: Handle<GraphitHandler>,
    /// Handles of the jump hops; kept alive for the tunnel.
    pub jumps: Vec<Handle<GraphitHandler>>,
    pub info: ConnInfo,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConnInfo {
    /// Host key type of the final hop, e.g. `ed25519`.
    pub key_type: String,
    pub hops: usize,
}

#[derive(Debug)]
pub enum ConnectError {
    HostKeyChanged { hop: String, line: usize },
    HostKeyRejected(String),
    AuthFailed(String),
    Cancelled,
    Io { hop: String, msg: String },
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use rust_i18n::t;
        match self {
            Self::HostKeyChanged { hop, line } => {
                f.write_str(&t!("connect.host_key_changed", hop = hop, line = line))
            }
            Self::HostKeyRejected(hop) => f.write_str(&t!("connect.host_key_rejected", hop = hop)),
            Self::AuthFailed(hop) => f.write_str(&t!("connect.auth_failed", hop = hop)),
            Self::Cancelled => f.write_str(&t!("common.cancelled")),
            Self::Io { hop, msg } => write!(f, "{hop}: {msg}"),
        }
    }
}

impl std::error::Error for ConnectError {}

#[derive(Debug)]
enum KeyOutcome {
    Changed(usize),
    Rejected,
    Io(String),
}

/// russh client handler: verifies host keys against known_hosts.
pub struct GraphitHandler {
    hop: String,
    host: String,
    port: u16,
    known_hosts: PathBuf,
    prompts: PromptTx,
    outcome: Arc<Mutex<Option<KeyOutcome>>>,
    key_type: Arc<Mutex<Option<String>>>,
}

async fn ask<T>(
    tx: &PromptTx,
    build: impl FnOnce(oneshot::Sender<T>) -> PromptRequest,
) -> Option<T> {
    let (reply, rx) = oneshot::channel();
    tx.send(build(reply)).ok()?;
    rx.await.ok()
}

impl client::Handler for GraphitHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let key: PublicKey = match server {
            russh::keys::PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            russh::keys::PublicKeyOrCertificate::Certificate(c) => {
                PublicKey::new(c.public_key().clone(), "")
            }
        };
        *self.key_type.lock().expect("lock") = Some(key_type(&key));
        let set = |o| *self.outcome.lock().expect("lock") = Some(o);
        match check_host_key(&self.known_hosts, &self.host, self.port, &key) {
            Ok(HostKeyStatus::Known) => Ok(true),
            Ok(HostKeyStatus::Changed { line }) => {
                set(KeyOutcome::Changed(line));
                Ok(false)
            }
            Ok(HostKeyStatus::Unknown) => {
                let trusted = ask(&self.prompts, |reply| PromptRequest::HostKeyUnknown {
                    hop: self.hop.clone(),
                    key_type: key_type(&key),
                    fingerprint: fingerprint(&key),
                    reply,
                })
                .await
                .unwrap_or(false);
                if !trusted {
                    set(KeyOutcome::Rejected);
                    return Ok(false);
                }
                if let Err(e) = learn_host_key(&self.known_hosts, &self.host, self.port, &key) {
                    set(KeyOutcome::Io(format!("known_hosts: {e}")));
                    return Ok(false);
                }
                Ok(true)
            }
            Err(e) => {
                set(KeyOutcome::Io(format!("known_hosts: {e}")));
                Ok(false)
            }
        }
    }
}

fn client_config() -> Arc<client::Config> {
    Arc::new(client::Config {
        inactivity_timeout: None,
        keepalive_interval: Some(Duration::from_secs(15)),
        keepalive_max: 3,
        nodelay: true,
        ..Default::default()
    })
}

/// Connect through every hop in order; the last hop is the target.
pub async fn connect_chain(hops: &[HopSpec], ctx: &ConnectCtx) -> Result<Connection, ConnectError> {
    let mut jumps: Vec<Handle<GraphitHandler>> = Vec::new();
    for (i, hop) in hops.iter().enumerate() {
        let outcome = Arc::new(Mutex::new(None));
        let kt = Arc::new(Mutex::new(None));
        let handler = GraphitHandler {
            hop: hop.label.clone(),
            host: hop.host.clone(),
            port: hop.port,
            known_hosts: ctx.known_hosts.clone(),
            prompts: ctx.prompts.clone(),
            outcome: outcome.clone(),
            key_type: kt.clone(),
        };
        let io = |msg: String| ConnectError::Io {
            hop: hop.label.clone(),
            msg,
        };
        let result = match jumps.last() {
            None => client::connect(client_config(), (hop.host.as_str(), hop.port), handler).await,
            Some(prev) => {
                let ch = prev
                    .channel_open_direct_tcpip(hop.host.clone(), hop.port as u32, "127.0.0.1", 0)
                    .await
                    .map_err(|e| {
                        io(rust_i18n::t!("connect.tunnel_failed", error = e).into_owned())
                    })?;
                client::connect_stream(client_config(), ch.into_stream(), handler).await
            }
        };
        let mut handle = match result {
            Ok(h) => h,
            Err(e) => {
                return Err(match outcome.lock().expect("lock").take() {
                    Some(KeyOutcome::Changed(line)) => ConnectError::HostKeyChanged {
                        hop: hop.label.clone(),
                        line,
                    },
                    Some(KeyOutcome::Rejected) => ConnectError::HostKeyRejected(hop.label.clone()),
                    Some(KeyOutcome::Io(m)) => io(m),
                    None => io(e.to_string()),
                });
            }
        };
        authenticate(&mut handle, hop, ctx).await?;
        let key_type = kt.lock().expect("lock").clone().unwrap_or_default();
        if i + 1 == hops.len() {
            return Ok(Connection {
                handle,
                jumps,
                info: ConnInfo {
                    key_type,
                    hops: hops.len(),
                },
            });
        }
        jumps.push(handle);
    }
    Err(ConnectError::Io {
        hop: String::new(),
        msg: rust_i18n::t!("connect.no_hops").into_owned(),
    })
}

fn default_identities() -> Vec<PathBuf> {
    let Some(home) = directories::BaseDirs::new().map(|d| d.home_dir().join(".ssh")) else {
        return Vec::new();
    };
    ["id_ed25519", "id_ecdsa", "id_rsa"]
        .iter()
        .map(|n| home.join(n))
        .filter(|p| p.exists())
        .collect()
}

async fn ask_secret(
    ctx: &ConnectCtx,
    build: impl FnOnce(oneshot::Sender<Option<SecretAnswer>>) -> PromptRequest,
) -> Option<SecretAnswer> {
    ask(&ctx.prompts, build).await.flatten()
}

/// Load a private key, asking for (and possibly remembering) its passphrase.
async fn load_key(path: &Path, ctx: &ConnectCtx) -> Option<PrivateKey> {
    match russh::keys::load_secret_key(path, None) {
        Ok(k) => return Some(k),
        Err(russh::keys::Error::KeyIsEncrypted) => {}
        Err(e) => {
            tracing::debug!("key {}: {e}", path.display());
            return None;
        }
    }
    let account = passphrase_account(path);
    if let Some(stored) = ctx.secrets.get(&account) {
        match russh::keys::load_secret_key(path, Some(&stored)) {
            Ok(k) => return Some(k),
            Err(_) => ctx.secrets.delete(&account),
        }
    }
    for _ in 0..3 {
        let answer = ask_secret(ctx, |reply| PromptRequest::Passphrase {
            key_path: path.to_path_buf(),
            reply,
        })
        .await?;
        if let Ok(k) = russh::keys::load_secret_key(path, Some(&answer.value)) {
            if answer.remember {
                if let Err(e) = ctx.secrets.set(&account, &answer.value) {
                    tracing::warn!("Passphrase nicht gespeichert: {e}");
                }
            }
            return Some(k);
        }
    }
    None
}

fn remaining(r: &AuthResult) -> Option<Vec<MethodKind>> {
    match r {
        AuthResult::Success => None,
        AuthResult::Failure {
            remaining_methods, ..
        } => Some(remaining_methods.to_vec()),
    }
}

async fn authenticate(
    h: &mut Handle<GraphitHandler>,
    hop: &HopSpec,
    ctx: &ConnectCtx,
) -> Result<(), ConnectError> {
    let io = |e: russh::Error| ConnectError::Io {
        hop: hop.label.clone(),
        msg: e.to_string(),
    };
    let user = hop.user.clone();
    let Some(mut methods) = remaining(&h.authenticate_none(user.clone()).await.map_err(io)?) else {
        return Ok(());
    };

    // 1. ssh-agent
    #[cfg(unix)]
    if ctx.use_agent && methods.contains(&MethodKind::PublicKey) {
        if let Ok(mut agent) = russh::keys::agent::client::AgentClient::connect_env().await {
            if let Ok(ids) = agent.request_identities().await {
                let rsa_hash = h.best_supported_rsa_hash().await.ok().flatten().flatten();
                for id in ids {
                    let key = id.public_key().into_owned();
                    let hash = if key.algorithm().is_rsa() {
                        rsa_hash
                    } else {
                        None
                    };
                    if let Ok(r) = h
                        .authenticate_publickey_with(user.clone(), key, hash, &mut agent)
                        .await
                    {
                        match remaining(&r) {
                            None => return Ok(()),
                            Some(m) => methods = m,
                        }
                    }
                }
            }
        }
    }

    // 2. key files
    if methods.contains(&MethodKind::PublicKey) {
        let candidates = match &hop.identity_file {
            Some(p) => vec![p.clone()],
            None => default_identities(),
        };
        for path in candidates {
            let Some(key) = load_key(&path, ctx).await else {
                continue;
            };
            let hash = if key.algorithm().is_rsa() {
                h.best_supported_rsa_hash().await.ok().flatten().flatten()
            } else {
                None
            };
            let r = h
                .authenticate_publickey(
                    user.clone(),
                    PrivateKeyWithHashAlg::new(Arc::new(key), hash),
                )
                .await
                .map_err(io)?;
            match remaining(&r) {
                None => return Ok(()),
                Some(m) => methods = m,
            }
        }
    }

    // 3. password
    if methods.contains(&MethodKind::Password) {
        let account = password_account(hop);
        if let Some(stored) = ctx.secrets.get(&account) {
            match remaining(
                &h.authenticate_password(user.clone(), stored)
                    .await
                    .map_err(io)?,
            ) {
                None => return Ok(()),
                Some(m) => {
                    ctx.secrets.delete(&account);
                    methods = m;
                }
            }
        }
        for _ in 0..3 {
            let Some(answer) = ask_secret(ctx, |reply| PromptRequest::Password {
                hop: hop.label.clone(),
                reply,
            })
            .await
            else {
                return Err(ConnectError::Cancelled);
            };
            match remaining(
                &h.authenticate_password(user.clone(), answer.value.clone())
                    .await
                    .map_err(io)?,
            ) {
                None => {
                    if answer.remember {
                        if let Err(e) = ctx.secrets.set(&account, &answer.value) {
                            tracing::warn!("Passwort nicht gespeichert: {e}");
                        }
                    }
                    return Ok(());
                }
                Some(m) => methods = m,
            }
            if !methods.contains(&MethodKind::Password) {
                break;
            }
        }
    }

    // 4. keyboard-interactive (2FA)
    if methods.contains(&MethodKind::KeyboardInteractive) {
        let mut resp = h
            .authenticate_keyboard_interactive_start(user.clone(), None)
            .await
            .map_err(io)?;
        loop {
            match resp {
                KeyboardInteractiveAuthResponse::Success => return Ok(()),
                KeyboardInteractiveAuthResponse::Failure { .. } => break,
                KeyboardInteractiveAuthResponse::InfoRequest {
                    name,
                    instructions,
                    prompts,
                } => {
                    let answers = if prompts.is_empty() {
                        Vec::new()
                    } else {
                        let p = prompts.iter().map(|p| (p.prompt.clone(), p.echo)).collect();
                        ask(&ctx.prompts, |reply| PromptRequest::KeyboardInteractive {
                            hop: hop.label.clone(),
                            name,
                            instructions,
                            prompts: p,
                            reply,
                        })
                        .await
                        .flatten()
                        .ok_or(ConnectError::Cancelled)?
                    };
                    resp = h
                        .authenticate_keyboard_interactive_respond(answers)
                        .await
                        .map_err(io)?;
                }
            }
        }
    }

    Err(ConnectError::AuthFailed(hop.label.clone()))
}
