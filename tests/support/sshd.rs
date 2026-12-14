//! A throwaway OpenSSH server for integration tests.
#![allow(dead_code)]

use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use tempfile::TempDir;

pub const KEY_PASSPHRASE: &str = "hunter2";

pub struct TestSshd {
    pub port: u16,
    pub user: String,
    /// ed25519 client key without passphrase.
    pub client_key: PathBuf,
    /// ed25519 client key with passphrase [`KEY_PASSPHRASE`].
    pub client_key_pw: PathBuf,
    pub host_pubkey: russh::keys::PublicKey,
    pub dir: TempDir,
    child: Option<Child>,
}

fn find(bin: &str, dirs: &[&str]) -> Option<PathBuf> {
    dirs.iter()
        .map(|d| Path::new(d).join(bin))
        .find(|p| p.exists())
}

fn keygen(keygen: &Path, path: &Path, pass: &str) {
    let ok = Command::new(keygen)
        .args(["-q", "-t", "ed25519", "-N", pass, "-f"])
        .arg(path)
        .status()
        .expect("ssh-keygen")
        .success();
    assert!(ok, "ssh-keygen failed");
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

impl TestSshd {
    pub fn start() -> Option<TestSshd> {
        Self::start_inner(false)
    }

    pub fn start_with_password() -> Option<TestSshd> {
        Self::start_inner(true)
    }

    fn start_inner(password: bool) -> Option<TestSshd> {
        let dirs = [
            "/usr/sbin",
            "/usr/bin",
            "/usr/local/sbin",
            "/opt/homebrew/sbin",
        ];
        let (Some(sshd), Some(kg)) = (find("sshd", &dirs), find("ssh-keygen", &dirs)) else {
            eprintln!("SKIP: sshd not found");
            return None;
        };
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let host_key = d.join("host_ed25519");
        let client_key = d.join("client_ed25519");
        let client_key_pw = d.join("client_pw_ed25519");
        keygen(&kg, &host_key, "");
        keygen(&kg, &client_key, "");
        keygen(&kg, &client_key_pw, KEY_PASSPHRASE);
        let mut auth = std::fs::read_to_string(format!("{}.pub", client_key.display())).unwrap();
        auth.push_str(
            &std::fs::read_to_string(format!("{}.pub", client_key_pw.display())).unwrap(),
        );
        std::fs::write(d.join("authorized_keys"), auth).unwrap();
        let host_pub = std::fs::read_to_string(format!("{}.pub", host_key.display())).unwrap();
        let host_pubkey = russh::keys::PublicKey::from_openssh(host_pub.trim()).unwrap();

        let user = std::env::var("USER").unwrap_or_else(|_| whoami());
        let port = free_port();
        let cfg = d.join("sshd_config");
        std::fs::write(
            &cfg,
            format!(
                "Port {port}\nListenAddress 127.0.0.1\nHostKey {hk}\nAuthorizedKeysFile {ak}\nPidFile {pid}\n\
                 UsePAM no\nStrictModes no\nPermitRootLogin yes\nAllowTcpForwarding yes\n\
                 Subsystem sftp internal-sftp\nAcceptEnv LANG LC_*\nPasswordAuthentication {pw}\nKbdInteractiveAuthentication no\n\
                 LogLevel ERROR\n",
                hk = host_key.display(),
                ak = d.join("authorized_keys").display(),
                pid = d.join("sshd.pid").display(),
                pw = if password { "yes" } else { "no" },
            ),
        )
        .unwrap();
        if is_root() {
            let _ = std::fs::create_dir_all("/run/sshd");
        }
        let mut cmd = Command::new(&sshd);
        cmd.arg("-D")
            .arg("-e")
            .arg("-f")
            .arg(&cfg)
            .stdin(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let child = cmd.spawn().expect("spawn sshd");
        let deadline = Instant::now() + Duration::from_secs(5);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(Instant::now() < deadline, "sshd did not start");
            std::thread::sleep(Duration::from_millis(50));
        }
        Some(TestSshd {
            port,
            user,
            client_key,
            client_key_pw,
            host_pubkey,
            dir,
            child: Some(child),
        })
    }

    /// Path of a known_hosts file in the temp dir that already trusts this server.
    pub fn trusted_known_hosts(&self) -> PathBuf {
        let p = self.dir.path().join("known_hosts");
        graphit::ssh::known_hosts::learn_host_key(&p, "127.0.0.1", self.port, &self.host_pubkey)
            .unwrap();
        p
    }

    /// Kill the server and every per-connection child.
    pub fn kill(&mut self) {
        if let Some(mut c) = self.child.take() {
            // Per-connection sshd processes may leave the process group (setsid),
            // so kill every descendant explicitly.
            #[cfg(unix)]
            for pid in descendants(c.id()) {
                unsafe {
                    libc::kill(pid as i32, libc::SIGKILL);
                }
            }
            #[cfg(unix)]
            unsafe {
                libc::killpg(c.id() as i32, libc::SIGKILL);
            }
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for TestSshd {
    fn drop(&mut self) {
        self.kill();
    }
}

fn is_root() -> bool {
    #[cfg(unix)]
    unsafe {
        libc::geteuid() == 0
    }
    #[cfg(not(unix))]
    false
}

fn whoami() -> String {
    String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout)
        .unwrap()
        .trim()
        .to_owned()
}

/// All transitive child processes of `root` (Linux /proc, elsewhere `ps`).
#[cfg(unix)]
fn descendants(root: u32) -> Vec<u32> {
    let mut parents: Vec<(u32, u32)> = Vec::new();
    if let Ok(dir) = std::fs::read_dir("/proc") {
        for e in dir.flatten() {
            let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            let Ok(stat) = std::fs::read_to_string(e.path().join("stat")) else {
                continue;
            };
            // Field 4 (ppid) follows the ")" that ends the command name.
            let Some(rest) = stat.rsplit_once(')').map(|(_, r)| r) else {
                continue;
            };
            if let Some(ppid) = rest.split_whitespace().nth(1).and_then(|p| p.parse().ok()) {
                parents.push((pid, ppid));
            }
        }
    }
    if parents.is_empty() {
        // No /proc (macOS): ask `ps` for every pid/ppid pair.
        if let Ok(o) = Command::new("ps")
            .args(["-A", "-o", "pid=", "-o", "ppid="])
            .output()
        {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                let mut it = line.split_whitespace().map(|n| n.parse::<u32>());
                if let (Some(Ok(pid)), Some(Ok(ppid))) = (it.next(), it.next()) {
                    parents.push((pid, ppid));
                }
            }
        }
    }
    let mut out = Vec::new();
    let mut frontier = vec![root];
    while let Some(p) = frontier.pop() {
        for &(pid, ppid) in &parents {
            if ppid == p && !out.contains(&pid) {
                out.push(pid);
                frontier.push(pid);
            }
        }
    }
    out
}
