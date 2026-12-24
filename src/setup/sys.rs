//! What setup reads and drives: environment, filesystem root, commands and
//! the messages it prints. Everything is injectable.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::diagnosis::System;

/// One command to run.
#[derive(Debug, Clone)]
pub(super) struct Cmd {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub envs: Vec<(&'static str, OsString)>,
    pub io: Io,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Io {
    /// Collect stdout and stderr.
    Capture,
    /// The user sees and answers it.
    Inherit,
    /// Left running after setup ends.
    Detach,
}

impl Cmd {
    pub fn new(program: impl AsRef<OsStr>) -> Self {
        Self {
            program: program.as_ref().to_os_string(),
            args: Vec::new(),
            envs: Vec::new(),
            io: Io::Capture,
        }
    }
    pub fn args<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(mut self, args: I) -> Self {
        self.args
            .extend(args.into_iter().map(|a| a.as_ref().to_os_string()));
        self
    }
    pub fn env(mut self, key: &'static str, value: impl AsRef<OsStr>) -> Self {
        self.envs.push((key, value.as_ref().to_os_string()));
        self
    }
    pub fn io(mut self, io: Io) -> Self {
        self.io = io;
        self
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Output {
    /// `None` when a signal ended it.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }
}

pub(super) trait Runner {
    fn run(&self, cmd: &Cmd) -> io::Result<Output>;
    /// The program `PATH` would run.
    fn find(&self, program: &str) -> Option<PathBuf>;
}

pub(super) struct RealRunner;

impl Runner for RealRunner {
    fn run(&self, cmd: &Cmd) -> io::Result<Output> {
        let mut command = Command::new(&cmd.program);
        command.args(&cmd.args);
        command.envs(cmd.envs.iter().map(|(k, v)| (k, v)));
        match cmd.io {
            Io::Capture => {
                // Parsed below: keep it untranslated.
                let out = command.env("LC_ALL", "C").stdin(Stdio::null()).output()?;
                Ok(Output {
                    code: out.status.code(),
                    stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                    stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
                })
            }
            Io::Inherit => Ok(Output {
                code: command.status()?.code(),
                ..Output::default()
            }),
            Io::Detach => {
                use std::os::unix::process::CommandExt;
                command
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .process_group(0)
                    .spawn()?;
                Ok(Output {
                    code: Some(0),
                    ..Output::default()
                })
            }
        }
    }

    #[allow(clippy::unused_self)]
    fn find(&self, program: &str) -> Option<PathBuf> {
        use std::os::unix::fs::PermissionsExt;
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|dir| dir.join(program))
            .find(|path| {
                path.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            })
    }
}

/// `systemctl --user <args>`.
pub(super) fn systemctl(args: &[&str]) -> Cmd {
    Cmd::new("systemctl").args(["--user"]).args(args)
}

pub(super) struct Ctx<'a> {
    pub vars: BTreeMap<String, String>,
    /// `/`, where the system's own files are looked up.
    pub root: PathBuf,
    /// The unpacked release: the directory holding the new binaries.
    pub source: PathBuf,
    pub runner: &'a dyn Runner,
    pub system: System,
    pub tty: bool,
    pub quiet: bool,
    pub interrupted: Arc<AtomicBool>,
    pub out: RefCell<Box<dyn Write + 'a>>,
    pub err: RefCell<Box<dyn Write + 'a>>,
}

impl Ctx<'_> {
    /// A variable that is set and not empty.
    pub fn var(&self, name: &str) -> Option<&str> {
        self.vars
            .get(name)
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }

    pub fn run(&self, cmd: &Cmd) -> io::Result<Output> {
        self.runner.run(cmd)
    }

    /// Whether the command ran and succeeded.
    pub fn ok(&self, cmd: &Cmd) -> bool {
        self.run(cmd).is_ok_and(|o| o.success())
    }

    pub fn user_manager(&self) -> bool {
        self.runner.find("systemctl").is_some() && self.ok(&systemctl(&["show-environment"]))
    }

    /// Stops between steps after Ctrl+C or `kill`, so the rollback still runs.
    pub fn checkpoint(&self) -> anyhow::Result<()> {
        anyhow::ensure!(!self.interrupted.load(Ordering::SeqCst), "Interrupted.");
        Ok(())
    }

    fn message(&self, mark: &str, text: &str) {
        let _ = writeln!(self.err.borrow_mut(), "{mark} {text}\x1b[0m");
    }
    pub fn info(&self, text: &str) {
        if !self.quiet {
            self.message("\x1b[1;34m==>\x1b[0m \x1b[1m", text);
        }
    }
    pub fn success(&self, text: &str) {
        if !self.quiet {
            self.message("\x1b[1;32m==>\x1b[0m \x1b[1;32m", text);
        }
    }
    pub fn warn(&self, text: &str) {
        self.message("\x1b[1;33m==> WARNING:\x1b[0m \x1b[1m", text);
    }
    pub fn error(&self, text: &str) {
        self.message("\x1b[1;31m==> ERROR:\x1b[0m \x1b[1m", text);
    }
    /// A line on standard output.
    pub fn print(&self, text: &str) {
        let _ = writeln!(self.out.borrow_mut(), "{text}");
    }
    /// A line under a warning: commands the user copies.
    pub fn detail(&self, text: &str) {
        let _ = writeln!(self.err.borrow_mut(), "    {text}");
    }
}
