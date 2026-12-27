//! Workspaces: `jj wt`, `jj wr` and the cleanup in `jj tidy`.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use rustix::fs::{Access, access};
use rustix::process::geteuid;

use super::{quote, resolves};
use crate::run::Tools;

/// Where `jj wt` makes workspaces, in the default workspace's root: where
/// Claude Code also puts its own worktrees, and enters one with
/// `EnterWorktree` without asking. It ignores itself with a `.gitignore` of
/// `*`, so repositories need no entry.
pub(crate) const DIR: &str = ".claude/worktrees";
/// Where `jj wt` made workspaces before, and other tools make theirs. Those
/// keep working wherever jj knows them; `jj wr` also recognizes a leftover
/// directory there.
pub(crate) const OLD_DIR: &str = ".worktrees";
/// A file in a workspace that `jj wt` writes when it changes to it, so that
/// `jj tidy --auto` sees a use that has changed nothing yet.
pub(super) const USED: &str = ".jj/jjx-used";

/// `jj wt`: print the directory of workspace `name` that matches the
/// current one (see `same_dir`); the workspace is made in
/// `.claude/worktrees/<name>` when there is none, on `rev` or else on the latest
/// trunk (it fetches). Without a name, the default workspace's. The shell
/// function changes to it. Allows the workspace's `.envrc` files that are
/// allowed in the default workspace (see `direnv::allow_same`).
pub(crate) fn wt(tools: &Tools, name: Option<&str>, rev: Option<&str>) -> Result<(), String> {
    let (root, dir) = wt_paths(tools, name, rev)?;
    println!("{}", dir.display());
    let main = main_root(tools)?;
    if root != main {
        let done = super::direnv::allow_same(tools, OsStr::new("direnv"), &main, &root);
        if !done.allowed.is_empty() {
            eprintln!(
                "jjx: direnv allow, as in the default workspace: {}",
                done.allowed.join(", ")
            );
        }
        if !done.left.is_empty() {
            eprintln!("jjx: left for `direnv allow`: {}", done.left.join(", "));
        }
    }
    // Claude Code's Bash sandbox on a Mac (Seatbelt); its cloud sessions
    // refuse EnterWorktree.
    if cfg!(target_os = "macos")
        && name.is_some()
        && std::env::var_os("CLAUDECODE").is_some_and(|v| v == "1")
        && let Some(hint) = claude_code_hint(&root)
    {
        eprintln!("{hint}");
    }
    Ok(())
}

/// For Claude Code: its Bash sandbox lets a session write a git worktree's
/// metadata (`.git/worktrees/<name>`, where jj updates git's HEAD and
/// index in a colocated workspace) only for the worktrees it entered with
/// its tool `EnterWorktree`. Without that, every jj command that snapshots
/// a change fails in the sandbox.
pub(crate) fn claude_code_hint(root: &Path) -> Option<String> {
    // A `.git` file, not a directory: the workspace is a git worktree.
    root.join(".git").is_file().then(|| {
        format!(
            "jjx: in Claude Code, enter it with EnterWorktree (path: {}), not `cd`, \
             or jj fails in the sandbox; leave with ExitWorktree (action: keep) \
             before `jjx wr`.",
            root.display()
        )
    })
}

/// The workspace's root and the directory `wt` prints.
fn wt_paths(
    tools: &Tools,
    name: Option<&str>,
    rev: Option<&str>,
) -> Result<(PathBuf, PathBuf), String> {
    let subdir = subdir(tools);
    let root = wt_root(tools, name, rev)?;
    let dir = same_dir(&root, &subdir);
    Ok((root, dir))
}

/// What `wt` prints, for the tests.
#[cfg(test)]
pub(crate) fn wt_dir(
    tools: &Tools,
    name: Option<&str>,
    rev: Option<&str>,
) -> Result<PathBuf, String> {
    wt_paths(tools, name, rev).map(|(_, dir)| dir)
}

fn wt_root(tools: &Tools, name: Option<&str>, rev: Option<&str>) -> Result<PathBuf, String> {
    let main = main_root(tools)?;
    let Some(name) = name else {
        return Ok(main);
    };
    if names(tools)?.iter().any(|n| n == name) {
        if rev.is_some() {
            return Err(format!("workspace {name} exists; -r is for new ones"));
        }
        let root = root(tools, name)?;
        // Best effort: only `jj tidy --auto` reads it.
        let _ = fs::write(root.join(USED), "");
        return Ok(root);
    }
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\']) {
        return Err(format!("not a workspace name: {name:?}"));
    }
    // Claude Code names its subagents' worktrees in `.claude/worktrees` so.
    // Ignoring case, as the file system on macOS usually does.
    if name.to_ascii_lowercase().starts_with("agent-") {
        return Err(format!(
            "not a workspace name: {name:?}; names that start with `agent-` are Claude Code's"
        ));
    }
    for dir in [DIR, OLD_DIR] {
        let path = main.join(dir).join(name);
        if path.exists() {
            return Err(format!("{} exists but is no workspace", path.display()));
        }
    }
    let rev = if let Some(rev) = rev {
        rev
    } else {
        tools.jj_run(&["git", "fetch"])?;
        "trunk()"
    };
    let path = ignoring_dir(&main.join(DIR))?.join(name);
    let path_arg = utf8(&path)?;
    tools.jj_run(&["workspace", "add", "--name", name, "-r", rev, path_arg])?;
    Ok(path)
}

/// `dir`, made, with a `.gitignore` of `*`.
fn ignoring_dir(dir: &Path) -> Result<PathBuf, String> {
    let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", dir.display());
    fs::create_dir_all(dir).map_err(|e| fail(&e))?;
    // Before the workspace: else the default workspace snapshots its files.
    let ignore = dir.join(".gitignore");
    if !ignore.exists() {
        fs::write(&ignore, "*\n").map_err(|e| format!("{}: {e}", ignore.display()))?;
    }
    Ok(dir.to_path_buf())
}

/// `jj wr`: remove workspace `name`, by default the current one: forget it
/// and delete its directory, and cargo's build directories of it elsewhere.
/// Its changes stay in the repository, rebased onto the latest trunk
/// without those that are on it already. Keeps the workspace when it cannot
/// delete all of the directory (see `deletable`). Prints the default
/// workspace's directory that matches the current one (see `same_dir`),
/// which the shell function changes to.
pub(crate) fn wr(
    tools: &Tools,
    name: Option<&str>,
    keep_external_cargo_cache: bool,
) -> Result<(), String> {
    println!(
        "{}",
        wr_dir(tools, name, keep_external_cargo_cache)?.display()
    );
    Ok(())
}

pub(crate) fn wr_dir(
    tools: &Tools,
    name: Option<&str>,
    keep_external_cargo_cache: bool,
) -> Result<PathBuf, String> {
    // Before the current directory may go.
    let subdir = subdir(tools);
    let main = main_root(tools)?;
    let name = if let Some(name) = name {
        name.to_owned()
    } else {
        let name = current_name(tools);
        // jj finds the default workspace above a leftover without
        // `.jj`, and lists none at one with it.
        if name.as_deref().ok().is_none_or(|name| name == "default")
            && let Some(dir) = left_behind(tools, &main)
        {
            let mut message = format!(
                "{} is no workspace any more; delete it by hand",
                dir.display()
            );
            if let Err(e) = deletable(&dir) {
                message = format!("{message}\n{e}");
            }
            return Err(message);
        }
        name?
    };
    if !names(tools)?.contains(&name) {
        return Err(format!("no workspace {name}"));
    }
    // jj cannot resolve the root when the directory is gone.
    let root = root(tools, &name).ok();
    if name == "default" || root.as_ref() == Some(&main) {
        return Err(format!("workspace {name} is the default one; it stays"));
    }
    if let Some(root) = &root {
        deletable(root).map_err(|e| format!("workspace {name} stays: {e}"))?;
        // A snapshot, so that files not yet committed stay in the repository.
        tools.jj_stderr(&["-R", utf8(root)?, "workspace", "update-stale"])?;
    }
    // From the default workspace: jj warns when the current one goes.
    let in_main = Tools {
        dir: main.clone(),
        env: tools.env.clone(),
        gh: tools.gh.clone(),
    };
    // The changes that only this workspace leads to.
    let wc = format!("{}@", quote(&name));
    let held = format!("working_copies() ~ {wc} | bookmarks() | remote_bookmarks()");
    let only = format!("(trunk()..{wc} ~ ::({held}))");
    // Squash-merged ones become empty on the latest trunk and go, so that
    // they do not stay behind in `jj log`.
    if let Err(e) = in_main.jj_run(&["git", "fetch"]) {
        eprintln!("jjx: {e}; rebasing onto the trunk it has");
    }
    // Only what starts on trunk: work on top of a bookmark or another
    // workspace's change stays on it.
    let roots = format!("roots({only}) & children(::trunk())");
    if resolves(&in_main, "trunk() ~ root()") && resolves(&in_main, &roots) {
        // What the rebase moves: the roots and all their descendants.
        let moved = format!("descendants({roots})");
        let ids = |revset: &str| {
            super::log(&in_main, revset, r#"change_id ++ "\n""#).map(|out| super::lines(&out))
        };
        let moved_ids = ids(&moved)?;
        let conflicted = |tools: &Tools| -> Result<Vec<String>, String> {
            let set: Vec<_> = moved_ids
                .iter()
                .map(|id| format!("change_id({id})"))
                .collect();
            super::log(
                tools,
                &format!("conflicts() & ({})", set.join(" | ")),
                r#"change_id ++ "\n""#,
            )
            .map(|out| super::lines(&out))
        };
        let before = conflicted(&in_main)?;
        let op = || in_main.jj(&["op", "log", "--no-graph", "-n1", "-T", "id"]);
        let op_before = op()?;
        let rebased = in_main.jj_run(&["rebase", "-s", &roots, "-d", "trunk()", "--skip-emptied"]);
        let op_after = op()?;
        // A squash merge of several changes conflicts instead of
        // emptying them: leave those as they were. Reverts the newest
        // operation by its id, the rebase's unless another process
        // recorded one in between.
        if op_after != op_before && conflicted(&in_main)?.iter().any(|id| !before.contains(id)) {
            eprintln!("jjx: rebasing would conflict; its changes stay where they are");
            in_main.jj_run(&["op", "revert", op_after.trim()])?;
        } else if let Err(e) = rebased {
            eprintln!("jjx: {e}; its changes stay where they are");
        }
    }
    let changes = format!("{only} & ~empty()");
    let kept = super::lines(&super::log(
        &in_main,
        &changes,
        r#"change_id.short() ++ "\n""#,
    )?);
    let removed = remove(
        &in_main,
        &Workspace {
            name: name.clone(),
            root,
        },
        keep_external_cargo_cache,
        || Ok(()),
    );
    // Also when it forgot the workspace but could not delete all of it.
    let gone = removed.is_ok() || names(&in_main).is_ok_and(|names| !names.contains(&name));
    if gone && !kept.is_empty() {
        eprintln!(
            "jjx: its changes stay, without workspace or bookmark: {}",
            kept.join(" ")
        );
    }
    removed?;
    Ok(same_dir(&main, &subdir))
}

/// The current directory relative to its workspace's root; empty outside
/// of one.
fn subdir(tools: &Tools) -> PathBuf {
    let current = fs::canonicalize(&tools.dir);
    let root = root_of(tools, &["workspace", "root"])
        .and_then(|root| fs::canonicalize(&root).map_err(|e| format!("{}: {e}", root.display())));
    match (current, root) {
        (Ok(current), Ok(root)) => current
            .strip_prefix(&root)
            .map_or_default(Path::to_path_buf),
        _ => PathBuf::new(),
    }
}

/// The directory in `.claude/worktrees` or `.worktrees` of the
/// default workspace at `main` that the current directory is in, if it is
/// no workspace any more: it has no `.git` (`jj workspace forget` deletes
/// it), and no `.jj` or one of a workspace that jj has forgotten. For
/// example after a removal that failed.
fn left_behind(tools: &Tools, main: &Path) -> Option<PathBuf> {
    let current = fs::canonicalize(&tools.dir).ok()?;
    let (dir, name) = [DIR, OLD_DIR].into_iter().find_map(|dir| {
        let dir = fs::canonicalize(main.join(dir)).ok()?;
        let name = current.strip_prefix(&dir).ok()?.iter().next()?.to_owned();
        Some((dir, name))
    })?;
    // Not a workspace name (see `wt_root`), such as `.claude`.
    if name.to_string_lossy().starts_with('.') {
        return None;
    }
    let dir = dir.join(name);
    // A workspace, or a git worktree, maybe with work in it.
    if dir.join(".git").exists() {
        return None;
    }
    // A workspace that jj made without `.git` (before 0.46, or with
    // `--no-colocate`), which jj still has a working copy of. Not compared
    // by root: jj keeps the path it was added at, also after a move.
    if dir.join(".jj").exists()
        && !super::log(
            tools,
            "working_copies()",
            r#"if(current_working_copy, "x")"#,
        )
        .ok()?
        .is_empty()
    {
        return None;
    }
    Some(dir)
}

/// `subdir` of `root`, or the closest directory above it that exists there:
/// `jj wt` and `jj wr` in `app/src` change to `app/src` of the other
/// workspace.
fn same_dir(root: &Path, subdir: &Path) -> PathBuf {
    subdir
        .ancestors()
        .map(|dir| root.join(dir))
        .find(|dir| dir.is_dir())
        .unwrap_or_else(|| root.to_path_buf())
}

/// A workspace other than the current one.
#[derive(Clone, Debug)]
pub(crate) struct Workspace {
    pub(crate) name: String,
    /// None when the directory was deleted without forgetting the workspace.
    pub(crate) root: Option<PathBuf>,
}

/// Run `f`, which may rewrite the working-copy commits of other workspaces
/// (or their ancestors): snapshot those before, so that their files go
/// along, and update them after, so that they do not go stale.
pub(crate) fn keeping_fresh<T>(
    tools: &Tools,
    f: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let (_, others) = snapshot_others(tools)?;
    let result = f();
    update_stale(tools, &others);
    result
}

/// Snapshot the workspaces other than the current one, so their files
/// count, and update the stale ones. Returns those whose directory is gone,
/// and the others; skips those it cannot update.
pub(crate) fn snapshot_others(tools: &Tools) -> Result<(Vec<Workspace>, Vec<Workspace>), String> {
    let current = root_of(tools, &["workspace", "root"])?;
    let mut gone = Vec::new();
    let mut present = Vec::new();
    for name in names(tools)? {
        // jj cannot resolve the root when the directory is gone.
        let Ok(root) = root(tools, &name) else {
            gone.push(Workspace { name, root: None });
            continue;
        };
        if root == current {
            continue;
        }
        // Snapshots a fresh workspace too. In a stale one, jj keeps edits
        // since its last snapshot in a divergent commit.
        match tools.jj_stderr(&["-R", utf8(&root)?, "workspace", "update-stale"]) {
            Ok(report) => {
                report_update(&name, &report);
                present.push(Workspace {
                    name,
                    root: Some(root),
                });
            }
            Err(e) => eprintln!("jjx: skipping workspace {name}: {e}"),
        }
    }
    Ok((gone, present))
}

/// Update the workspaces whose working-copy commit was rewritten, from
/// their own directories: jj only updates the current one. Skips those
/// removed meanwhile, also those forgotten but not deleted; only warns on
/// failure.
pub(crate) fn update_stale(tools: &Tools, workspaces: &[Workspace]) {
    if workspaces.is_empty() {
        return;
    }
    let listed = names(tools).ok();
    for ws in workspaces {
        if listed
            .as_ref()
            .is_some_and(|names| !names.contains(&ws.name))
        {
            continue;
        }
        let Some(root) = ws.root.as_deref().filter(|r| r.join(".jj").is_dir()) else {
            continue;
        };
        let report =
            utf8(root).and_then(|root| tools.jj_stderr(&["-R", root, "workspace", "update-stale"]));
        match report {
            Ok(report) => report_update(&ws.name, &report),
            Err(e) => eprintln!(
                "jjx: workspace {} may be stale ({e}); run jj workspace update-stale in {}",
                ws.name,
                root.display()
            ),
        }
    }
}

fn report_update(name: &str, report: &str) {
    if report.contains("Updated working copy") {
        eprintln!("jjx: updated stale workspace {name}");
    }
}

/// The workspaces in `workspaces`, except the default one, with no changes
/// over trunk other than empty ones and `merged` (a revset).
pub(crate) fn without_changes(
    tools: &Tools,
    workspaces: &[Workspace],
    merged: Option<&str>,
) -> Vec<Workspace> {
    let mut removable = Vec::new();
    for ws in workspaces.iter().filter(|ws| ws.name != "default") {
        let mut changes = format!("trunk()..{}@ & ~empty()", quote(&ws.name));
        if let Some(merged) = merged {
            changes = format!("{changes} & ~({merged})");
        }
        if !resolves(tools, &changes) {
            removable.push(ws.clone());
        }
    }
    removable
}

/// Offer to remove each workspace: forget it and delete its directory.
/// Leaves those in use by a process, see `process_paths`, and those it
/// cannot delete all of, see `deletable`. After a removal that fails it
/// goes on with the others.
pub(crate) fn remove_confirmed(
    tools: &Tools,
    removable: &[Workspace],
    dry_run: bool,
    confirm: &mut dyn FnMut(&str) -> bool,
) -> Result<(), String> {
    if removable.is_empty() {
        return Ok(());
    }
    let roots: Vec<_> = removable.iter().filter_map(|ws| ws.root.clone()).collect();
    let paths = process_paths(&roots);
    let mut failed = Vec::new();
    for ws in removable {
        let what = match &ws.root {
            Some(root) => format!(
                "workspace {} ({}), nothing unmerged",
                ws.name,
                root.display()
            ),
            None => format!("workspace {}, its directory is gone", ws.name),
        };
        let users = ws
            .root
            .as_deref()
            .map_or_else(Vec::new, |root| users(&paths, root));
        if !users.is_empty() {
            eprintln!("jjx: keeping {what}: in use by {}", users.join(", "));
        } else if let Some(e) = ws.root.as_deref().and_then(|root| deletable(root).err()) {
            eprintln!("jjx: keeping {what}: {e}");
        } else if dry_run {
            eprintln!("jjx: would remove {what}");
        } else if confirm(&format!("remove {what}?"))
            && let Err(e) = remove(tools, ws, false, || Ok(()))
        {
            eprintln!("jjx: {e}");
            failed.push(ws.name.as_str());
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("could not remove: {}", failed.join(", ")))
    }
}

/// Forget the workspace and delete its directory, and cargo's build
/// directories of it (see `cargo_build_dirs`). `tools` runs in the default
/// workspace. Callers check `deletable` first. Should deleting still fail,
/// it has forgotten the workspace, deletes the build directories and says
/// so. `ready` runs right before the first change, and stops it with an
/// error.
pub(super) fn remove(
    tools: &Tools,
    ws: &Workspace,
    keep_external_cargo_cache: bool,
    ready: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if let Some(root) = &ws.root {
        // Only a workspace root: never delete what is not one.
        if !root.join(".jj").is_dir() {
            return Err(format!("{} has no .jj; not deleting it", root.display()));
        }
    }
    // Before the directory goes: cargo reads the manifests.
    let build_dirs = if keep_external_cargo_cache {
        Vec::new()
    } else {
        ws.root
            .as_deref()
            .map_or_else(Vec::new, |root| cargo_build_dirs(tools, root))
    };
    ready()?;
    tools.jj_run(&["workspace", "forget", &ws.name])?;
    let mut result = Ok(());
    if let Some(root) = &ws.root {
        eprintln!("jjx: rm -r {}", root.display());
        if let Err(e) = fs::remove_dir_all(root) {
            result = Err(format!(
                "forgot workspace {}, but could not delete all of {}: {e}; delete the rest by hand",
                ws.name,
                root.display()
            ));
        }
    }
    for dir in build_dirs {
        eprintln!("jjx: rm -r {}", dir.display());
        if let Err(e) = fs::remove_dir_all(&dir) {
            eprintln!("jjx: {}: {e}", dir.display());
        }
    }
    result
}

/// Fails when this user cannot delete all of `root`, naming the file
/// systems mounted in it, which deleting would go into, and the topmost
/// directories it cannot empty or read. `fs::remove_dir_all` would stop at
/// the first of those, after it deleted other entries in no particular
/// order, `.jj` and `.git` among them. Misses sticky and append-only
/// directories (`chflags uappnd`, `chattr +a`) and immutable files
/// (`chflags uchg`, `chattr +i`).
pub(super) fn deletable(root: &Path) -> Result<(), String> {
    const SHOWN: usize = 10;
    let parent = root.parent().unwrap_or(root);
    let parent_metadata = fs::metadata(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let mut found = Found::default();
    if let Err(e) = access(parent, Access::WRITE_OK | Access::EXEC_OK) {
        let why = locked(&parent_metadata, &e, "chmod u+wx");
        found.locked.push((parent.to_path_buf(), why));
    }
    undeletable(root, parent_metadata.dev(), false, &mut found);
    let found: Vec<_> = found
        .mounts
        .into_iter()
        .map(|dir| (dir, "a file system is mounted there".to_owned()))
        .chain(found.locked)
        .collect();
    if found.is_empty() {
        return Ok(());
    }
    let mut list: Vec<_> = found
        .iter()
        .take(SHOWN)
        .map(|(dir, why)| match dir.strip_prefix(root) {
            Ok(dir) if dir.as_os_str().is_empty() => format!("\n  .: {why}"),
            Ok(dir) => format!("\n  {}: {why}", dir.display()),
            Err(_) => format!("\n  {}: {why}", dir.display()),
        })
        .collect();
    if found.len() > SHOWN {
        list.push(format!("\n  and {} more", found.len() - SHOWN));
    }
    Err(format!(
        "cannot delete all of {}:{}\nUnmount, delete or make writable those first \
         (unmount before deleting what holds a mount).",
        root.display(),
        list.concat()
    ))
}

/// Why this user cannot empty or read a directory with `metadata`, given
/// the error `e` of trying, and `chmod`, the command that would fix its
/// mode.
fn locked(metadata: &fs::Metadata, e: &impl std::fmt::Display, chmod: &str) -> String {
    let uid = metadata.uid();
    if uid != geteuid().as_raw() {
        if uid == 0 {
            "owned by root".to_owned()
        } else {
            format!("owned by user {uid}")
        }
    } else if metadata.mode() & 0o700 != 0o700 {
        format!("mode {:o}, {chmod}", metadata.mode() & 0o7777)
    } else {
        e.to_string()
    }
}

/// What `undeletable` finds.
#[derive(Default)]
struct Found {
    mounts: Vec<PathBuf>,
    /// With why this user cannot empty or read them.
    locked: Vec<(PathBuf, String)>,
}

/// Adds to `found` the file systems mounted at or below `dir`, whose parent
/// is on device `dev`, and, unless `mounts_only`, the topmost directories
/// that this user cannot empty or read. Below those it looks only for
/// mounts.
fn undeletable(dir: &Path, dev: u64, mut mounts_only: bool, found: &mut Found) {
    let lock = |found: &mut Found, why: String| {
        if !mounts_only {
            found.locked.push((dir.to_path_buf(), why));
        }
    };
    let metadata = match fs::symlink_metadata(dir) {
        Ok(metadata) => metadata,
        // Gone meanwhile.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => return lock(found, e.to_string()),
    };
    if mounted(dir, &metadata, dev) {
        found.mounts.push(dir.to_path_buf());
        return;
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => return lock(found, locked(&metadata, &e, "chmod -R u+rwX")),
    };
    let mut entries = entries.peekable();
    // Deleting an entry writes to the directory that holds it.
    if entries.peek().is_some()
        && let Err(e) = access(dir, Access::WRITE_OK | Access::EXEC_OK)
    {
        lock(found, locked(&metadata, &e, "chmod -R u+rwX"));
        mounts_only = true;
    }
    for entry in entries {
        let (path, kind) = match entry {
            Ok(entry) => (entry.path(), entry.file_type()),
            Err(e) => (dir.to_path_buf(), Err(e)),
        };
        match kind {
            // Not into symbolic links: deleting one does not touch its target.
            Ok(kind) if kind.is_dir() => undeletable(&path, metadata.dev(), mounts_only, found),
            Err(e) if !mounts_only => found.locked.push((path, e.to_string())),
            _ => {}
        }
    }
}

/// Whether a file system is mounted at `dir`, whose parent is on `dev`.
/// On Linux, also a bind mount of the same file system, and not a btrfs
/// subvolume, which has a device of its own and `rmdir` deletes.
fn mounted(dir: &Path, metadata: &fs::Metadata, dev: u64) -> bool {
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{AtFlags, CWD, StatxAttributes, StatxFlags, statx};
        let flags = AtFlags::NO_AUTOMOUNT | AtFlags::SYMLINK_NOFOLLOW;
        if let Ok(stat) = statx(CWD, dir, flags, StatxFlags::empty())
            && stat
                .stx_attributes_mask
                .contains(StatxAttributes::MOUNT_ROOT)
        {
            return stat.stx_attributes.contains(StatxAttributes::MOUNT_ROOT);
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = dir;
    metadata.dev() != dev
}

/// Cargo's build directories of the Cargo workspaces in `root` that lie
/// outside of it and would stay behind, e.g. with `build.build-dir =
/// "~/.cache/cargo/build/{workspace-path-hash}"`. Only those that cargo
/// tagged (CACHEDIR.TAG) and that no other workspace uses: the same Cargo
/// workspace there resolves to another one. Keeps one when no other
/// workspace has that Cargo workspace (it cannot tell), and one that holds
/// a workspace or the home directory.
fn cargo_build_dirs(tools: &Tools, root: &Path) -> Vec<PathBuf> {
    let Ok(root) = fs::canonicalize(root) else {
        return Vec::new();
    };
    let mut workspaces = Vec::new();
    cargo_workspaces(&root, &mut workspaces);
    if workspaces.is_empty() {
        return Vec::new();
    }
    if let Err(e) = tools.cargo(&root, &["--version"]) {
        eprintln!("jjx: not looking for cargo's build directories: {e}");
        return Vec::new();
    }
    // The Cargo workspace relative to `root` and its build directory,
    // canonical: the path cargo reports may go through the workspace, e.g.
    // `{workspace-root}/../build`. Members of a Cargo workspace with a
    // Cargo.lock of their own report its build directory, or fail.
    let mut ours: Vec<(PathBuf, PathBuf)> = Vec::new();
    for dir in workspaces {
        let Some(build) = build_dir(tools, &dir).ok() else {
            continue;
        };
        let Ok(canonical) = fs::canonicalize(&build) else {
            continue;
        };
        if canonical.starts_with(&root)
            || !canonical.join("CACHEDIR.TAG").is_file()
            || ours.iter().any(|(_, c)| *c == canonical)
        {
            continue;
        }
        let rel = dir.strip_prefix(&root).unwrap_or(&dir).to_path_buf();
        ours.push((rel, canonical));
    }
    if ours.is_empty() {
        return Vec::new();
    }
    let others = other_roots(tools, &root);
    // Per other workspace, what it has for each Cargo workspace of ours. A
    // few threads, each for some of the workspaces.
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let theirs: Vec<Vec<Theirs>> = std::thread::scope(|s| {
        let chunks: Vec<_> = others
            .chunks(others.len().div_ceil(threads).max(1))
            .map(|chunk| {
                let ours = &ours;
                s.spawn(move || {
                    chunk
                        .iter()
                        .map(|other| {
                            ours.iter()
                                .map(|(rel, _)| theirs(tools, &other.join(rel)))
                                .collect::<Vec<_>>()
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        chunks
            .into_iter()
            .flat_map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    let home = tools.var("HOME").and_then(|h| fs::canonicalize(h).ok());
    let mut dirs = Vec::new();
    for (i, (rel, build)) in ours.into_iter().enumerate() {
        let theirs: Vec<_> = theirs.iter().filter_map(|t| t.get(i)).collect();
        if others
            .iter()
            .chain([&root])
            .chain(&home)
            .any(|dir| dir.starts_with(&build))
        {
            eprintln!(
                "jjx: keeping {}: it holds a workspace or the home directory",
                build.display()
            );
        } else if theirs.iter().all(|t| **t == Theirs::None) {
            eprintln!(
                "jjx: keeping {}: no other workspace has {} to tell whether it shares it",
                build.display(),
                rel.display()
            );
        } else if theirs.iter().any(|t| **t == Theirs::Unknown) {
            eprintln!(
                "jjx: keeping {}: cargo failed in another workspace's {}",
                build.display(),
                rel.display()
            );
        } else if !theirs.contains(&&Theirs::Dir(build.clone())) {
            dirs.push(build);
        }
    }
    dirs
}

/// What another workspace has for one of our Cargo workspaces.
#[derive(Debug, PartialEq)]
enum Theirs {
    /// No such Cargo workspace.
    None,
    /// cargo failed there: it may share ours.
    Unknown,
    /// Its build directory does not exist, so it cannot be ours.
    Missing,
    /// Its build directory, canonical.
    Dir(PathBuf),
}

fn theirs(tools: &Tools, dir: &Path) -> Theirs {
    if !dir.join("Cargo.toml").is_file() {
        return Theirs::None;
    }
    match build_dir(tools, dir) {
        Err(_) => Theirs::Unknown,
        Ok(build) => fs::canonicalize(build).map_or(Theirs::Missing, Theirs::Dir),
    }
}

/// The canonical roots of the workspaces other than the one at `root`, with
/// their directories; the default one first.
fn other_roots(tools: &Tools, root: &Path) -> Vec<PathBuf> {
    let main = main_root(tools).ok();
    let names = names(tools).unwrap_or_default();
    let roots = names.iter().filter_map(|name| self::root(tools, name).ok());
    main.into_iter()
        .chain(roots)
        .filter_map(|dir| fs::canonicalize(dir).ok())
        .filter(|dir| dir != root)
        .fold(Vec::new(), |mut roots, dir| {
            if !roots.contains(&dir) {
                roots.push(dir);
            }
            roots
        })
}

/// The directories at or below `dir` with a Cargo.lock: the roots of the
/// Cargo workspaces that were built. Skips .jj, .git and build output.
fn cargo_workspaces(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name();
        if name == "Cargo.lock" {
            found.push(dir.to_path_buf());
        } else if entry.file_type().is_ok_and(|t| t.is_dir())
            && ![".jj", ".git", ".direnv", "target", "node_modules"]
                .contains(&&*name.to_string_lossy())
        {
            cargo_workspaces(&entry.path(), found);
        }
    }
}

/// Cargo's build directory (`build.build-dir`) of the Cargo workspace in
/// `dir`, as `cargo metadata` resolves it there.
pub(crate) fn build_dir(tools: &Tools, dir: &Path) -> Result<PathBuf, String> {
    let args = [
        "metadata",
        "--no-deps",
        "--format-version",
        "1",
        "--offline",
    ];
    let out = tools.cargo(dir, &args)?;
    let metadata: serde_json::Value =
        serde_json::from_str(&out).map_err(|e| format!("cargo metadata: {e}"))?;
    metadata["build_directory"]
        .as_str()
        .map(PathBuf::from)
        .ok_or_else(|| "cargo metadata has no build_directory; cargo before 1.91?".to_owned())
}

/// The processes using a path at or below `dir`, as `command (pid)`.
pub(super) fn users(paths: &[(String, PathBuf)], dir: &Path) -> Vec<String> {
    let Ok(dir) = fs::canonicalize(dir) else {
        return Vec::new();
    };
    let mut users: Vec<_> = paths
        .iter()
        .filter(|(_, path)| path.starts_with(&dir))
        .map(|(process, _)| process.clone())
        .collect();
    users.dedup();
    users
}

/// The paths that the processes we can see use, with `command (pid)`: their
/// working directories, and the files they have open. On Linux from /proc,
/// all open files; else from lsof, only the `roots` themselves, which is
/// cheap and what IDEs hold open to watch a project (Zed on macOS).
pub(super) fn process_paths(roots: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return lsof_paths(roots);
    };
    let mut paths = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .into_string()
            .ok()
            .filter(|p| p.bytes().all(|b| b.is_ascii_digit()))
        else {
            continue;
        };
        if starting_child(&entry.path()) {
            continue;
        }
        let comm = fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
        let process = format!("{} ({pid})", comm.trim());
        let fds = fs::read_dir(entry.path().join("fd")).into_iter().flatten();
        let links =
            std::iter::once(entry.path().join("cwd")).chain(fds.flatten().map(|fd| fd.path()));
        for link in links {
            if let Ok(path) = fs::read_link(link) {
                paths.push((process.clone(), path));
            }
        }
    }
    paths
}

/// Whether the process at `proc` is a child of this one that has not
/// started its program yet: until then it holds this process's files open,
/// among them directories that it reads. The tests run such commands on
/// other threads.
fn starting_child(proc: &Path) -> bool {
    let program = |proc: &Path| fs::read_link(proc.join("exe")).ok();
    let parent = || {
        let status = fs::read_to_string(proc.join("status")).ok()?;
        let parent = status.lines().find_map(|l| l.strip_prefix("PPid:"))?;
        parent.trim().parse::<u32>().ok()
    };
    program(proc).is_some_and(|exe| program(Path::new("/proc/self")) == Some(exe))
        && parent() == Some(std::process::id())
}

/// `lsof -F pcn` prints `p<pid>`, `c<command>` and `n<path>` lines; `-d
/// cwd` and the paths add up. It exits with 1 when it could not read some
/// processes, so the status does not count. macOS has it in /usr/sbin,
/// which is not always on PATH.
fn lsof_paths(roots: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let lsof = |program| {
        Command::new(program)
            .args(["-w", "-d", "cwd", "-F", "pcn", "--"])
            .args(roots)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
    };
    let Ok(output) = lsof("lsof").or_else(|_| lsof("/usr/sbin/lsof")) else {
        eprintln!("jjx: lsof not found; cannot tell which workspaces are in use");
        return Vec::new();
    };
    parse_lsof(&String::from_utf8_lossy(&output.stdout))
}

fn parse_lsof(out: &str) -> Vec<(String, PathBuf)> {
    let (mut pid, mut command) = ("", "");
    let mut cwds = Vec::new();
    for line in out.lines() {
        match line.split_at_checked(1) {
            Some(("p", p)) => pid = p,
            Some(("c", c)) => command = c,
            Some(("n", n)) => cwds.push((format!("{command} ({pid})"), PathBuf::from(n))),
            _ => {}
        }
    }
    cwds
}

/// The default workspace's root, else the current one's.
pub(super) fn main_root(tools: &Tools) -> Result<PathBuf, String> {
    root_of(tools, &["workspace", "root", "--name", "default"])
        .or_else(|_| root_of(tools, &["workspace", "root"]))
}

/// The name of the workspace that the current directory is in.
fn current_name(tools: &Tools) -> Result<String, String> {
    let current = root_of(tools, &["workspace", "root"])?;
    for name in names(tools)? {
        if root(tools, &name).is_ok_and(|root| root == current) {
            return Ok(name);
        }
    }
    Err(format!("no workspace at {}", current.display()))
}

/// The root of workspace `name`; an error when its directory is gone. jj
/// before 0.46 fails then, later versions print the missing directory.
pub(super) fn root(tools: &Tools, name: &str) -> Result<PathBuf, String> {
    let root = root_of(tools, &["workspace", "root", "--name", name])?;
    if !root.join(".jj").is_dir() {
        return Err(format!("the directory of workspace {name} is gone"));
    }
    Ok(root)
}

pub(super) fn root_of(tools: &Tools, args: &[&str]) -> Result<PathBuf, String> {
    Ok(PathBuf::from(tools.jj(args)?.trim_end_matches('\n')))
}

pub(super) fn names(tools: &Tools) -> Result<Vec<String>, String> {
    Ok(super::lines(&tools.jj(&[
        "workspace",
        "list",
        "-T",
        // Without the quotes that a revset needs around some names.
        r#"stringify(name) ++ "\n""#,
    ])?))
}

pub(super) fn utf8(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| format!("{} is not UTF-8", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lsof_output() {
        assert_eq!(
            parse_lsof("p1\ncbash\nfcwd\nn/a\np22\ncjj x\nfcwd\nn/b c\n"),
            [
                ("bash (1)".to_owned(), PathBuf::from("/a")),
                ("jj x (22)".to_owned(), PathBuf::from("/b c"))
            ]
        );
    }
}
