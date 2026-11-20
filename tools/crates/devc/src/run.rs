//! Running `nix`, `git`, the container runtime and the dev container CLI.

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Where and how to run the tools. Tests set the environment.
#[derive(Debug)]
pub(crate) struct Tools {
    pub(crate) dir: PathBuf,
    pub(crate) env: Vec<(OsString, OsString)>,
}

impl Tools {
    pub(crate) fn new() -> Tools {
        Tools {
            dir: PathBuf::from("."),
            env: Vec::new(),
        }
    }

    pub(crate) fn command<S: AsRef<OsStr>>(
        &self,
        program: impl AsRef<OsStr>,
        args: &[S],
    ) -> Command {
        let mut command = Command::new(program);
        command
            .args(args)
            .current_dir(&self.dir)
            .envs(self.env.iter().map(|(k, v)| (k, v)));
        command
    }

    /// An environment variable, as the tools see it.
    pub(crate) fn var(&self, name: &str) -> Option<OsString> {
        self.env
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .or_else(|| std::env::var_os(name))
    }

    /// Whether `program` is on PATH.
    pub(crate) fn has(&self, program: &str) -> bool {
        self.var("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|dir| is_executable(&dir.join(program)))
        })
    }

    /// The command's output, its errors shown.
    pub(crate) fn capture<S: AsRef<OsStr>>(
        &self,
        program: &str,
        args: &[S],
    ) -> Result<String, String> {
        let output = self
            .command(program, args)
            .stdin(Stdio::null())
            .stderr(Stdio::inherit())
            .output()
            .map_err(|e| format!("{program}: {e}"))?;
        if output.status.success() {
            String::from_utf8(output.stdout).map_err(|e| format!("{program}: {e}"))
        } else {
            Err(format!("{program} failed ({})", output.status))
        }
    }

    /// The command's output, or `None` when it fails; its errors hidden.
    pub(crate) fn query<S: AsRef<OsStr>>(&self, program: &str, args: &[S]) -> Option<String> {
        let output = self
            .command(program, args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if output.status.success() {
            String::from_utf8(output.stdout).ok()
        } else {
            None
        }
    }

    /// Runs the command, its output on stderr: stdout stays for what devc
    /// prints.
    pub(crate) fn run<S: AsRef<OsStr>>(&self, program: &str, args: &[S]) -> Result<(), String> {
        let status = self
            .command(program, args)
            .stdin(Stdio::null())
            .stdout(std::io::stderr())
            .status()
            .map_err(|e| format!("{program}: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("{program} failed ({status})"))
        }
    }

    /// Runs the command with `input` on stdin, its output on stderr.
    pub(crate) fn feed<S: AsRef<OsStr>>(
        &self,
        program: &str,
        args: &[S],
        input: &[u8],
    ) -> Result<(), String> {
        let mut child = self
            .command(program, args)
            .stdin(Stdio::piped())
            .stdout(std::io::stderr())
            .spawn()
            .map_err(|e| format!("{program}: {e}"))?;
        // Closed after writing: the command reads to the end.
        let written = child.stdin.take().expect("piped stdin").write_all(input);
        let status = child.wait().map_err(|e| format!("{program}: {e}"))?;
        if !status.success() {
            return Err(format!("{program} failed ({status})"));
        }
        written.map_err(|e| format!("{program}: {e}"))
    }

    /// `producer | consumer`, the consumer's output on stderr.
    pub(crate) fn pipe(&self, producer: &Path, program: &str, args: &[&str]) -> Result<(), String> {
        let mut source = self
            .command(producer, &NO_ARGS)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{}: {e}", producer.display()))?;
        let stdout = source.stdout.take().expect("piped stdout");
        let sink = self
            .command(program, args)
            .stdin(stdout)
            .stdout(std::io::stderr())
            .status()
            .map_err(|e| format!("{program}: {e}"));
        let source = source
            .wait()
            .map_err(|e| format!("{}: {e}", producer.display()))?;
        let sink = sink?;
        if !source.success() {
            return Err(format!("{} failed ({source})", producer.display()));
        }
        if !sink.success() {
            return Err(format!("{program} failed ({sink})"));
        }
        Ok(())
    }
}

const NO_ARGS: [&str; 0] = [];

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
