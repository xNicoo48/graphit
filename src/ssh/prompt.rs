//! Requests from connection tasks to the UI.
use std::path::PathBuf;

use tokio::sync::oneshot;

/// A secret typed by the user, optionally to be remembered.
#[derive(Clone, Debug)]
pub struct SecretAnswer {
    pub value: String,
    pub remember: bool,
}

/// Something the connection needs the user to decide or type.
#[derive(Debug)]
pub enum PromptRequest {
    HostKeyUnknown {
        hop: String,
        key_type: String,
        fingerprint: String,
        reply: oneshot::Sender<bool>,
    },
    Password {
        hop: String,
        reply: oneshot::Sender<Option<SecretAnswer>>,
    },
    Passphrase {
        key_path: PathBuf,
        reply: oneshot::Sender<Option<SecretAnswer>>,
    },
    KeyboardInteractive {
        hop: String,
        name: String,
        instructions: String,
        /// (prompt text, echo)
        prompts: Vec<(String, bool)>,
        reply: oneshot::Sender<Option<Vec<String>>>,
    },
}

pub type PromptTx = tokio::sync::mpsc::UnboundedSender<PromptRequest>;
pub type PromptRx = tokio::sync::mpsc::UnboundedReceiver<PromptRequest>;
