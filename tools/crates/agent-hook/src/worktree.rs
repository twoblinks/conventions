//! `EnterWorktree` into a jj workspace that `jjx wt` made: allowed without
//! asking. Such a workspace is `<root>/.worktrees/<name>` or
//! `<root>/.claude/worktrees/<name>`, colocated (a `.git` file) and of the
//! same repository as `<root>` (its `.jj/repo` file points to
//! `<root>/.jj/repo`), and the session works in a workspace of the same
//! repository: `<root>` or another one of its workspaces.
//! Claude Code itself enters a directory in `.claude/worktrees/`, where
//! `jjx wt` makes them, without asking, on any revision (it loads that
//! revision's `.claude/settings.json` and hooks: accepted); so the rule
//! below matters only for workspaces left in `.worktrees/`, where `jjx wt`
//! made them before.
//! Its working copy's recorded parents are recent trunk revisions, so the
//! workspace started from recent trunk, not from any revision. Changes in
//! the working copy itself are not checked: the sandbox's write rules keep
//! `.claude/settings.json` and the like. That takes one jj call that does
//! not snapshot or import from git, with a time limit: the only program
//! the hook starts.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

/// How old the working copy's parents may be (committer date).
const MAX_AGE: Duration = Duration::from_hours(7 * 24);
/// How far a committer date may be ahead of the clock.
const MAX_SKEW: Duration = Duration::from_hours(24);
/// How long jj may take to answer; afterwards the call gets no decision.
const JJ_TIMEOUT: Duration = Duration::from_secs(3);
/// One line per parent of the working copy: whether it is on trunk, and
/// its committer date in seconds since the epoch.
const TEMPLATE: &str =
    r#"self.contained_in("::trunk()") ++ " " ++ committer.timestamp().format("%s") ++ "\n""#;

/// Why `EnterWorktree` may switch to `path` without asking, or `None` for
/// the usual permission check. `cwd` is the session's directory;
/// `parents` answers for a workspace what [`parents`] prints.
pub(crate) fn allows(
    path: &str,
    cwd: &Path,
    parents: &dyn Fn(&Path) -> Option<String>,
) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    let workspace = fs::canonicalize(cwd.join(path)).ok()?;
    let root = root_of(&workspace)?;
    let repo = fs::canonicalize(root.join(".jj/repo")).ok()?;
    if repo_of(cwd)? != repo {
        return None;
    }
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?
        .as_secs();
    recent_on_trunk(&parents(&workspace)?, now).then(|| {
        format!(
            "{} is a jj workspace of {} (`jjx wt`) on a recent trunk revision",
            workspace.display(),
            root.display()
        )
    })
}

/// `jj`'s answer for the parents of `workspace`'s working copy, one line
/// each (`TEMPLATE`), or `None` when it fails or takes too long. No
/// snapshot of the working copy, no import from git.
pub(crate) fn parents(jj: &Path, workspace: &Path) -> Option<String> {
    let mut child = Command::new(jj)
        .args([
            "--ignore-working-copy",
            "--no-pager",
            "--color",
            "never",
            "-R",
        ])
        .arg(workspace)
        .args(["log", "--no-graph", "-r", "@-", "-T", TEMPLATE])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + JJ_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut out = String::new();
    // A few bytes per parent; at most that much, should something else
    // hold the pipe open.
    child
        .stdout
        .take()?
        .take(4096)
        .read_to_string(&mut out)
        .ok()?;
    status.success().then_some(out)
}

/// Whether every line of `parents` (`TEMPLATE`) is on trunk and committed
/// within `MAX_AGE` before `now` (or `MAX_SKEW` after), with at least one
/// line.
fn recent_on_trunk(parents: &str, now: u64) -> bool {
    let mut lines = parents.lines().peekable();
    lines.peek().is_some()
        && lines.all(|line| {
            matches!(line.split_once(' '), Some(("true", secs))
            if secs.parse::<u64>().is_ok_and(|t| {
                now.saturating_sub(t) <= MAX_AGE.as_secs()
                    && t.saturating_sub(now) <= MAX_SKEW.as_secs()
            }))
        })
}

/// The jj repository (its `.jj/repo`, canonical) of the nearest workspace
/// that contains `dir`.
fn repo_of(dir: &Path) -> Option<PathBuf> {
    let dir = fs::canonicalize(dir).ok()?;
    let jj = dir
        .ancestors()
        .map(|d| d.join(".jj"))
        .find(|jj| jj.is_dir())?;
    let repo = jj.join("repo");
    if fs::symlink_metadata(&repo).ok()?.is_file() {
        let target = fs::read_to_string(&repo).ok()?;
        return fs::canonicalize(jj.join(target.trim_end_matches('\n'))).ok();
    }
    fs::canonicalize(repo).ok()
}

/// The repository whose jj workspace `workspace` (canonical) is, under
/// its `.claude/worktrees/` or `.worktrees/`.
fn root_of(workspace: &Path) -> Option<PathBuf> {
    let parent = workspace.parent()?;
    let root = match parent.file_name()?.to_str()? {
        ".worktrees" => parent.parent()?,
        "worktrees" if parent.parent()?.file_name()? == ".claude" => parent.parent()?.parent()?,
        _ => return None,
    };
    let repo = root.join(".jj/repo");
    if !fs::symlink_metadata(&repo).ok()?.is_dir() {
        return None;
    }
    let pointer = workspace.join(".jj/repo");
    if !fs::symlink_metadata(&pointer).ok()?.is_file() {
        return None;
    }
    // jj writes the path relative to the workspace's `.jj`, without a
    // newline; tolerate one.
    let target = fs::read_to_string(&pointer).ok()?;
    let target = workspace.join(".jj").join(target.trim_end_matches('\n'));
    if fs::canonicalize(target).ok()? != fs::canonicalize(&repo).ok()? {
        return None;
    }
    // Colocated: git and the tools that look for `.git` work there.
    if !fs::symlink_metadata(workspace.join(".git")).ok()?.is_file() {
        return None;
    }
    Some(root.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repository with a jj workspace `.worktrees/topic`, canonical.
    fn repo() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap().join("repo");
        fs::create_dir_all(root.join(".jj/repo")).unwrap();
        let ws = root.join(".worktrees/topic");
        fs::create_dir_all(ws.join(".jj")).unwrap();
        fs::write(ws.join(".jj/repo"), "../../../.jj/repo").unwrap();
        fs::write(ws.join(".git"), "gitdir: ../../.git/worktrees/topic\n").unwrap();
        (dir, root)
    }

    fn path(p: &Path) -> &str {
        p.to_str().unwrap()
    }

    fn now() -> u64 {
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    /// With a working copy on a trunk revision from an hour ago.
    fn allows(path: &str, cwd: &Path) -> Option<String> {
        super::allows(path, cwd, &|_| Some(format!("true {}\n", now() - 3600)))
    }

    #[test]
    fn asks_jj_about_the_workspace() {
        let (_dir, root) = repo();
        let ws = root.join(".worktrees/topic");
        let answer = |out: Option<String>| {
            let asked = std::cell::RefCell::new(None);
            let decision = super::allows(".worktrees/topic", &root, &|w| {
                *asked.borrow_mut() = Some(w.to_owned());
                out.clone()
            });
            assert_eq!(asked.into_inner().as_deref(), Some(ws.as_path()));
            decision
        };
        let recent = now() - 3600;
        assert!(answer(Some(format!("true {recent}\n"))).is_some());
        // jj failed, or the parent is old, not on trunk, or one of two isn't.
        assert_eq!(answer(None), None);
        assert_eq!(answer(Some(String::new())), None);
        assert_eq!(answer(Some(format!("true {}\n", now() - 8 * 86400))), None);
        assert_eq!(answer(Some(format!("false {recent}\n"))), None);
        assert_eq!(
            answer(Some(format!("true {recent}\nfalse {recent}\n"))),
            None
        );
        // Not asked when the path is no workspace.
        let never = |_: &Path| -> Option<String> { panic!("asked jj") };
        assert_eq!(super::allows(path(&root), &root, &never), None);
    }

    #[test]
    fn recent_trunk_parents() {
        let day = 86400;
        let now = 100 * day;
        let at = |t: u64| format!("true {t}\n");
        assert!(recent_on_trunk(&at(now), now));
        assert!(recent_on_trunk(&at(now - 7 * day), now));
        assert!(!recent_on_trunk(&at(now - 7 * day - 1), now));
        // A clock behind the committer's.
        assert!(recent_on_trunk(&at(now + 60), now));
        assert!(!recent_on_trunk(&at(now + 2 * day), now));
        assert!(recent_on_trunk(
            &format!("{}{}", at(now), at(now - day)),
            now
        ));
        for out in [
            "",
            "\n",
            "true\n",
            "true x\n",
            "false 0\n",
            "yes 1\n",
            "true -1\n",
        ] {
            assert!(!recent_on_trunk(out, now), "{out:?}");
        }
    }

    #[test]
    fn allows_a_workspace_of_the_sessions_repository() {
        let (_dir, root) = repo();
        let ws = root.join(".worktrees/topic");
        let reason = allows(path(&ws), &root).unwrap();
        assert!(reason.contains("jj workspace"), "{reason}");
        // As `jjx wt` prints it, relative, and from another workspace.
        assert!(allows(&format!("{}/", ws.display()), &root).is_some());
        assert!(allows(".worktrees/topic", &root).is_some());
        let other = root.join(".worktrees/other");
        fs::create_dir_all(other.join(".jj")).unwrap();
        fs::write(other.join(".jj/repo"), "../../../.jj/repo").unwrap();
        assert!(allows("../topic", &other.join("src")).is_none());
        fs::create_dir(other.join("src")).unwrap();
        assert!(allows("../../topic", &other.join("src")).is_some());
        // A newline after the path.
        fs::write(ws.join(".jj/repo"), "../../../.jj/repo\n").unwrap();
        assert!(allows(path(&ws), &root).is_some());
    }

    #[test]
    fn allows_a_workspace_in_claude_worktrees() {
        let (_dir, root) = repo();
        let ws = root.join(".claude/worktrees/new");
        fs::create_dir_all(ws.join(".jj")).unwrap();
        fs::write(ws.join(".jj/repo"), "../../../../.jj/repo").unwrap();
        fs::write(ws.join(".git"), "gitdir: x\n").unwrap();
        assert!(allows(path(&ws), &root).is_some());
        assert!(allows(".claude/worktrees/new", &root).is_some());
        // From one in `.worktrees`, and back.
        let old = root.join(".worktrees/topic");
        assert!(allows(path(&ws), &old).is_some());
        assert!(allows(path(&old), &ws).is_some());
        // `worktrees` elsewhere than in `.claude`.
        let elsewhere = root.join("x/worktrees/new");
        fs::create_dir_all(elsewhere.join(".jj")).unwrap();
        fs::write(elsewhere.join(".jj/repo"), "../../../../.jj/repo").unwrap();
        fs::write(elsewhere.join(".git"), "gitdir: x\n").unwrap();
        assert_eq!(allows(path(&elsewhere), &root), None);
    }

    #[test]
    fn asks_for_odd_paths_in_claude_worktrees() {
        let (dir, root) = repo();
        let repo = root.join(".jj/repo");
        let workspace = |ws: &Path| {
            fs::create_dir_all(ws.join(".jj")).unwrap();
            fs::write(ws.join(".jj/repo"), path(&repo)).unwrap();
            fs::write(ws.join(".git"), "gitdir: x\n").unwrap();
        };
        let ws = root.join(".claude/worktrees/new");
        workspace(&ws);
        assert!(allows(path(&ws), &root).is_some());
        // Out of it with `..`.
        workspace(&root.join(".claude/x"));
        assert_eq!(allows(".claude/worktrees/../x", &root), None);
        // A link there to a workspace elsewhere.
        let elsewhere = dir.path().join("elsewhere");
        workspace(&elsewhere);
        std::os::unix::fs::symlink(&elsewhere, root.join(".claude/worktrees/link")).unwrap();
        assert_eq!(allows(".claude/worktrees/link", &root), None);
        // In a workspace's own `.claude/worktrees`.
        let nested = ws.join(".claude/worktrees/y");
        workspace(&nested);
        assert_eq!(allows(path(&nested), &root), None);
        // In a subdirectory's, also of its own repository.
        let sub = root.join("sub/.claude/worktrees/w");
        workspace(&sub);
        assert_eq!(allows(path(&sub), &root), None);
        fs::create_dir_all(root.join("sub/.jj/repo")).unwrap();
        assert_eq!(allows(path(&sub), &root), None);
    }

    #[test]
    fn asks_for_anything_else() {
        let (dir, root) = repo();
        let ws = root.join(".worktrees/topic");
        let p = path(&ws);
        assert_eq!(allows("", &root), None);
        assert_eq!(allows(path(&root.join(".worktrees/missing")), &root), None);
        // The session works elsewhere: outside any repository, in another
        // repository, or in one nested in a directory with `.jj/repo`.
        assert_eq!(allows(p, dir.path()), None);
        let other = dir.path().join("other");
        fs::create_dir_all(other.join(".jj/repo")).unwrap();
        assert_eq!(allows(p, &other), None);
        let nested = root.join("nested");
        fs::create_dir_all(nested.join(".jj/repo")).unwrap();
        assert_eq!(allows(p, &nested), None);
        // In a subdirectory of the repository.
        fs::create_dir_all(root.join("src")).unwrap();
        assert!(allows(p, &root.join("src")).is_some());
        // Not directly in `.worktrees`, or the repository itself.
        fs::create_dir_all(ws.join("sub")).unwrap();
        assert_eq!(allows(path(&ws.join("sub")), &root), None);
        assert_eq!(allows(path(&root), &root), None);
        // Not colocated.
        fs::remove_file(ws.join(".git")).unwrap();
        assert_eq!(allows(p, &root), None);
        fs::create_dir(ws.join(".git")).unwrap();
        assert_eq!(allows(p, &root), None);
        fs::remove_dir(ws.join(".git")).unwrap();
        fs::write(ws.join(".git"), "gitdir: x\n").unwrap();
        assert!(allows(p, &root).is_some());
        // A workspace of another repository.
        let other = dir.path().join("other/.jj/repo");
        fs::create_dir_all(&other).unwrap();
        fs::write(ws.join(".jj/repo"), path(&other)).unwrap();
        assert_eq!(allows(p, &root), None);
        // A repository, not a workspace.
        fs::remove_file(ws.join(".jj/repo")).unwrap();
        fs::create_dir(ws.join(".jj/repo")).unwrap();
        assert_eq!(allows(p, &root), None);
    }

    #[test]
    fn resolves_symlinks() {
        let (dir, root) = repo();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(root.join(".worktrees/topic"), &link).unwrap();
        assert!(allows(path(&link), &root).is_some());
        // A link in `.worktrees` to a directory elsewhere.
        let elsewhere = dir.path().join("elsewhere");
        fs::rename(root.join(".worktrees/topic"), &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join(".worktrees/topic")).unwrap();
        assert_eq!(allows(".worktrees/topic", &root), None);
    }
}
