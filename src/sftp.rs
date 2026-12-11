//! SFTP backend (filled in by Task 10).
use russh::client::Handle;

use crate::ssh::connect::GraphitHandler;

/// Handle to the SFTP side of a tab.
#[derive(Clone, Default)]
pub struct SftpHandle;

impl SftpHandle {
    pub fn attach(&self, _conn: &Handle<GraphitHandler>) {}
    pub fn detach(&self) {}
}
