//! Update check: asks GitHub for the latest release, at most once a day.
//! Nothing is downloaded or installed; the user gets a link to the release page.

/// GitHub's "latest release" endpoint for Graphit.
pub const RELEASES_API: &str = "https://api.github.com/repos/xNicoo48/graphit/releases/latest";
/// Release pages live below this URL.
pub const RELEASES_PAGE: &str = "https://github.com/xNicoo48/graphit/releases";
/// Seconds between automatic checks.
pub const CHECK_INTERVAL: u64 = 24 * 60 * 60;

/// A release newer than the running version.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    /// `0.2.0` (no leading `v`).
    pub version: String,
    /// Its page on GitHub, built from [`RELEASES_PAGE`], never taken from the reply.
    pub url: String,
}

/// `v1.2.3` or `1.2.3` → `[1, 2, 3]`; anything else → `None`.
pub fn parse_version(s: &str) -> Option<[u64; 3]> {
    let s = s.strip_prefix('v').unwrap_or(s);
    let mut out = [0u64; 3];
    let mut parts = s.split('.');
    for slot in &mut out {
        let p = parts.next()?;
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = p.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// Whether `latest` is a higher version than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// Whether an automatic check is due, given the last check (Unix seconds, 0 = never).
pub fn due(last: u64, now: u64) -> bool {
    last == 0 || now < last || now - last >= CHECK_INTERVAL
}

/// Ask `api_url` for the latest release. `Ok(None)`: `current` is up to date.
pub fn fetch_latest(api_url: &str, current: &str) -> Result<Option<Release>, String> {
    #[derive(serde::Deserialize)]
    struct Reply {
        tag_name: String,
    }
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(std::sync::Arc::new(ring_provider()))
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(std::time::Duration::from_secs(10)))
        .user_agent(format!("Graphit/{current}"))
        .build()
        .into();
    let reply: Reply = agent
        .get(api_url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_json()
        .map_err(|e| e.to_string())?;
    let Some([a, b, c]) = parse_version(&reply.tag_name) else {
        return Err(format!("unexpected release tag {:?}", reply.tag_name));
    };
    let version = format!("{a}.{b}.{c}");
    Ok(is_newer(&version, current).then(|| Release {
        url: format!("{RELEASES_PAGE}/tag/v{version}"),
        version,
    }))
}

/// rustls with `ring` (like russh), so no aws-lc/NASM is needed to build.
/// `ring` lacks post-quantum key exchange; fine for reading a public version number.
#[allow(deprecated)]
fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v1.2.3"), Some([1, 2, 3]));
        assert_eq!(parse_version("0.10.0"), Some([0, 10, 0]));
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3-beta"), None);
        assert_eq!(parse_version("v1.0.0/../x"), None);
        assert!(is_newer("v0.2.0", "0.1.1"));
        assert!(is_newer("0.1.10", "0.1.9"));
        assert!(!is_newer("0.1.1", "0.1.1"));
        assert!(!is_newer("0.1.0", "0.1.1"));
        assert!(!is_newer("garbage", "0.1.1"));
    }

    #[test]
    fn once_a_day() {
        assert!(due(0, 1_000_000));
        assert!(!due(1_000_000, 1_000_000 + CHECK_INTERVAL - 1));
        assert!(due(1_000_000, 1_000_000 + CHECK_INTERVAL));
        // A clock set back far behind the last check: check again.
        assert!(due(1_000_000, 10));
    }
}
