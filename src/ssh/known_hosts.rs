//! `~/.ssh/known_hosts` checks (OpenSSH format).
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use russh::keys::{HashAlg, PublicKey};

#[derive(Debug, PartialEq, Eq)]
pub enum HostKeyStatus {
    Known,
    Unknown,
    /// A different key of the same algorithm is recorded at `line` (1-based).
    Changed {
        line: usize,
    },
}

/// `~/.ssh/known_hosts`
pub fn default_known_hosts() -> PathBuf {
    directories::BaseDirs::new()
        .map(|d| d.home_dir().join(".ssh").join("known_hosts"))
        .unwrap_or_else(|| PathBuf::from("known_hosts"))
}

pub fn check_host_key(
    path: &Path,
    host: &str,
    port: u16,
    key: &PublicKey,
) -> io::Result<HostKeyStatus> {
    if !path.exists() {
        return Ok(HostKeyStatus::Unknown);
    }
    match russh::keys::check_known_hosts_path(host, port, key, path) {
        Ok(true) => Ok(HostKeyStatus::Known),
        Ok(false) => Ok(HostKeyStatus::Unknown),
        Err(russh::keys::Error::KeyChanged { line }) => Ok(HostKeyStatus::Changed { line }),
        Err(e) => Err(io::Error::other(e.to_string())),
    }
}

fn host_pattern(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_owned()
    } else {
        format!("[{host}]:{port}")
    }
}

/// Append `key` for `host:port`. Creates `~/.ssh` (0700) and the file (0600).
pub fn learn_host_key(path: &Path, host: &str, port: u16, key: &PublicKey) -> io::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        if !dir.exists() {
            std::fs::create_dir_all(dir)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
            }
        }
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    // Make sure we start on a fresh line.
    let len = f.metadata()?.len();
    if len > 0 {
        let last = std::fs::read(path)?.last().copied();
        if last != Some(b'\n') {
            f.write_all(b"\n")?;
        }
    }
    let k = key
        .to_openssh()
        .map_err(|e| io::Error::other(e.to_string()))?;
    let k = k.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    writeln!(f, "{} {}", host_pattern(host, port), k)
}

/// `SHA256:…` fingerprint as printed by `ssh-keygen -l`.
pub fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

/// Short algorithm name, e.g. `ed25519`, `rsa`, `ecdsa-sha2-nistp256`.
pub fn key_type(key: &PublicKey) -> String {
    let a = key.algorithm().to_string();
    a.strip_prefix("ssh-").unwrap_or(&a).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::keys::PublicKey;

    const K1: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMtvYiGG4lXnSpipUR6aU5vyxF1dcI2ZbEkxjwRnPkkT";
    const K2: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAdxSIJlFac6h0Q6omqeFL+am/Ql5K+MwWnEMKpHCjSM";

    fn key(s: &str) -> PublicKey {
        PublicKey::from_openssh(s).unwrap()
    }

    #[test]
    fn unknown_then_learned_then_known() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("known_hosts");
        std::fs::write(&p, "").unwrap();
        assert_eq!(
            check_host_key(&p, "srv", 22, &key(K1)).unwrap(),
            HostKeyStatus::Unknown
        );
        learn_host_key(&p, "srv", 22, &key(K1)).unwrap();
        assert_eq!(
            check_host_key(&p, "srv", 22, &key(K1)).unwrap(),
            HostKeyStatus::Known
        );
    }

    #[test]
    fn non_default_port_uses_bracket_form() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("known_hosts");
        learn_host_key(&p, "srv", 2222, &key(K1)).unwrap();
        assert!(
            std::fs::read_to_string(&p)
                .unwrap()
                .starts_with("[srv]:2222 ")
        );
        assert_eq!(
            check_host_key(&p, "srv", 2222, &key(K1)).unwrap(),
            HostKeyStatus::Known
        );
        assert_eq!(
            check_host_key(&p, "srv", 22, &key(K1)).unwrap(),
            HostKeyStatus::Unknown
        );
    }

    #[test]
    fn changed_key_detected() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("known_hosts");
        learn_host_key(&p, "srv", 22, &key(K1)).unwrap();
        assert!(matches!(
            check_host_key(&p, "srv", 22, &key(K2)).unwrap(),
            HostKeyStatus::Changed { line: 1 }
        ));
    }

    #[test]
    fn missing_file_is_unknown() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("sub").join("known_hosts");
        assert_eq!(
            check_host_key(&p, "srv", 22, &key(K1)).unwrap(),
            HostKeyStatus::Unknown
        );
        learn_host_key(&p, "srv", 22, &key(K1)).unwrap();
        assert!(p.exists());
    }

    #[test]
    fn fingerprint_format() {
        let f = fingerprint(&key(K1));
        assert_eq!(f, "SHA256:zGtWZ4+suib0ga67f53u72ZJCD0EEm4tBCGbBw2/xfA");
    }
}
