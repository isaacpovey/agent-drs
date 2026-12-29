use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use thiserror::Error;

use super::{T3Folder, ThreadId};

#[derive(Debug, Error)]
pub enum SendError {
    #[error("T3 Code's command could not be started")]
    NotStarted(#[source] std::io::Error),
    #[error("T3 Code did not take the message: {0}")]
    Refused(String),
    #[error("T3 Code's environment id could not be read")]
    NoEnvironment(#[source] std::io::Error),
    #[error("the thread could not be opened")]
    NotOpened,
}

/// What can be done to a thread in T3 Code.
#[derive(Debug, Clone)]
pub struct Threads {
    folder: T3Folder,
    command: PathBuf,
}

impl Threads {
    pub fn in_home(home: &Path) -> Self {
        Self {
            folder: T3Folder::in_home(home),
            command: home.join(".t3/bin/t3"),
        }
    }

    /// The agent gets it as its next turn. Nothing it is doing now is interrupted.
    pub fn send(&self, thread: &ThreadId, message: &str) -> Result<(), SendError> {
        let mut child = Command::new(&self.command)
            .args(["thread", "send", thread.as_str(), "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(SendError::NotStarted)?;
        if let Some(mut input) = child.stdin.take() {
            input
                .write_all(message.as_bytes())
                .map_err(SendError::NotStarted)?;
        }
        let output = child.wait_with_output().map_err(SendError::NotStarted)?;
        match output.status.success() {
            true => Ok(()),
            false => {
                let reason = String::from_utf8_lossy(&output.stderr);
                Err(SendError::Refused(reason.trim().to_owned()))
            }
        }
    }

    pub fn open(&self, thread: &ThreadId) -> Result<(), SendError> {
        let environment = std::fs::read_to_string(self.folder.environment_id());
        let environment = environment.map_err(SendError::NoEnvironment)?;
        let link = format!("t3code://threads/{}/{thread}", environment.trim());
        let opened = Command::new("/usr/bin/open").arg(link).status();
        match opened.map_err(SendError::NotStarted)?.success() {
            true => Ok(()),
            false => Err(SendError::NotOpened),
        }
    }
}
