use std::{
    env,
    ffi::OsString,
    io::{self, Read, Write},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use rustix::process::{Pid, Signal, kill_process_group};
use thiserror::Error;
use wait_timeout::ChildExt;

#[derive(Debug, Error)]
pub enum ProcessError {
    #[error("{0} could not be started. Is it installed?")]
    NotStarted(String, #[source] io::Error),
    #[error("{0} took too long")]
    TookTooLong(String),
    #[error("{0} stopped answering")]
    Broken(String, #[source] io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub stdout: String,
    pub stderr: String,
}

/// Starts command-line tools the way a terminal would find them.
#[derive(Debug, Clone)]
pub struct Tools {
    path: OsString,
    /// An empty folder, so that no project's instructions are picked up.
    pub folder: PathBuf,
}

/// Set by the agent tools for their children. A reviewer must not look like one.
const AGENT_VARIABLES: [&str; 3] = ["T3CODE", "CLAUDECODE", "CLAUDE_CODE"];

impl Tools {
    pub fn new(home: &Path, folder: PathBuf) -> Result<Self, env::JoinPathsError> {
        let usual = [
            home.join(".local/bin"),
            "/opt/homebrew/bin".into(),
            "/usr/local/bin".into(),
        ];
        // An app started from the Dock gets a PATH without these.
        let inherited = env::var_os("PATH").unwrap_or_default();
        let path = env::join_paths(usual.into_iter().chain(env::split_paths(&inherited)))?;
        Ok(Self { path, folder })
    }

    pub fn command(&self, tool: &str) -> Command {
        let mut command = Command::new(tool);
        let names = env::vars_os().map(|(name, _)| name);
        let of_agents = names.filter(|name| {
            let name = name.to_string_lossy();
            AGENT_VARIABLES
                .iter()
                .any(|prefix| name.starts_with(prefix))
        });
        for name in of_agents {
            command.env_remove(name);
        }
        command.env("PATH", &self.path).current_dir(&self.folder);
        command
    }
}

/// Runs a tool to its end, or stops it when the time is up.
pub fn run(
    mut command: Command,
    (input, time_limit): (&str, Duration),
) -> Result<Output, ProcessError> {
    let name = command.get_program().to_string_lossy().into_owned();
    let broken = |error| ProcessError::Broken(name.clone(), error);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|error| ProcessError::NotStarted(name.clone(), error))?;
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    thread::scope(|scope| {
        let writer = scope.spawn(move || match stdin {
            Some(mut stdin) => stdin.write_all(input.as_bytes()),
            None => Ok(()),
        });
        let stdout = scope.spawn(move || read_all(stdout));
        let stderr = scope.spawn(move || read_all(stderr));
        let ended = child.wait_timeout(time_limit).map_err(broken)?;
        if ended.is_none() {
            // Some tools are a script around the real one, which would go on without it.
            kill_process_group(Pid::from_child(&child), Signal::KILL)
                .map_err(|error| broken(error.into()))?;
            child.wait().map_err(broken)?;
            return Err(ProcessError::TookTooLong(name.clone()));
        }
        // A tool that fails early never reads its input. What it printed says why.
        drop(writer.join());
        Ok(Output {
            stdout: joined(stdout.join()).map_err(broken)?,
            stderr: joined(stderr.join()).map_err(broken)?,
        })
    })
}

fn read_all(pipe: Option<impl Read>) -> io::Result<String> {
    let mut bytes = Vec::new();
    if let Some(mut pipe) = pipe {
        pipe.read_to_end(&mut bytes)?;
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn joined(read: thread::Result<io::Result<String>>) -> io::Result<String> {
    read.unwrap_or_else(|_| Err(io::Error::other("the reading thread stopped")))
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn passes_input_and_collects_output() {
        let output = run(Command::new("cat"), ("hello", Duration::from_secs(5))).unwrap();
        assert_eq!(output.stdout, "hello");
    }

    #[test]
    fn stops_a_tool_that_takes_too_long() {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 30; echo done"]);
        let start = Instant::now();
        let ended = run(command, ("", Duration::from_millis(300)));
        assert!(matches!(ended, Err(ProcessError::TookTooLong(_))));
        assert!(start.elapsed() < Duration::from_secs(10));
    }
}
