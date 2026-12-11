//! Configuration: sessions, settings and the read-only ssh config.
use std::path::PathBuf;

pub mod sessions;
pub mod settings;
pub mod ssh_config;

pub use sessions::{
    JumpRef, LoadOutcome, SESSION_COLORS, Session, SessionStore, display_group, initials,
};
pub use settings::Settings;

/// Platform config directory for Graphit.
pub fn config_dir() -> PathBuf {
    directories::ProjectDirs::from("dev", "graphit", "Graphit")
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".graphit"))
}
