//! `jj tidy --auto`: the cleanup that asks nothing, for a timer. It takes
//! only what no one has used for a while and what is provably on trunk or
//! empty, and never rewrites a change that stays.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::workspaces::{self, DIR, OLD_DIR, Workspace};
use super::{LOCAL, lines, log, none, quote};
use crate::run::Tools;

/// Directories that may go with an idle workspace when jj tracks nothing in
/// them: caches and what tools generate in each checkout, and `.scratch`,
/// the workspace's own working files. So may any directory with a
/// CACHEDIR.TAG, such as cargo's `target`.
const DISPOSABLE: &[&str] = &[
    ".direnv",
    ".mypy_cache",
    ".nixos-test-driver",
    ".pytest_cache",
    ".ruff_cache",
    SCRATCH,
    ".svelte-kit",
    ".venv",
    "__pycache__",
    "node_modules",
];
const SCRATCH: &str = ".scratch";
/// What Claude Code and the conventions write in each checkout.
const GENERATED: &str = ".claude/settings.local.json";

/// How long something must have been unused.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Idle {
    pub(super) hours: u64,
    /// The start of that time, for files and operations.
    pub(super) since: SystemTime,
}

impl Idle {
    pub(crate) fn days(days: u32) -> Result<Idle, String> {
        let hours = u64::from(days) * 24;
        let since = SystemTime::now()
            .checked_sub(Duration::from_hours(hours))
            .ok_or("the idle time is too long")?;
        Ok(Idle { hours, since })
    }

    /// The commits last rewritten before that time, as a revset.
    fn commits(self) -> String {
        format!(r#"committer_date(before:"{} hours ago")"#, self.hours)
    }
}

/// Remove the workspaces unused for `idle` that hold nothing unmerged, then
/// abandon the changes older than that which are on trunk or empty, when
/// nothing that stays builds on them. Says what it keeps of the idle
/// workspaces and why.
pub(super) fn clean(tools: &Tools, dry_run: bool, idle: Idle) -> Result<(), String> {
    let candidates = idle_workspaces(tools, idle)?;
    // Edits that jj has not seen do not count here: a workspace with any
    // is not idle, or `remove` finds them.
    let merged = super::merged(tools)?;
    super::forget_merged_conflicts(tools, merged.as_deref(), dry_run)?;
    let (removed, result) = remove(tools, candidates, merged.as_deref(), dry_run, idle);
    abandon(tools, merged.as_deref(), &removed, dry_run, idle)?;
    result
}

/// The workspaces of `jj wt` other than the current one that no one used
/// for `idle`: jj recorded no operation from them and no change to their
/// working-copy commit, no file in them was written, and no process is in
/// them. An operation from another workspace does not count as use.
fn idle_workspaces(tools: &Tools, idle: Idle) -> Result<Vec<Workspace>, String> {
    let main = workspaces::main_root(tools)?;
    let current = workspaces::root_of(tools, &["workspace", "root"])?;
    let operations = last_operations(tools)?;
    let mut found = Vec::new();
    for name in workspaces::names(tools)? {
        if name == "default" {
            continue;
        }
        let path = workspaces::root_of(tools, &["workspace", "root", "--name", &name]);
        let Ok(path) = path else {
            eprintln!("jjx: keeping workspace {name}: jj does not know its directory");
            continue;
        };
        if path == current || path == main {
            continue;
        }
        let Some(dir) = [DIR, OLD_DIR]
            .iter()
            .map(|dir| main.join(dir))
            .find(|dir| path.starts_with(dir))
        else {
            // Someone put it elsewhere on purpose.
            continue;
        };
        if !unused(tools, &name, &operations, idle)? {
            continue;
        }
        let root = if path.join(".jj").is_dir() {
            if written_since(&path, idle.since) {
                continue;
            }
            Some(path)
        } else if !path.exists() && dir.is_dir() {
            None
        } else {
            // Maybe on a file system that is not mounted now.
            eprintln!(
                "jjx: keeping workspace {name}: {} is no workspace",
                path.display()
            );
            continue;
        };
        found.push(Workspace { name, root });
    }
    let roots: Vec<_> = found.iter().filter_map(|ws| ws.root.clone()).collect();
    let paths = process_paths(&roots)?;
    found.retain(|ws| {
        let users = ws
            .root
            .as_deref()
            .map_or_else(Vec::new, |root| workspaces::users(&paths, root));
        if !users.is_empty() {
            eprintln!(
                "jjx: keeping workspace {}: in use by {}",
                ws.name,
                users.join(", ")
            );
        }
        users.is_empty()
    });
    Ok(found)
}

/// The names of the workspaces a dry run would remove, for the tests.
#[cfg(test)]
pub(super) fn would_remove(tools: &Tools, idle: Idle) -> BTreeSet<String> {
    let found = idle_workspaces(tools, idle).unwrap();
    remove(tools, found, None, true, idle).0
}

/// Whether jj recorded no use of workspace `name`: no operation from it and
/// no change to its working-copy commit.
fn unused(
    tools: &Tools,
    name: &str,
    operations: &BTreeMap<String, SystemTime>,
    idle: Idle,
) -> Result<bool, String> {
    if operations.get(name).is_some_and(|at| *at >= idle.since) {
        return Ok(false);
    }
    none(tools, &format!("{}@ ~ {}", quote(name), idle.commits()))
}

/// `workspaces::process_paths`, or an error when it finds none: at least
/// this process has a working directory.
fn process_paths(roots: &[PathBuf]) -> Result<Vec<(String, PathBuf)>, String> {
    let paths = workspaces::process_paths(roots);
    if paths.is_empty() {
        return Err("cannot tell which workspaces processes use".to_owned());
    }
    Ok(paths)
}

/// Fails when workspace `name` at `root` was used since the start of
/// `idle`: the checks of `idle_workspaces` again, right before it goes.
fn still_idle(tools: &Tools, name: &str, root: &Path, idle: Idle) -> Result<(), String> {
    let users = workspaces::users(&process_paths(&[root.to_path_buf()])?, root);
    if !users.is_empty() {
        return Err(format!("in use by {}", users.join(", ")));
    }
    if !unused(tools, name, &last_operations(tools)?, idle)? || written_since(root, idle.since) {
        return Err("used just now".to_owned());
    }
    Ok(())
}

/// The names of the idle workspaces, for the tests.
#[cfg(test)]
pub(super) fn idle_names(tools: &Tools, idle: Idle) -> Vec<String> {
    let found = idle_workspaces(tools, idle).unwrap();
    found.into_iter().map(|ws| ws.name).collect()
}

/// When jj last recorded an operation from each workspace.
fn last_operations(tools: &Tools) -> Result<BTreeMap<String, SystemTime>, String> {
    let out = tools.jj(&[
        "--ignore-working-copy",
        "op",
        "log",
        "--no-graph",
        "-T",
        r#"self.time().end().format("%s") ++ " " ++ self.workspace_name() ++ "\n""#,
    ])?;
    let mut last = BTreeMap::new();
    for line in out.lines() {
        // Operations before a workspace existed name none.
        let Some((time, name)) = line.split_once(' ') else {
            continue;
        };
        let Some(name) = name.trim().strip_suffix('@') else {
            continue;
        };
        // In quotes where a revset needs them, as in `"fix#1"@`.
        let name = serde_json::from_str(name).unwrap_or_else(|_| name.to_owned());
        let seconds: u64 = time
            .parse()
            .map_err(|e| format!("jj op log: time {time:?}: {e}"))?;
        let time = UNIX_EPOCH + Duration::from_secs(seconds);
        let entry = last.entry(name).or_insert(time);
        *entry = (*entry).max(time);
    }
    Ok(last)
}

/// Whether a file at or below `dir`, other than jj's and git's own, was
/// written or put there at or after `since`, or it cannot tell. Not
/// directories: a cleanup of build output changes those. Also whether
/// `jj wt` changed to the workspace since (`workspaces::USED`).
fn written_since(dir: &Path, since: SystemTime) -> bool {
    let used = fs::metadata(dir.join(workspaces::USED));
    if used.is_ok_and(|used| changed_since(&used, since)) {
        return true;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return true;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return true;
        };
        let name = entry.file_name();
        if name == ".jj" || name == ".git" {
            continue;
        }
        // Not through links.
        let Ok(metadata) = entry.metadata() else {
            return true;
        };
        let recent = if metadata.is_dir() {
            written_since(&entry.path(), since)
        } else {
            changed_since(&metadata, since)
        };
        if recent {
            return true;
        }
    }
    false
}

/// By the modification and the change time: `mv`, `cp -p` and `tar` keep
/// the first.
fn changed_since(metadata: &fs::Metadata, since: SystemTime) -> bool {
    let since = since
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| i64::try_from(time.as_secs()).unwrap_or(i64::MAX));
    metadata.mtime().max(metadata.ctime()) >= since
}

/// Remove those of `candidates` that hold nothing unmerged and no files to
/// keep, the innermost first. Returns the names of those removed (or that
/// would be), and an error when a removal failed.
fn remove(
    tools: &Tools,
    mut candidates: Vec<Workspace>,
    merged: Option<&str>,
    dry_run: bool,
    idle: Idle,
) -> (BTreeSet<String>, Result<(), String>) {
    candidates.sort_by_key(|ws| {
        std::cmp::Reverse(ws.root.as_ref().map_or(0, |root| root.components().count()))
    });
    let mut removed = BTreeSet::new();
    let mut gone = Vec::new();
    let mut failed = Vec::new();
    for ws in candidates {
        if let Err(e) = nothing_to_lose(tools, &ws, merged, &gone, dry_run, idle) {
            eprintln!("jjx: keeping workspace {}: {e}", ws.name);
            continue;
        }
        if dry_run {
            eprintln!("jjx: would remove workspace {}", ws.name);
        } else {
            // The last check, after all that takes time.
            let mut used = false;
            let ready = || {
                let idle = ws
                    .root
                    .as_deref()
                    .map_or(Ok(()), |root| still_idle(tools, &ws.name, root, idle));
                used = idle.is_err();
                idle
            };
            if let Err(e) = workspaces::remove(tools, &ws, false, ready) {
                if used {
                    eprintln!("jjx: keeping workspace {}: {e}", ws.name);
                } else {
                    eprintln!("jjx: {e}");
                    failed.push(ws.name);
                }
                continue;
            }
        }
        gone.extend(ws.root);
        removed.insert(ws.name);
    }
    let result = if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("could not remove: {}", failed.join(", ")))
    };
    (removed, result)
}

/// Fails when removing `ws` would lose something, naming it. Snapshots the
/// workspace first, unless `dry_run`.
fn nothing_to_lose(
    tools: &Tools,
    ws: &Workspace,
    merged: Option<&str>,
    gone: &[PathBuf],
    dry_run: bool,
    idle: Idle,
) -> Result<(), String> {
    if let Some(root) = &ws.root
        && !dry_run
    {
        // Updating a stale one replaces its files.
        still_idle(tools, &ws.name, root, idle)?;
        let root = workspaces::utf8(root)?;
        let report = tools.jj_stderr(&["-R", root, "workspace", "update-stale"])?;
        // It wrote files, and edits from before may be in a commit of
        // their own now. Once unused for as long again, it goes.
        if report.contains("Updated working copy") {
            return Err(format!("it was stale; updated it: {}", report.trim()));
        }
    }
    let unmerged = format!(
        "trunk()..{}@ & ~empty() & ~({})",
        quote(&ws.name),
        merged.unwrap_or("none()")
    );
    if !none(tools, &unmerged)? {
        return Err("unmerged changes".to_owned());
    }
    let Some(root) = &ws.root else {
        return Ok(());
    };
    holds_no_other(tools, root, gone)?;
    only_disposable(tools, ws, root, gone)?;
    workspaces::deletable(root)
}

/// Fails when another workspace or git worktree is in `root`, except those
/// in `gone`, and when git has `root` locked.
fn holds_no_other(tools: &Tools, root: &Path, gone: &[PathBuf]) -> Result<(), String> {
    let mut inside = Vec::new();
    for name in workspaces::names(tools)? {
        inside.push(workspaces::root_of(
            tools,
            &["workspace", "root", "--name", &name],
        )?);
    }
    let mut worktree = PathBuf::new();
    let list = tools.git(root, &["worktree", "list", "--porcelain", "-z"])?;
    for field in list.split(|b| *b == 0) {
        if let Some(path) = field.strip_prefix(b"worktree ") {
            worktree = PathBuf::from(OsStr::from_bytes(path));
            inside.push(worktree.clone());
        } else if field.starts_with(b"locked") && worktree == root {
            return Err("git worktree lock".to_owned());
        }
    }
    match inside.iter().find(|path| {
        *path != root && path.starts_with(root) && path.exists() && !gone.contains(path)
    }) {
        Some(other) => Err(format!("{} is in it", other.display())),
        None => Ok(()),
    }
}

/// Fails when there are files in `root` that jj does not track in `ws`,
/// ignored or not, unless they are `DISPOSABLE` or links. By jj's list, not
/// git's: git may track files that jj does not have.
fn only_disposable(
    tools: &Tools,
    ws: &Workspace,
    root: &Path,
    gone: &[PathBuf],
) -> Result<(), String> {
    const SHOWN: usize = 5;
    // A workspace's is a file; a directory holds commits of its own.
    if root.join(".git").is_dir() {
        return Err("a repository of its own in .git".to_owned());
    }
    let root_arg = workspaces::utf8(root)?;
    // jj does not look at the files outside of the patterns.
    let sparse = tools.jj(&["-R", root_arg, "--ignore-working-copy", "sparse", "list"])?;
    if sparse.trim() != "." {
        return Err("a sparse working copy".to_owned());
    }
    let commit = format!("{}@", quote(&ws.name));
    let list = tools.jj(&["file", "list", "-r", &commit, "-T", r#"path ++ "\0""#])?;
    let files: BTreeSet<&Path> = list
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(Path::new)
        .collect();
    let dirs = files
        .iter()
        .flat_map(|path| path.ancestors().skip(1))
        .collect();
    let mut keep = Vec::new();
    untracked(
        root,
        Path::new(""),
        &Tracked { files, dirs, gone },
        &mut keep,
    )?;
    if keep.is_empty() {
        return Ok(());
    }
    let mut shown: Vec<_> = keep
        .iter()
        .take(SHOWN)
        .map(|path| path.display().to_string())
        .collect();
    if keep.len() > SHOWN {
        shown.push(format!("{} more", keep.len() - SHOWN));
    }
    Err(format!("files not in jj: {}", shown.join(", ")))
}

/// The files jj tracks, the directories that hold one, and the workspaces
/// inside that go first (after a dry run they are still there).
struct Tracked<'a> {
    files: BTreeSet<&'a Path>,
    dirs: BTreeSet<&'a Path>,
    gone: &'a [PathBuf],
}

/// Adds to `keep` the files below `root`/`dir` that `only_disposable` is
/// about, relative to `root`.
fn untracked(
    root: &Path,
    dir: &Path,
    tracked: &Tracked<'_>,
    keep: &mut Vec<PathBuf>,
) -> Result<(), String> {
    for (path, name, kind) in entries(root, dir)? {
        if dir.as_os_str().is_empty() && (name == ".jj" || name == ".git") {
            continue;
        }
        if kind.is_dir() {
            if tracked.gone.contains(&root.join(&path)) {
                continue;
            }
            if !tracked.dirs.contains(path.as_path()) {
                if name == SCRATCH {
                    repositories(root, &path, tracked.gone, keep)?;
                    continue;
                }
                if DISPOSABLE.iter().any(|d| name == *d) || is_cache(&root.join(&path)) {
                    continue;
                }
            }
            untracked(root, &path, tracked, keep)?;
        } else if !kind.is_symlink()
            && !tracked.files.contains(path.as_path())
            && !path.ends_with(GENERATED)
        {
            keep.push(path);
        }
    }
    Ok(())
}

/// Adds to `keep` the repositories below `root`/`dir`, bare ones too, except
/// those in `gone`: their commits may be nowhere else.
fn repositories(
    root: &Path,
    dir: &Path,
    gone: &[PathBuf],
    keep: &mut Vec<PathBuf>,
) -> Result<(), String> {
    let full = root.join(dir);
    if gone.contains(&full) {
        return Ok(());
    }
    if full.join("HEAD").is_file() && full.join("objects").is_dir() && full.join("refs").is_dir() {
        keep.push(dir.to_path_buf());
        return Ok(());
    }
    for (path, name, kind) in entries(root, dir)? {
        if name == ".git" || name == ".jj" {
            keep.push(path);
        } else if kind.is_dir() && !is_cache(&root.join(&path)) {
            repositories(root, &path, gone, keep)?;
        }
    }
    Ok(())
}

fn is_cache(dir: &Path) -> bool {
    dir.join("CACHEDIR.TAG").is_file()
}

/// The entries of `root`/`dir`: path relative to `root`, name and type.
fn entries(
    root: &Path,
    dir: &Path,
) -> Result<Vec<(PathBuf, std::ffi::OsString, fs::FileType)>, String> {
    let full = root.join(dir);
    let fail = |e: std::io::Error| format!("{}: {e}", full.display());
    fs::read_dir(&full)
        .map_err(fail)?
        .map(|entry| {
            let entry = entry.map_err(fail)?;
            let name = entry.file_name();
            Ok((dir.join(&name), name, entry.file_type().map_err(fail)?))
        })
        .collect()
}

/// Abandon the changes older than `idle` that are on trunk (`merged`) or
/// empty without a description, unless something that stays builds on
/// them: another change, a workspace not in `removed`, a branch on a
/// remote. So it moves no change.
fn abandon(
    tools: &Tools,
    merged: Option<&str>,
    removed: &BTreeSet<String>,
    dry_run: bool,
    idle: Idle,
) -> Result<(), String> {
    // Of those removed, jj knows only what a dry run left.
    let going: Vec<_> = removed
        .iter()
        .filter(|_| dry_run)
        .map(|name| format!("{}@", quote(name)))
        .collect();
    let used = if going.is_empty() {
        "working_copies()".to_owned()
    } else {
        // By commit: no two workspaces share a working-copy commit.
        format!("(working_copies() ~ ({}))", going.join(" | "))
    };
    let empty = r#"(empty() & description(exact:"") ~ merges() ~ bookmarks())"#;
    let droppable = format!(
        "(({empty} | {}) & ({LOCAL}) & {} ~ ({used}))",
        merged.unwrap_or("none()"),
        idle.commits()
    );
    let stays = format!("(({LOCAL}) ~ {droppable} | {used} | remote_bookmarks())");
    let drop = format!("{droppable} ~ ::{stays}");
    let dropped = log(
        tools,
        &drop,
        r#"change_id.short() ++ " " ++ if(description, description.first_line(), "(no description)") ++ "\n""#,
    )?;
    for change in lines(&dropped) {
        let what = if dry_run { "would abandon" } else { "abandon" };
        eprintln!("jjx: {what} {change}");
    }
    if dry_run || dropped.trim().is_empty() {
        return Ok(());
    }
    // The revset again, not the commits found: jj then takes them as they
    // are now.
    tools.jj_stderr(&["abandon", &drop])?;
    Ok(())
}
