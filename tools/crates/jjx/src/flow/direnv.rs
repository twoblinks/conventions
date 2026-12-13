//! `jjx wt`: allow the `.envrc` files of a new workspace whose content
//! direnv already allows in the default workspace.

use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::run::Tools;

/// What `allow_same` did, as paths relative to the workspace's root.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Allowed {
    pub(crate) allowed: Vec<String>,
    /// Different from the default workspace's, not allowed there, a
    /// symlink, denied in the workspace, or `direnv allow` failed.
    pub(crate) left: Vec<String>,
}

/// direnv's allow states (`direnv status --json`).
const ALLOWED: i64 = 0;
const DENIED: i64 = 2;

/// Runs `direnv allow` (program `direnv`) for each `.envrc` that workspace
/// `root` tracks, that direnv neither allows nor denies there yet, and that
/// has the same bytes as the file at the same path in the default workspace
/// `main`, where direnv allows it. direnv trusts an `.envrc` by its path and
/// content, so this allows only content the person has allowed. Like
/// direnv, it does not check the files an `.envrc` loads. Nothing without
/// direnv. On an existing workspace it costs a `direnv status` per
/// `.envrc` and allows only what is still undecided.
///
/// A process that writes the workspace while this runs could swap a file
/// between the comparison and `direnv allow` and back: the check after the
/// allow narrows that window to milliseconds, it does not close it.
pub(crate) fn allow_same(tools: &Tools, direnv: &OsStr, main: &Path, root: &Path) -> Allowed {
    let mut result = Allowed::default();
    if !direnv_cmd(tools, direnv, root)
        .arg("version")
        .status()
        .is_ok_and(|s| s.success())
    {
        return result;
    }
    let in_root = Tools {
        dir: root.to_path_buf(),
        env: tools.env.clone(),
        gh: tools.gh.clone(),
    };
    let listed = match in_root.jj(&[
        "--ignore-working-copy",
        "file",
        "list",
        "-T",
        "path ++ \"\\n\"",
        "root-glob:\"**/.envrc\"",
    ]) {
        Ok(listed) => listed,
        Err(e) => {
            eprintln!("jjx: no `.envrc` allowed, listing them failed: {e}");
            return result;
        }
    };
    for rel in listed.lines().filter(|l| !l.is_empty()) {
        let (new, old) = (root.join(rel), main.join(rel));
        // A symlink could point elsewhere by the time direnv reads it.
        if fs::symlink_metadata(&new).is_ok_and(|m| m.file_type().is_symlink()) {
            result.left.push(rel.to_string());
            continue;
        }
        let state = state(tools, direnv, &new);
        if state == Some(ALLOWED) {
            continue;
        }
        let content = fs::read(&new).ok();
        let allow = || {
            state.is_some_and(|s| s != DENIED)
                && content.is_some()
                && content == fs::read(&old).ok()
                && state_is(tools, direnv, &old, ALLOWED)
                && run(tools, direnv, root, "allow", &new)
                && unchanged(tools, direnv, root, &new, content.as_deref())
        };
        if allow() {
            result.allowed.push(rel.to_string());
        } else {
            result.left.push(rel.to_string());
        }
    }
    result
}

/// Whether `envrc` still has `content` after `direnv allow`; denies it when
/// it changed in between.
fn unchanged(
    tools: &Tools,
    direnv: &OsStr,
    root: &Path,
    envrc: &Path,
    content: Option<&[u8]>,
) -> bool {
    let same = fs::read(envrc).ok().as_deref() == content;
    if !same {
        run(tools, direnv, root, "deny", envrc);
    }
    same
}

fn state_is(tools: &Tools, direnv: &OsStr, envrc: &Path, want: i64) -> bool {
    state(tools, direnv, envrc) == Some(want)
}

/// direnv's allow state of `envrc`: `None` when direnv does not run, `-1`
/// when direnv finds another file there.
fn state(tools: &Tools, direnv: &OsStr, envrc: &Path) -> Option<i64> {
    let dir = envrc.parent()?;
    let output = direnv_cmd(tools, direnv, dir)
        .args(["status", "--json"])
        .stdout(Stdio::piped())
        .output()
        .ok()?;
    let status: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
    let found = &status["state"]["foundRC"];
    let path = found["path"].as_str().map(Path::new);
    let same_file = path.and_then(|p| fs::canonicalize(p).ok()) == fs::canonicalize(envrc).ok();
    Some(match found["allowed"].as_i64() {
        Some(state) if output.status.success() && same_file => state,
        _ => -1,
    })
}

fn run(tools: &Tools, direnv: &OsStr, dir: &Path, command: &str, envrc: &Path) -> bool {
    direnv_cmd(tools, direnv, dir)
        .arg(command)
        .arg(envrc)
        .status()
        .is_ok_and(|s| s.success())
}

fn direnv_cmd(tools: &Tools, direnv: &OsStr, dir: &Path) -> Command {
    let mut command = Command::new(direnv);
    command
        .current_dir(dir)
        .envs(tools.env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}
