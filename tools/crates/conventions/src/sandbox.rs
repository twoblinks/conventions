//! Let Claude Code's Bash sandbox run jj: its paths in
//! `.claude/settings.local.json`.
//!
//! jj takes locks and writes operations in the repository's `.jj` of the
//! default workspace. From a secondary jj workspace or a git worktree of a
//! colocated repository, that directory is outside the project and the
//! sandbox denies the writes. The settings get it as `allowWrite`, with an
//! absolute path: relative sandbox paths resolve against the project root,
//! which differs per workspace.
//!
//! jj's config files in `.jj` go to `denyWrite`: jj moves a
//! `repo/config.toml` or `workspace-config.toml` it finds there into its
//! config directory and applies it, and config can name commands that an
//! unsandboxed jj runs later (the reason Claude Code protects `.git/config`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::sync::Excludes;

pub(crate) const SETTINGS: &str = ".claude/settings.local.json";

/// What `run` did.
#[derive(Debug, PartialEq)]
pub(crate) enum Outcome {
    /// Not in a jj repository, or a git worktree of one.
    NoJj,
    Unchanged,
    Written,
    /// The settings needed a change, but writing them was denied, e.g. by
    /// the sandbox itself.
    Denied,
}

/// Adds the jj paths of the repository around `dir` to the settings of its
/// workspace.
pub(crate) fn run(dir: &Path) -> io::Result<Outcome> {
    let Some(root) = workspace_root(&dir.canonicalize()?) else {
        return Ok(Outcome::NoJj);
    };
    let Some(paths) = JjPaths::find(&root)? else {
        return Ok(Outcome::NoJj);
    };
    let path = root.join(SETTINGS);
    let text = match fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let mut settings = match &text {
        Some(text) => serde_json::from_str(text)
            .map_err(|e| io::Error::other(format!("{}: {e}", path.display())))?,
        None => json!({}),
    };
    if !merge(&mut settings, &paths)
        .map_err(|()| io::Error::other(format!("{}: unexpected structure", path.display())))?
    {
        return Ok(Outcome::Unchanged);
    }

    // Ignore before creating, so jj never snapshots the file. Failing here
    // (a sandbox denying `.git`) is no reason not to write the settings.
    if let Some(git_dir) = &paths.git_dir
        && let Ok(mut excludes) = Excludes::load(git_dir.join("info").join("exclude"))
    {
        excludes.add(&format!("/{SETTINGS}"));
        let _ = excludes.save();
    }
    let new = serde_json::to_string_pretty(&settings).map_err(io::Error::other)? + "\n";
    let written = fs::create_dir_all(path.parent().expect("settings path has a parent"))
        .and_then(|()| fs::write(&path, new));
    match written {
        Ok(()) => Ok(Outcome::Written),
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Ok(Outcome::Denied),
        Err(e) => Err(e),
    }
}

/// The closest directory at or above `dir` with a `.jj` or `.git`.
fn workspace_root(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .find(|d| d.join(".jj").exists() || d.join(".git").exists())
        .map(Path::to_path_buf)
}

#[derive(Debug, PartialEq)]
struct JjPaths {
    /// `.jj` of the default workspace.
    allow: PathBuf,
    deny: Vec<PathBuf>,
    /// The shared git directory, when colocated.
    git_dir: Option<PathBuf>,
}

impl JjPaths {
    fn find(root: &Path) -> io::Result<Option<JjPaths>> {
        let own_jj = root.join(".jj");
        let mut git_dir = git_common_dir(root);
        let repo = if own_jj.join("repo").exists() {
            repo_dir(&own_jj)?
        } else if let Some(main) = git_dir.as_deref().and_then(Path::parent) {
            // A git worktree inside a jj repository's default workspace:
            // jj finds that workspace's `.jj` by walking up.
            let jj = main.join(".jj");
            if !jj.join("repo").exists() {
                return Ok(None);
            }
            repo_dir(&jj)?
        } else {
            return Ok(None);
        };
        let main_jj = repo
            .parent()
            .ok_or_else(|| io::Error::other("jj repository directory has no parent"))?
            .to_path_buf();
        let mut deny = vec![
            repo.join("config.toml"),
            main_jj.join("workspace-config.toml"),
        ];
        if own_jj.is_dir() && own_jj.canonicalize()? != main_jj {
            deny.push(own_jj.join("workspace-config.toml"));
        }
        if git_dir.is_none() {
            let colocated = main_jj.with_file_name(".git");
            git_dir = colocated.is_dir().then_some(colocated);
        }
        Ok(Some(JjPaths {
            allow: main_jj,
            deny,
            git_dir,
        }))
    }
}

/// `repo` in a `.jj` directory. In a secondary workspace it is a file with
/// the path of the default workspace's, relative to `.jj`.
fn repo_dir(jj: &Path) -> io::Result<PathBuf> {
    let repo = jj.join("repo");
    if repo.is_file() {
        let target = fs::read_to_string(&repo)?;
        jj.join(target.trim()).canonicalize()
    } else {
        repo.canonicalize()
    }
}

/// The git directory shared by all worktrees: `.git`, or for a git worktree
/// (`.git` is a file) the one its `gitdir:` line and `commondir` name.
/// Without running git: it is not always on PATH, and this runs often.
fn git_common_dir(root: &Path) -> Option<PathBuf> {
    let dot_git = root.join(".git");
    if dot_git.is_dir() {
        return dot_git.canonicalize().ok();
    }
    let text = fs::read_to_string(dot_git).ok()?;
    let git_dir = root.join(text.strip_prefix("gitdir:")?.trim());
    let common = fs::read_to_string(git_dir.join("commondir")).ok()?;
    git_dir.join(common.trim()).canonicalize().ok()
}

/// Adds the paths to `sandbox.filesystem`, keeping everything else.
/// Returns whether anything changed.
fn merge(settings: &mut Value, paths: &JjPaths) -> Result<bool, ()> {
    let filesystem = settings
        .as_object_mut()
        .ok_or(())?
        .entry("sandbox")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or(())?
        .entry("filesystem")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or(())?;
    let mut changed = false;
    let mut add = |key: &str, path: &Path| -> Result<(), ()> {
        let list = filesystem
            .entry(key)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or(())?;
        let path = path.to_str().ok_or(())?;
        if !list.iter().any(|p| p == path) {
            list.push(json!(path));
            changed = true;
        }
        Ok(())
    };
    add("allowWrite", &paths.allow)?;
    for deny in &paths.deny {
        add("denyWrite", deny)?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::tests::run as cmd;

    fn settings(root: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(root.join(SETTINGS)).unwrap()).unwrap()
    }

    fn strings(value: &Value) -> Vec<&str> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect()
    }

    fn jj_repo(dir: &Path) -> PathBuf {
        let main = dir.join("main");
        fs::create_dir(&main).unwrap();
        cmd(&main, "jj", &["git", "init", "--colocate"]);
        main.canonicalize().unwrap()
    }

    #[test]
    fn default_workspace() {
        let tmp = tempfile::tempdir().unwrap();
        let main = jj_repo(tmp.path());
        assert_eq!(run(&main).unwrap(), Outcome::Written);
        let fs = &settings(&main)["sandbox"]["filesystem"];
        assert_eq!(
            strings(&fs["allowWrite"]),
            [main.join(".jj").to_str().unwrap()]
        );
        assert_eq!(
            strings(&fs["denyWrite"]),
            [
                main.join(".jj/repo/config.toml").to_str().unwrap(),
                main.join(".jj/workspace-config.toml").to_str().unwrap(),
            ]
        );
        assert_eq!(run(&main).unwrap(), Outcome::Unchanged);
        // Ignored: jj sees no change.
        let status = cmd(&main, "jj", &["status", "--color=never"]);
        assert!(
            status.contains("The working copy has no changes"),
            "{status}"
        );
    }

    #[test]
    fn secondary_jj_workspace() {
        let tmp = tempfile::tempdir().unwrap();
        let main = jj_repo(tmp.path());
        cmd(&main, "jj", &["workspace", "add", "../second"]);
        let second = tmp.path().join("second").canonicalize().unwrap();
        fs::create_dir(second.join("sub")).unwrap();

        assert_eq!(run(&second.join("sub")).unwrap(), Outcome::Written);
        assert!(!main.join(SETTINGS).exists());
        let fs = &settings(&second)["sandbox"]["filesystem"];
        assert_eq!(
            strings(&fs["allowWrite"]),
            [main.join(".jj").to_str().unwrap()]
        );
        let deny = strings(&fs["denyWrite"]);
        assert!(deny.contains(&main.join(".jj/repo/config.toml").to_str().unwrap()));
        assert!(deny.contains(&second.join(".jj/workspace-config.toml").to_str().unwrap()));
        let status = cmd(&second, "jj", &["status", "--color=never"]);
        assert!(
            status.contains("The working copy has no changes"),
            "{status}"
        );
    }

    #[test]
    fn git_worktree_of_colocated_repo() {
        let tmp = tempfile::tempdir().unwrap();
        let main = jj_repo(tmp.path());
        cmd(&main, "jj", &["commit", "-m", "init"]);
        cmd(
            &main,
            "git",
            &["worktree", "add", "-q", ".worktrees/foo", "HEAD"],
        );
        let wt = main.join(".worktrees/foo");

        assert_eq!(run(&wt).unwrap(), Outcome::Written);
        assert_eq!(cmd(&wt, "git", &["status", "--porcelain"]), "");
        let fs = &settings(&wt)["sandbox"]["filesystem"];
        assert_eq!(
            strings(&fs["allowWrite"]),
            [main.join(".jj").to_str().unwrap()]
        );
    }

    #[test]
    fn without_jj_nothing_happens() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(run(tmp.path()).unwrap(), Outcome::NoJj);
        cmd(tmp.path(), "git", &["init", "-q"]);
        assert_eq!(run(tmp.path()).unwrap(), Outcome::NoJj);
        assert!(!tmp.path().join(".claude").exists());
    }

    #[test]
    fn keeps_other_settings() {
        let tmp = tempfile::tempdir().unwrap();
        let main = jj_repo(tmp.path());
        let jj = main.join(".jj");
        fs::create_dir_all(main.join(".claude")).unwrap();
        let before = json!({
            "permissions": { "allow": ["Bash(ls)"] },
            "sandbox": {
                "enabled": true,
                "filesystem": { "allowWrite": ["~/.kube", jj.to_str().unwrap()] }
            }
        });
        fs::write(main.join(SETTINGS), before.to_string()).unwrap();
        assert_eq!(run(&main).unwrap(), Outcome::Written);
        let after = settings(&main);
        assert_eq!(after["permissions"], before["permissions"]);
        assert_eq!(after["sandbox"]["enabled"], true);
        assert_eq!(
            strings(&after["sandbox"]["filesystem"]["allowWrite"]),
            ["~/.kube", jj.to_str().unwrap()]
        );
        assert_eq!(
            after["sandbox"]["filesystem"]["denyWrite"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn invalid_settings_are_an_error_and_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let main = jj_repo(tmp.path());
        fs::create_dir_all(main.join(".claude")).unwrap();
        for text in [
            "{ not json",
            "[]",
            r#"{"sandbox": {"filesystem": {"allowWrite": "x"}}}"#,
        ] {
            fs::write(main.join(SETTINGS), text).unwrap();
            assert!(run(&main).is_err(), "{text}");
            assert_eq!(fs::read_to_string(main.join(SETTINGS)).unwrap(), text);
        }
    }

    #[test]
    fn denied_write_is_reported() {
        use std::os::unix::fs::PermissionsExt as _;
        let tmp = tempfile::tempdir().unwrap();
        let main = jj_repo(tmp.path());
        let dir = main.join(".claude");
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let outcome = run(&main);
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(outcome.unwrap(), Outcome::Denied);
    }
}
