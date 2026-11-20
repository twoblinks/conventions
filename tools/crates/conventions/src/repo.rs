//! Finding the shared git directory and the default workspace.
//!
//! Supports plain git checkouts, git worktrees and jj workspaces (git
//! backed). Per-repository state (the conventions clone, the exclude file)
//! lives in the default workspace; other workspaces link to it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug)]
pub(crate) struct Workspace {
    /// The current workspace, i.e. the project directory.
    pub root: PathBuf,
    /// The default workspace: the one holding `.git` (or `.jj/repo`).
    pub main_root: PathBuf,
    /// The git directory shared by all workspaces.
    pub git_dir: PathBuf,
}

impl Workspace {
    /// The workspace around `dir`: `dir` itself or its nearest ancestor that
    /// is the root of a workspace, e.g. for a project in a monorepo.
    pub(crate) fn find(dir: &Path) -> io::Result<Workspace> {
        let dir = dir.canonicalize()?;
        let root = dir
            .ancestors()
            .find(|a| a.join(".git").exists() || a.join(".jj").join("repo").exists())
            .ok_or_else(|| {
                io::Error::other(format!(
                    "{} is not in a git or jj repository",
                    dir.display()
                ))
            })?;
        Workspace::discover(root)
    }

    pub(crate) fn discover(dir: &Path) -> io::Result<Workspace> {
        let root = dir.canonicalize()?;
        let dot_git = root.join(".git");
        let jj_repo = root.join(".jj").join("repo");

        if dot_git.is_dir() {
            return Ok(Workspace {
                main_root: root.clone(),
                git_dir: dot_git,
                root,
            });
        }
        if dot_git.is_file() {
            // A git worktree: `.git` points into the main repository.
            let common = git_common_dir(&root)?;
            let main_root = parent(&common)?;
            return Ok(Workspace {
                root,
                main_root,
                git_dir: common,
            });
        }
        if jj_repo.exists() {
            // In a secondary jj workspace `.jj/repo` is a file with the path
            // of the default workspace's `.jj/repo`.
            let repo_dir = if jj_repo.is_file() {
                let target = fs::read_to_string(&jj_repo)?;
                root.join(".jj").join(target.trim()).canonicalize()?
            } else {
                jj_repo
            };
            let main_root = parent(&parent(&repo_dir)?)?;
            let git_dir = jj_git_dir(&main_root, &repo_dir)?;
            return Ok(Workspace {
                root,
                main_root,
                git_dir,
            });
        }
        Err(io::Error::other(format!(
            "{} is not the root of a git or jj repository",
            root.display()
        )))
    }

    pub(crate) fn exclude_file(&self) -> PathBuf {
        self.git_dir.join("info").join("exclude")
    }
}

/// Git directory of a jj repository: `.git` when colocated, otherwise the
/// path in `store/git_target`.
fn jj_git_dir(main_root: &Path, repo_dir: &Path) -> io::Result<PathBuf> {
    let colocated = main_root.join(".git");
    if colocated.is_dir() {
        return Ok(colocated);
    }
    let store = repo_dir.join("store");
    let target = fs::read_to_string(store.join("git_target"))?;
    store.join(target.trim()).canonicalize()
}

fn git_common_dir(root: &Path) -> io::Result<PathBuf> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other("git rev-parse --git-common-dir failed"));
    }
    Ok(PathBuf::from(
        String::from_utf8_lossy(&output.stdout).trim(),
    ))
}

fn parent(path: &Path) -> io::Result<PathBuf> {
    path.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| io::Error::other(format!("{} has no parent", path.display())))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::process::Command;

    /// Runs a command in `dir` with a fixed identity and no user config.
    pub(crate) fn run(dir: &Path, program: &str, args: &[&str]) -> String {
        let home = dir.join(".test-home");
        let output = Command::new(program)
            .args(args)
            .current_dir(dir)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", &home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .env("JJ_USER", "Test")
            .env("JJ_EMAIL", "test@example.com")
            .output()
            .unwrap_or_else(|e| panic!("{program}: {e}"));
        assert!(
            output.status.success(),
            "{program} {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    #[test]
    fn plain_git() {
        let tmp = tempfile::tempdir().unwrap();
        run(tmp.path(), "git", &["init", "-q"]);
        let ws = Workspace::discover(tmp.path()).unwrap();
        assert_eq!(ws.main_root, ws.root);
        assert_eq!(ws.git_dir, ws.root.join(".git"));
    }

    #[test]
    fn git_worktree() {
        let tmp = tempfile::tempdir().unwrap();
        let main = tmp.path().join("main");
        fs::create_dir(&main).unwrap();
        run(&main, "git", &["init", "-q"]);
        run(
            &main,
            "git",
            &["commit", "-q", "--allow-empty", "-m", "init"],
        );
        run(&main, "git", &["worktree", "add", "-q", "../wt"]);
        let ws = Workspace::discover(&tmp.path().join("wt")).unwrap();
        assert_eq!(ws.main_root, main.canonicalize().unwrap());
        assert_eq!(ws.git_dir, ws.main_root.join(".git"));
    }

    #[test]
    fn jj_secondary_workspace() {
        let tmp = tempfile::tempdir().unwrap();
        let main = tmp.path().join("main");
        fs::create_dir(&main).unwrap();
        run(&main, "jj", &["git", "init", "--colocate"]);
        run(&main, "jj", &["workspace", "add", "../second"]);
        let ws = Workspace::discover(&tmp.path().join("second")).unwrap();
        assert_eq!(ws.main_root, main.canonicalize().unwrap());
        assert_eq!(ws.git_dir, ws.main_root.join(".git"));
    }

    #[test]
    fn not_a_repository() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(Workspace::discover(tmp.path()).is_err());
    }

    #[test]
    fn find_from_a_subdirectory() {
        let tmp = tempfile::tempdir().unwrap();
        run(tmp.path(), "git", &["init", "-q"]);
        let sub = tmp.path().join("project/deeper");
        fs::create_dir_all(&sub).unwrap();
        let ws = Workspace::find(&sub).unwrap();
        assert_eq!(ws.root, tmp.path().canonicalize().unwrap());
        assert_eq!(ws.git_dir, ws.root.join(".git"));
    }
}
