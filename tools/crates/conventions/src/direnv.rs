//! The project's direnv environment for Claude Code's shell.
//!
//! A `SessionStart` hook may append `export` lines to the file named by
//! `CLAUDE_ENV_FILE`; Claude Code sources it before each Bash command. This
//! writes what `direnv export bash` prints into a marked block of that file,
//! so that commands run in the dev shell. Only when the user allowed the
//! `.envrc`: this never runs `direnv allow`.
//!
//! The hook runs on every session start, also after each compaction, with
//! the same file: the block replaces the previous one. Appended copies made
//! the file grow until every Bash command failed with E2BIG.

use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

/// What `export` did.
#[derive(Debug, PartialEq)]
pub(crate) enum Outcome {
    /// direnv is not installed, or there is no `.envrc`.
    NoEnvrc,
    /// The `.envrc` is not allowed (or denied).
    NotAllowed,
    /// Wrote the environment (or kept the file, when it is loaded already).
    Exported,
}

/// Writes the direnv environment of `dir` into `env_file`, running `direnv`
/// (the program).
pub(crate) fn export(direnv: &Path, dir: &Path, env_file: &Path) -> io::Result<Outcome> {
    let status = match Command::new(direnv)
        .args(["status", "--json"])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    {
        Ok(output) if output.status.success() => output.stdout,
        Ok(_) => return Err(io::Error::other("direnv status failed")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Outcome::NoEnvrc),
        Err(e) => return Err(e),
    };
    let status: Value = serde_json::from_slice(&status).map_err(io::Error::other)?;
    let found = &status["state"]["foundRC"];
    if found.is_null() {
        return Ok(Outcome::NoEnvrc);
    }
    // direnv's allow status: 0 allowed, 1 not allowed, 2 denied.
    if found["allowed"] != 0 {
        return Ok(Outcome::NotAllowed);
    }

    // Loading may build the dev shell; its messages go to stderr.
    let output = Command::new(direnv)
        .args(["export", "bash"])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other("direnv export failed"));
    }
    if !output.stdout.is_empty() {
        let old = match fs::read(env_file) {
            Ok(old) => old,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e),
        };
        let new = with_block(&old, &output.stdout);
        // Claude Code may source the file while this writes it: write a
        // temporary file next to it and rename it over the old one. Claude
        // Code sources only `*-hook-<n>.sh` there, so never this one.
        let tmp = env_file.with_extension(format!("conventions-tmp-{}", std::process::id()));
        fs::write(&tmp, new)?;
        fs::rename(&tmp, env_file)?;
    }
    Ok(Outcome::Exported)
}

const BEGIN: &str = "# conventions:direnv begin";
const END: &str = "# conventions:direnv end";

/// `old` without its direnv block, with `export` as the new block at the end.
/// Also drops the unmarked copies that older versions appended: a line with
/// `DIRENV_DIFF=` is one, since `direnv export bash` prints one line.
/// Works on bytes, so other lines stay as they are even when not UTF-8.
fn with_block(old: &[u8], export: &[u8]) -> Vec<u8> {
    let mut new = Vec::new();
    let mut in_block = false;
    // The last element is what follows the last line break: empty, or a line
    // without one.
    for line in old.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line == BEGIN.as_bytes() {
            in_block = true;
        } else if line == END.as_bytes() {
            in_block = false;
        } else if !in_block && !line.is_empty() && !contains(line, b"DIRENV_DIFF=") {
            new.extend_from_slice(line);
            new.push(b'\n');
        }
    }
    new.extend_from_slice(BEGIN.as_bytes());
    new.push(b'\n');
    new.extend_from_slice(export);
    if !export.ends_with(b"\n") {
        new.push(b'\n');
    }
    new.extend_from_slice(END.as_bytes());
    new.push(b'\n');
    new
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::PathBuf;

    /// Runs `f` again while it fails with "Text file busy". The tests write
    /// the stand-in `direnv` script and then run it, while other tests spawn
    /// processes in parallel: a child forked during the write keeps the
    /// script open for writing until it execs, and running the script in
    /// that moment fails with ETXTBSY.
    fn busy_retry<T>(mut f: impl FnMut() -> io::Result<T>) -> io::Result<T> {
        for _ in 0..50 {
            match f() {
                Err(e) if e.kind() == io::ErrorKind::ExecutableFileBusy => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                result => return result,
            }
        }
        f()
    }

    /// A `direnv` wrapper with its own state and config, and none of the
    /// caller's direnv environment.
    fn direnv(dir: &Path) -> PathBuf {
        let real = which("direnv");
        let home = dir.join("direnv-home");
        fs::create_dir_all(&home).unwrap();
        let script = dir.join("direnv");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\n\
                 unset DIRENV_DIR DIRENV_FILE DIRENV_DIFF DIRENV_WATCHES\n\
                 export HOME='{h}' XDG_DATA_HOME='{h}/data' XDG_CONFIG_HOME='{h}/config'\n\
                 exec '{}' \"$@\"\n",
                real.display(),
                h = home.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    fn which(program: &str) -> PathBuf {
        std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .map(|d| d.join(program))
            .find(|p| p.is_file())
            .unwrap_or_else(|| panic!("{program} not on PATH"))
    }

    fn project(dir: &Path) -> PathBuf {
        let project = dir.join("project");
        fs::create_dir(&project).unwrap();
        fs::write(
            project.join(".envrc"),
            "export CONVENTIONS_TEST=from-envrc\n",
        )
        .unwrap();
        project
    }

    fn allow(direnv: &Path, project: &Path) {
        let status = busy_retry(|| {
            Command::new(direnv)
                .arg("allow")
                .current_dir(project)
                .status()
        })
        .unwrap();
        assert!(status.success());
    }

    #[test]
    fn exports_allowed_envrc() {
        let tmp = tempfile::tempdir().unwrap();
        let (direnv, project) = (direnv(tmp.path()), project(tmp.path()));
        allow(&direnv, &project);
        // A file Claude Code made, and one that does not exist yet.
        let missing = tmp.path().join("missing");
        busy_retry(|| export(&direnv, &project, &missing)).unwrap();
        assert!(fs::read_to_string(&missing).unwrap().starts_with(BEGIN));
        let env_file = tmp.path().join("env");
        fs::write(&env_file, "export OTHER=1\n").unwrap();

        assert_eq!(
            busy_retry(|| export(&direnv, &project, &env_file)).unwrap(),
            Outcome::Exported
        );
        let text = fs::read_to_string(&env_file).unwrap();
        assert!(text.starts_with("export OTHER=1\n"), "{text}");
        // A second session start (a compaction) replaces the block.
        busy_retry(|| export(&direnv, &project, &env_file)).unwrap();
        let again = fs::read_to_string(&env_file).unwrap();
        assert!(again.starts_with("export OTHER=1\n"), "{again}");
        assert_eq!(again.matches(BEGIN).count(), 1, "{again}");
        assert_eq!(again.matches("DIRENV_DIFF=").count(), 1, "{again}");
        // Sourcing the file, as Claude Code does, sets the variable.
        let output = Command::new("bash")
            .arg("-c")
            .arg(format!(
                ". '{}' && printf %s \"$CONVENTIONS_TEST\"",
                env_file.display()
            ))
            .env_remove("CONVENTIONS_TEST")
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout), "from-envrc");
    }

    #[test]
    fn replaces_block_and_old_copies() {
        let old = format!(
            "export OTHER=1\n\
             export A=1;export DIRENV_DIFF=x;\n\n\
             {BEGIN}\nexport B=2;export DIRENV_DIFF=y;\n{END}\n\
             export LATER=1\n"
        );
        let new = with_block(old.as_bytes(), b"export C=3;export DIRENV_DIFF=z;");
        assert_eq!(
            String::from_utf8(new).unwrap(),
            format!(
                "export OTHER=1\nexport LATER=1\n\
                 {BEGIN}\nexport C=3;export DIRENV_DIFF=z;\n{END}\n"
            )
        );
    }

    #[test]
    fn block_in_odd_files() {
        let block = format!("{BEGIN}\nexport C=3;\n{END}\n");
        // Missing file or empty.
        assert_eq!(with_block(b"", b"export C=3;"), block.as_bytes());
        // CRLF, no final line break, a line that is not UTF-8.
        let mut old = format!("{BEGIN}\r\nx\r\n{END}\r\n").into_bytes();
        old.extend_from_slice(b"export KEEP=\xff");
        let mut expected = b"export KEEP=\xff\n".to_vec();
        expected.extend_from_slice(block.as_bytes());
        assert_eq!(with_block(&old, b"export C=3;"), expected);
    }

    #[test]
    fn never_allows() {
        let tmp = tempfile::tempdir().unwrap();
        let (direnv, project) = (direnv(tmp.path()), project(tmp.path()));
        let env_file = tmp.path().join("env");
        assert_eq!(
            busy_retry(|| export(&direnv, &project, &env_file)).unwrap(),
            Outcome::NotAllowed
        );
        assert!(!env_file.exists());
        busy_retry(|| {
            Command::new(&direnv)
                .arg("deny")
                .current_dir(&project)
                .status()
        })
        .unwrap();
        assert_eq!(
            busy_retry(|| export(&direnv, &project, &env_file)).unwrap(),
            Outcome::NotAllowed
        );
    }

    #[test]
    fn without_envrc_or_direnv() {
        let tmp = tempfile::tempdir().unwrap();
        let direnv = direnv(tmp.path());
        let env_file = tmp.path().join("env");
        assert_eq!(
            busy_retry(|| export(&direnv, tmp.path(), &env_file)).unwrap(),
            Outcome::NoEnvrc
        );
        let missing = tmp.path().join("no-direnv");
        assert_eq!(
            export(&missing, tmp.path(), &env_file).unwrap(),
            Outcome::NoEnvrc
        );
        assert!(!env_file.exists());
    }
}
