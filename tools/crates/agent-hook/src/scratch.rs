//! Working files in the workspace's `.scratch/`, not in shared temporary
//! directories (rule `scratch-files`).
//!
//! Every session on a machine shares `/tmp` and `$TMPDIR`, so a file with
//! a generic name there can be another session's, and nothing removes it
//! with the workspace. Only paths are checked, not what a command does
//! with them: `mktemp -d` stays open for testing behaviour outside any
//! repository.

use std::path::Path;

use crate::shell::{self, Token};

/// The directory at a workspace's root for its working files, ignored by
/// git and jj (`conventions sync` adds it to the exclude file).
pub(crate) const SCRATCH_DIR: &str = ".scratch";

/// Shared temporary directories, as absolute paths.
const TEMP_DIRS: [&str; 4] = [
    "/tmp",
    "/private/tmp",
    "/var/folders",
    "/private/var/folders",
];

/// The first word of the command that is a path in a shared temporary
/// directory, or such a path after `=` (`--body-file=/tmp/x`, `X=/tmp/x`).
/// Here-documents' bodies are text, not paths.
pub(crate) fn in_command(command: &str) -> Option<String> {
    let tokens = shell::tokens(&shell::without_heredocs(command))?;
    tokens.into_iter().find_map(|token| {
        let Token::Word(word) = token else {
            return None;
        };
        let value = word.split_once('=').map(|(_, v)| v);
        [Some(word.as_str()), value]
            .into_iter()
            .flatten()
            .find(|w| is_shared_temp(w))
            .map(str::to_owned)
    })
}

/// Whether the path is in a shared temporary directory, literally or
/// through `$TMPDIR`. Claude Code's own files there, such as background
/// tasks' output (`/tmp/claude-<uid>/.../tasks/`), are not.
pub(crate) fn is_shared_temp(path: &str) -> bool {
    if through_tmpdir(path) {
        return true;
    }
    let env = std::env::var("TMPDIR").ok();
    let env = env.as_deref().map(|d| d.trim_end_matches('/'));
    let mut dirs = TEMP_DIRS
        .into_iter()
        .chain(env.filter(|d| d.starts_with('/')));
    let Some(rest) = dirs.find_map(|d| below(path, d)) else {
        return false;
    };
    let claude_task = rest.starts_with("claude-") && rest.split('/').any(|c| c == "tasks");
    !claude_task
}

/// The path below `dir`, "" for `dir` itself.
fn below<'a>(path: &'a str, dir: &str) -> Option<&'a str> {
    let rest = path.strip_prefix(dir)?;
    if rest.is_empty() {
        return Some(rest);
    }
    rest.strip_prefix('/')
}

/// `$TMPDIR`, `$TMPDIR/x`, `${TMPDIR}/x`, `${TMPDIR:-/tmp}/x`.
fn through_tmpdir(path: &str) -> bool {
    if let Some(rest) = path.strip_prefix("${TMPDIR") {
        return rest.starts_with(['}', ':']);
    }
    path.strip_prefix("$TMPDIR")
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
}

/// What to do instead, with the scratch directory of the workspace that
/// `cwd` is in.
pub(crate) fn usage(path: &str, cwd: &Path) -> String {
    let dir = match workspace_root(cwd) {
        Some(root) => format!("`{}/`", root.join(SCRATCH_DIR).display()),
        None => format!("`{SCRATCH_DIR}/` at the root of your workspace"),
    };
    format!(
        "`{path}` is in a temporary directory that every session on this machine \
         shares: another session may use the same name, and nothing removes the \
         file with your workspace. Write working files (pull request bodies, \
         commit messages, generated output, notes) to {dir} instead, under a \
         distinctive name such as `pr-<topic>.md`, and pass that path on \
         (`--body-file`, `-F`); in Bash, `mkdir -p` it first. git and jj ignore \
         it, and it goes with the workspace. This includes the scratchpad \
         directory Claude Code names. An experiment that needs a repository of \
         its own goes in `.scratch/<name>/`: run `git init` there first, so that \
         git, jj and Nix do not use the workspace's repository. Only to test \
         behaviour outside any repository, use `mktemp -d`. Rule \
         `scratch-files`."
    )
}

/// The root of the git checkout, git worktree or jj workspace `dir` is in.
fn workspace_root(dir: &Path) -> Option<&Path> {
    if !dir.is_absolute() {
        return None;
    }
    dir.ancestors()
        .find(|d| d.join(".jj").exists() || d.join(".git").exists())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn shared_temp_paths() {
        for p in [
            "/tmp",
            "/tmp/pr.md",
            "/private/tmp/x/y",
            "/var/folders/ab/T/pr.md",
            "$TMPDIR",
            "$TMPDIR/pr.md",
            "${TMPDIR}/pr.md",
            "${TMPDIR:-/tmp}/pr.md",
            "/private/tmp/claude-501/-Users-p-project/0a1b/scratchpad/pr.md",
            "/tmp/claude-501/pr.md",
        ] {
            assert!(is_shared_temp(p), "not temp: {p}");
        }
        for p in [
            "",
            "/tmpfoo",
            "/w/.scratch/pr.md",
            "tmp/x",
            "$TMPDIRS/x",
            "/private/tmp/claude-501/-Users-p-project/0a1b/tasks/b1.output",
        ] {
            assert!(!is_shared_temp(p), "temp: {p}");
        }
    }

    #[test]
    fn paths_in_commands() {
        let found = |c: &str| in_command(c);
        assert_eq!(
            found("gh pr create --body-file /tmp/pr.md").as_deref(),
            Some("/tmp/pr.md")
        );
        assert_eq!(
            found("gh pr edit --body-file=/tmp/pr.md").as_deref(),
            Some("/tmp/pr.md")
        );
        assert_eq!(
            found("cargo test 2>&1 >\"$TMPDIR/out\"").as_deref(),
            Some("$TMPDIR/out")
        );
        assert_eq!(found("cd /tmp && ls").as_deref(), Some("/tmp"));
        assert_eq!(found("ls\ncat ${TMPDIR}/x").as_deref(), Some("${TMPDIR}/x"));
        for c in [
            "gh pr create --body-file .scratch/pr.md",
            "jj describe -m 'Use .scratch/ instead of /tmp/x'",
            "cat > .scratch/pr.md <<'EOF'\nnot /tmp/x\nEOF",
            "d=$(mktemp -d) && git init -q \"$d\"",
            "echo 'unterminated /tmp/x",
        ] {
            assert_eq!(found(c), None, "{c}");
        }
    }

    #[test]
    fn usage_names_the_workspace_scratch_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("ws");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join(".git"), "gitdir: x").unwrap();
        let text = usage("/tmp/pr.md", &root.join("sub"));
        let dir = format!("`{}/.scratch/`", root.display());
        assert!(text.contains(&dir), "{text}");
        assert!(text.contains("`/tmp/pr.md`"), "{text}");

        let text = usage("/tmp/pr.md", Path::new(""));
        assert!(
            text.contains("`.scratch/` at the root of your workspace"),
            "{text}"
        );
    }
}
