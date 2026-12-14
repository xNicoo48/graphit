//! Graphit – a modern SSH client with tabs and SFTP.

rust_i18n::i18n!("locales", fallback = "en");

pub mod app;
pub mod config;
pub mod i18n;
pub mod sftp;
pub mod ssh;
pub mod tab;
pub mod term;
pub mod theme;
pub mod update;
