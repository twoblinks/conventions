//! Running `jj`, `git`, `gh` and `cargo` in the workspace.

use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Where and how to run `jj`, `git`, `gh` and `cargo`. Tests set the environment.
#[derive(Debug)]
pub(crate) struct Tools {
    pub(crate) dir: PathBuf,
    pub(crate) env: Vec<(OsString, OsString)>,
    pub(crate) gh: OsString,
}

impl Tools {
    pub(crate) fn new() -> Tools {
        let root = std::env::var_os("JJ_WORKSPACE_ROOT").map(PathBuf::from);
        Tools {
            dir: workspace_dir(Path::new("."), root.as_deref()),
            env: Vec::new(),
            gh: "gh".into(),
        }
    }

    fn command(&self, program: impl Into<OsString>, args: &[&str]) -> Command {
        let mut command = Command::new(program.into());
        command
            .args(args)
            .current_dir(&self.dir)
            .envs(self.env.iter().map(|(k, v)| (k, v)));
        command
    }

    /// `jj` with its output captured: for queries.
    pub(crate) fn jj(&self, args: &[&str]) -> Result<String, String> {
        capture(self.command("jj", args), "jj", args)
    }

    /// `jj` with its output shown on stderr: for changes. Prints the command
    /// first. Stdout stays free for what jjx prints, e.g. `jjx wt`'s path.
    pub(crate) fn jj_run(&self, args: &[&str]) -> Result<(), String> {
        eprintln!("jjx: jj {}", args.join(" "));
        let status = self
            .command("jj", args)
            .stdin(Stdio::null())
            .stdout(std::io::stderr())
            .status()
            .map_err(|e| format!("jj: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("jj {} failed ({status})", args.join(" ")))
        }
    }

    /// `jj` like `jj_run`, with its stderr also captured: shown line by
    /// line as it comes and returned, with whether jj succeeded.
    pub(crate) fn jj_run_tee(&self, args: &[&str]) -> Result<(bool, String), String> {
        eprintln!("jjx: jj {}", args.join(" "));
        let mut child = self
            .command("jj", args)
            .stdin(Stdio::null())
            .stdout(std::io::stderr())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("jj: {e}"))?;
        let mut report = String::new();
        if let Some(stderr) = child.stderr.take() {
            // To the end, also past bytes that are not UTF-8: jj would block
            // on a full pipe.
            let mut stderr = BufReader::new(stderr);
            let mut line = Vec::new();
            while stderr.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                let text = String::from_utf8_lossy(&line);
                eprint!("{text}");
                report.push_str(&text);
                line.clear();
            }
        }
        let status = child.wait().map_err(|e| format!("jj: {e}"))?;
        Ok((status.success(), report))
    }

    /// `jj` with its stderr captured, for what jj reports there.
    pub(crate) fn jj_stderr(&self, args: &[&str]) -> Result<String, String> {
        let output = self
            .command("jj", args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("jj: {e}"))?;
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        if output.status.success() {
            Ok(stderr)
        } else {
            Err(format!("jj {} failed: {}", args.join(" "), stderr.trim()))
        }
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

    /// `gh` with its output captured.
    pub(crate) fn gh(&self, args: &[&str]) -> Result<String, String> {
        capture(self.command(&self.gh, args), "gh", args)
    }

    /// `git` in `dir` with its output captured, as bytes: paths need not be
    /// UTF-8.
    pub(crate) fn git(&self, dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
        let mut command = self.command("git", args);
        command.current_dir(dir);
        capture_bytes(command, "git", args)
    }

    /// `cargo` in `dir`, where it looks for its configuration, with its
    /// output captured. rustup does not install the toolchain that a
    /// rust-toolchain.toml there names.
    pub(crate) fn cargo(&self, dir: &Path, args: &[&str]) -> Result<String, String> {
        let mut command = self.command("cargo", args);
        command.current_dir(dir).env("RUSTUP_AUTO_INSTALL", "0");
        capture(command, "cargo", args)
    }
}

/// Where to run the tools: `current`, unless `jj util exec` named another
/// workspace's `root` (`jj -R`) than the one `current` is in. Then `root`,
/// since the commands below the alias would otherwise act on the workspace
/// of `current`. A workspace may lie inside another (`.claude/worktrees`), so the
/// one of `current` is its nearest directory with a `.jj`.
fn workspace_dir(current: &Path, root: Option<&Path>) -> PathBuf {
    let Some(root) = root else {
        return current.to_path_buf();
    };
    match (std::fs::canonicalize(current), std::fs::canonicalize(root)) {
        (Ok(current), Ok(canonical_root))
            if current.ancestors().find(|dir| dir.join(".jj").is_dir())
                == Some(canonical_root.as_path()) =>
        {
            current
        }
        _ => root.to_path_buf(),
    }
}

fn capture(command: Command, program: &str, args: &[&str]) -> Result<String, String> {
    let output = capture_bytes(command, program, args)?;
    String::from_utf8(output).map_err(|e| format!("{program}: {e}"))
}

fn capture_bytes(mut command: Command, program: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(format!(
            "{program} {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_dir_follows_jj_r() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("ws");
        let sub = root.join("sub");
        // A workspace inside the other one, as in `.claude/worktrees`.
        let nested = root.join(".claude/worktrees/feat");
        let other = temp.path().join("other");
        for dir in [&root, &nested] {
            std::fs::create_dir_all(dir.join(".jj")).unwrap();
        }
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&other).unwrap();

        // No `jj util exec`: where jjx runs.
        assert_eq!(workspace_dir(&other, None), other);
        // In the workspace, also in a subdirectory: stays there, for `jj wt`.
        assert_eq!(
            workspace_dir(&sub, Some(&root)),
            sub.canonicalize().unwrap()
        );
        assert_eq!(
            workspace_dir(&root, Some(&root)),
            root.canonicalize().unwrap()
        );
        assert_eq!(
            workspace_dir(&nested, Some(&nested)),
            nested.canonicalize().unwrap()
        );
        // `jj -R ws` from elsewhere, also from a workspace inside it: the
        // named workspace.
        assert_eq!(workspace_dir(&other, Some(&root)), root);
        assert_eq!(workspace_dir(&nested, Some(&root)), root);
        assert_eq!(workspace_dir(&root, Some(&nested)), nested);
    }
}
