//! The commands. They work on the remote `origin` and the stack below `@`;
//! `wt`, `wr` and part of `tidy` on workspaces.

use crate::run::Tools;

/// The nearest commit worth pushing: described and with changes, so the
/// empty working copy on top is skipped.
const PUSHABLE: &str = r#"heads(::@ & mutable() & ~description(exact:"") & (~empty() | merges()))"#;

/// The working copy when it can be dropped: empty and without description.
const DISCARDABLE: &str = r#"@ & empty() & description(exact:"")"#;

/// Where the stack below `@` leaves the immutable history: trunk or an
/// untracked branch of someone else.
const FORK_POINT: &str = "heads(::@ & immutable())";

/// The local changes not on trunk.
const LOCAL: &str = "mutable() ~ ::trunk()";

const NAMES: &str = r#"local_bookmarks.map(|b| b.name() ++ "\n").join("")"#;
const ORIGIN_NAMES: &str =
    r#"remote_bookmarks.filter(|b| b.remote() == "origin").map(|b| b.name() ++ "\n").join("")"#;

/// `jj on`: fetch and start a new change on `bookmark` or trunk.
pub(crate) fn on(tools: &Tools, bookmark: Option<&str>) -> Result<(), String> {
    tools.jj_run(&["git", "fetch"])?;
    let dest = bookmark.map_or_else(|| "trunk()".to_owned(), at_origin);
    tools.jj_run(&["new", &dest])
}

/// `jj push`: move the bookmark (`name`, or the closest one below that is
/// not on trunk) to the nearest pushable commit and push it. Without one,
/// trunk's bookmark when it is the closest and alone (`trunk_fallback`).
/// Several bookmarks on the closest commits are an error: it pushes one.
/// Returns the pushed bookmark.
pub(crate) fn push(tools: &Tools, name: Option<&str>) -> Result<String, String> {
    let target = pushable(tools)?;
    let name = if let Some(name) = name {
        name.to_owned()
    } else {
        let trunk = trunk_name(tools)?;
        match own_bookmarks(tools, &target, &trunk)?.as_slice() {
            [one] => one.clone(),
            [] => trunk_fallback(tools, &target, trunk)?,
            several => {
                return Err(format!(
                    "several bookmarks below the change ({}); pick one: jj push -b <name>",
                    several.join(", ")
                ));
            }
        }
    };
    tools.jj_run(&["bookmark", "set", &name, "-r", &target])?;
    tools.jj_run(&["git", "push", "-b", &name])?;
    Ok(name)
}

/// The prefix of new branches' names: `CONVENTIONS_BRANCH_PREFIX`, such as
/// `jdoe/` where CI trusts a person's own branches (rule
/// `pull-requests`).
fn branch_prefix(tools: &Tools) -> String {
    tools
        .var("CONVENTIONS_BRANCH_PREFIX")
        .map_or_default(|p| p.to_string_lossy().into_owned())
}

/// `jj pr`: push the change on its own bookmark and open a pull request
/// against the branch it is based on, or print the open one. Without
/// `name`, changes on top of a bookmark go to that bookmark and so into its
/// open pull request: it says so before it pushes. A `name` that is not the
/// bookmark below starts a pull request against the closest branch below
/// that has an open one. A `--base` in `gh_args` is the base.
pub(crate) fn pr(tools: &Tools, name: Option<&str>, gh_args: &[String]) -> Result<(), String> {
    let target = pushable(tools)?;
    let trunk = trunk_name(tools)?;
    let repo = github_repo(tools)?;
    let (name, moved) = pr_bookmark(tools, &target, &trunk, name)?;
    if let Some(url) = open_pr(tools, &repo, &name)? {
        if moved {
            eprintln!("jjx: {}", joins_open_pr(&name, &url, &branch_prefix(tools)));
        }
        push(tools, Some(&name))?;
        println!("{url}");
        return Ok(());
    }

    // Before the push: a base that cannot be used leaves nothing behind.
    let base = base_arg(gh_args);
    let (base, range) = if let Some(base) = base {
        if resolves(
            tools,
            &format!("::{target}- & bookmarks(exact:{})", quote(&base)),
        ) {
            same_on_origin(tools, &base)?;
        }
        let on_origin = at_origin(&base);
        let from = if resolves(tools, &on_origin) {
            on_origin
        } else {
            "trunk()".to_owned()
        };
        (None, format!("{from}..{target}"))
    } else if let Some(below) = branch_below(tools, &repo, &target, &name, &trunk)? {
        same_on_origin(tools, &below)?;
        let range = format!("{}..{target}", quote(&below));
        (Some(below), range)
    } else {
        let base = fork_branch(tools, &trunk)?.unwrap_or(trunk);
        let range = format!("{}..{target}", at_origin(&base));
        (Some(base), range)
    };
    push(tools, Some(&name))?;

    let descriptions = log_reversed(tools, &range, r#"description ++ "\0""#)?;
    let (title, body) = title_and_body(&descriptions);
    let mut args = vec!["pr", "create", "--repo", &repo, "--head", &name];
    if let Some(base) = &base {
        args.extend(["--base", base]);
        eprintln!("jjx: gh pr create --head {name} --base {base}");
    } else {
        eprintln!("jjx: gh pr create --head {name}");
    }
    args.extend(["--title", &title, "--body", &body]);
    args.extend(gh_args.iter().map(String::as_str));
    print!("{}", tools.gh(&args)?);
    Ok(())
}

/// The bookmark that `jj pr` pushes, and whether that moves a bookmark up
/// that the user did not name: `name`, else the closest bookmark below
/// `target` that is not on trunk, else a new one.
fn pr_bookmark(
    tools: &Tools,
    target: &str,
    trunk: &str,
    name: Option<&str>,
) -> Result<(String, bool), String> {
    if let Some(name) = name {
        return Ok((name.to_owned(), false));
    }
    match own_bookmarks(tools, target, trunk)?.as_slice() {
        [] => Ok((
            format!(
                "{}{}",
                branch_prefix(tools),
                log(tools, target, r#""push-" ++ change_id.short()"#)?
            ),
            false,
        )),
        [one] => Ok((
            one.clone(),
            !resolves(tools, &format!("{target} & {}", quote(one))),
        )),
        several => Err(format!(
            "several bookmarks below the change ({}); pick one: jj pr -b <name>",
            several.join(", ")
        )),
    }
}

/// Refuses `base`, a bookmark below the change, as a pull request's base
/// when it is not what origin has: the pull request would show the
/// changes below it too, and take its title from them.
fn same_on_origin(tools: &Tools, base: &str) -> Result<(), String> {
    if resolves(tools, &format!("{} & {}", quote(base), at_origin(base))) {
        return Ok(());
    }
    Err(format!(
        "bookmark {base}, the base of the pull request, differs from origin's: the \
         pull request would show its changes too. Push it first: jj git push -b {base}"
    ))
}

/// The base that the arguments for `gh pr create` name: `--base` or `-B`,
/// the last one as gh takes it.
fn base_arg(gh_args: &[String]) -> Option<String> {
    let mut base = None;
    let mut args = gh_args.iter();
    while let Some(arg) = args.next() {
        if arg == "--base" || arg == "-B" {
            base = args.next().cloned().or(base);
        } else if let Some(value) = arg.strip_prefix("--base=") {
            base = Some(value.to_owned());
        } else if let Some(value) = arg.strip_prefix("-B") {
            base = Some(value.strip_prefix('=').unwrap_or(value).to_owned());
        }
    }
    base
}

/// `jj sync`: fetch and rebase the stack below `@` onto the latest `base`,
/// by default the branch it forked from, else trunk.
/// Keeps the other workspaces fresh: the stack may hold theirs.
pub(crate) fn sync(tools: &Tools, base: Option<&str>) -> Result<(), String> {
    workspaces::keeping_fresh(tools, || sync_here(tools, base))
}

fn sync_here(tools: &Tools, base: Option<&str>) -> Result<(), String> {
    // Before the fetch: afterwards the remote bookmark has moved away
    // from the stack.
    let base = match base {
        Some(base) => Some(base.to_owned()),
        None => fork_branch(tools, &trunk_name(tools)?)?,
    };
    tools.jj_run(&["git", "fetch"])?;
    let dest = match base {
        Some(base) if resolves(tools, &at_origin(&base)) => at_origin(&base),
        Some(base) => {
            eprintln!("jjx: {base}@origin is gone, rebasing onto trunk()");
            "trunk()".to_owned()
        }
        None => "trunk()".to_owned(),
    };
    tools.jj_run(&["rebase", "-b", "@", "-d", &dest, "--skip-emptied"])
}

/// `jj pull`: fetch `target` (a bookmark or pull request number, by default
/// the closest bookmark not on trunk), track it, and put the local changes
/// on top of it.
/// Keeps the other workspaces fresh, like `sync`.
pub(crate) fn pull(tools: &Tools, target: Option<&str>) -> Result<(), String> {
    workspaces::keeping_fresh(tools, || pull_here(tools, target))
}

fn pull_here(tools: &Tools, target: Option<&str>) -> Result<(), String> {
    let trunk = trunk_name(tools)?;
    let name = match target {
        Some(t) if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) => pr_branch(tools, t)?,
        Some(t) => t.to_owned(),
        None => {
            let Some(name) = own_bookmarks(tools, "@", &trunk)?.into_iter().next() else {
                eprintln!("jjx: no branch below @, syncing with trunk");
                return sync_here(tools, None);
            };
            name
        }
    };
    let local = format!("bookmarks(exact:{})", quote(&name));
    // The local changes on the branch, by change ID: the fetch may rewrite
    // them when the remote branch was rewritten.
    let mine = if resolves(tools, &format!("{local} & ::@")) {
        lines(&log(
            tools,
            &format!("({local}..@) ~ ({DISCARDABLE})"),
            r#"change_id ++ "\n""#,
        )?)
    } else {
        Vec::new()
    };

    tools.jj_run(&["git", "fetch"])?;
    let remote = at_origin(&name);
    if !resolves(tools, &remote) {
        return Err(format!("{name} is not on origin"));
    }
    let pattern = format!("exact:{name}");
    let tracked = tools.jj(&[
        "bookmark",
        "list",
        "--all-remotes",
        &pattern,
        "-T",
        r#"if(remote == "origin" && tracked, "tracked\n")"#,
    ]);
    if tracked.is_err() || tracked.is_ok_and(|t| t.trim().is_empty()) {
        tools.jj_run(&["bookmark", "track", &remote])?;
    }
    let conflict = tools.jj(&[
        "bookmark",
        "list",
        &pattern,
        "-T",
        r#"if(conflict, "conflict")"#,
    ])?;
    if !conflict.trim().is_empty() {
        return Err(format!(
            "{name} has local changes and changes on origin; rebase yours onto {remote} \
             and set it: jj bookmark set {name} -r <change>"
        ));
    }

    if mine.is_empty() {
        if resolves(tools, &format!("@- & {local} & ({DISCARDABLE})-")) {
            eprintln!("jjx: already on {name}");
            Ok(())
        } else {
            tools.jj_run(&["new", &name])
        }
    } else {
        let changes: Vec<_> = mine.iter().map(|c| format!("change_id({c})")).collect();
        let roots = format!("roots({})", changes.join(" | "));
        tools.jj_run(&["rebase", "-s", &roots, "-d", &name, "--skip-emptied"])
    }
}

/// `jj tidy`: fetch and abandon the local changes that are already on
/// trunk, e.g. squash-merged. Finds them by rebasing all local stacks onto
/// trunk in an operation that is never integrated: the changes that become
/// empty there are merged, and so are divergent copies of trunk commits
/// with the same changes. Changes on top of merged ones move onto trunk,
/// everything else stays where it is. Then offers to remove the other
/// workspaces that hold nothing else; `confirm` asks. Conflicted bookmarks
/// get origin's version (see `force_origin`). `offline` skips the fetch; so does a fetch that cannot reach origin.
pub(crate) fn tidy(
    tools: &Tools,
    dry_run: bool,
    offline: bool,
    confirm: &mut dyn FnMut(&str) -> bool,
) -> Result<(), String> {
    fetch_unless(tools, offline)?;
    force_origin(tools, dry_run)?;
    track_pushed(tools, dry_run)?;
    // First, so that their files count and go along with the abandon.
    let (mut removable, others) = workspaces::snapshot_others(tools)?;
    let merged = merged(tools)?;
    forget_merged_conflicts(tools, merged.as_deref(), dry_run)?;
    removable.extend(workspaces::without_changes(
        tools,
        &others,
        merged.as_deref(),
    ));
    if let Some(merged) = merged {
        if dry_run {
            print!("{}", tools.jj(&["log", "-r", &merged])?);
        } else {
            onto_trunk(tools, &merged)?;
            tools.jj_run(&["abandon", &merged])?;
        }
    }
    let removed = workspaces::remove_confirmed(tools, &removable, dry_run, confirm);
    if !dry_run {
        workspaces::update_stale(tools, &others);
    }
    removed
}

/// `jj tidy --auto`: like `tidy`, but asks nothing and is stricter (see
/// `auto`): only what is unused for `idle`, and no change that stays moves.
pub(crate) fn tidy_auto(
    tools: &Tools,
    dry_run: bool,
    offline: bool,
    idle: Idle,
) -> Result<(), String> {
    // Not updated here: that replaces files someone may be editing.
    if let Err(e) = log(tools, "@", "") {
        return Err(if e.contains("stale") {
            format!(
                "the workspace it runs in is stale; look for unsaved edits there, then run \
                 jj workspace update-stale: {e}"
            )
        } else {
            e
        });
    }
    fetch_unless(tools, offline)?;
    force_origin(tools, dry_run)?;
    auto::clean(tools, dry_run, idle)
}

fn fetch_unless(tools: &Tools, offline: bool) -> Result<(), String> {
    if offline {
        eprintln!("jjx: offline: not fetching, trunk is as fetched last");
        return Ok(());
    }
    fetch_if_reachable(tools)
}

/// Set the conflicted bookmarks that origin has to origin's version. The
/// local versions stay in the repository, without the bookmark; it names
/// them.
fn force_origin(tools: &Tools, dry_run: bool) -> Result<(), String> {
    for conflict in conflicted_bookmarks(tools)? {
        let name = &conflict.name;
        let origin = at_origin(name);
        // One commit: not gone from origin.
        if !resolves(tools, &origin) {
            continue;
        }
        let local: Vec<_> = conflict
            .commits
            .iter()
            .filter(|commit| !resolves(tools, &format!("{commit} & {origin}")))
            .map(|commit| format!("{commit:.12}"))
            .collect();
        eprintln!(
            "jjx: bookmark {name} is conflicted: {} origin's; was also at {}",
            if dry_run { "would take" } else { "taking" },
            local.join(", ")
        );
        if !dry_run {
            tools.jj_run(&[
                "bookmark",
                "set",
                &quote(name),
                "-r",
                &origin,
                "--allow-backwards",
            ])?;
        }
    }
    Ok(())
}

/// Forget the conflicted bookmarks that origin no longer has when all their
/// commits are on trunk or in `merged` (a revset); name the others.
fn forget_merged_conflicts(
    tools: &Tools,
    merged: Option<&str>,
    dry_run: bool,
) -> Result<(), String> {
    for conflict in conflicted_bookmarks(tools)? {
        let name = &conflict.name;
        if resolves(tools, &at_origin(name)) {
            continue;
        }
        let unmerged = format!(
            "({}) ~ ::trunk() ~ ({})",
            conflict.commits.join(" | "),
            merged.unwrap_or("none()")
        );
        if !none(tools, &unmerged)? {
            eprintln!(
                "jjx: keeping conflicted bookmark {name}: not on origin, with unmerged changes"
            );
        } else if dry_run {
            eprintln!("jjx: would forget conflicted bookmark {name}: merged, not on origin");
        } else {
            tools.jj_run(&["bookmark", "forget", &format!("exact:{}", quote(name))])?;
        }
    }
    Ok(())
}

/// A conflicted local bookmark and the commits it may be at.
struct Conflicted {
    name: String,
    commits: Vec<String>,
}

fn conflicted_bookmarks(tools: &Tools) -> Result<Vec<Conflicted>, String> {
    let list = tools.jj(&[
        "bookmark",
        "list",
        "--conflicted",
        "-T",
        r#"if(conflict && !remote,
            added_targets.map(|c| c.commit_id()).join(",") ++ " " ++ stringify(name) ++ "\n")"#,
    ])?;
    Ok(lines(&list)
        .iter()
        .filter_map(|line| line.split_once(' '))
        .map(|(commits, name)| Conflicted {
            name: name.to_owned(),
            commits: commits.split(',').map(str::to_owned).collect(),
        })
        .collect())
}

/// `jj git fetch`, or nothing when origin cannot be reached, e.g. without
/// network: what was fetched last is still correct, only older.
fn fetch_if_reachable(tools: &Tools) -> Result<(), String> {
    // jj has shown its report already.
    match tools.jj_run_tee(&["git", "fetch"])? {
        (true, _) => Ok(()),
        (false, report) if unreachable(&report) => {
            eprintln!("jjx: origin unreachable: going on offline, trunk is as fetched last");
            Ok(())
        }
        (false, _) => Err("jj git fetch failed".to_owned()),
    }
}

/// Whether a failed fetch's report says that origin (or the proxy to it)
/// could not be reached, rather than e.g. that it refused the credentials.
/// Matches the wording of git, curl and ssh, which jj passes on: they
/// report it in no other way. Skips the `remote:` lines, which the server
/// writes. A proxy's refusal (`CONNECT tunnel failed, response 403`) is not
/// offline: it may be policy or credentials.
fn unreachable(report: &str) -> bool {
    const SIGNS: &[&str] = &[
        // curl's "Could not resolve host" and "... proxy", ssh's "... hostname".
        "could not resolve host",
        "could not resolve proxy",
        "resolving timed out",
        "temporary failure in name resolution",
        "name or service not known",
        "nodename nor servname provided",
        "network is unreachable",
        "no route to host",
        "connection refused",
        "connection timed out",
        "operation timed out",
        "failed to connect to",
        "could not connect to server",
        "couldn't connect to server",
    ];
    report
        .lines()
        .filter(|line| !line.trim_start().starts_with("remote:"))
        .map(str::to_lowercase)
        .any(|line| SIGNS.iter().any(|sign| line.contains(sign)))
}

/// Track the branches on origin that have a local bookmark at the same
/// commit, as after a plain `git push`. jj takes untracked ones for someone
/// else's: immutable, so tidy could neither rebase nor abandon them.
fn track_pushed(tools: &Tools, dry_run: bool) -> Result<(), String> {
    let refs = lines(&tools.jj(&[
        "bookmark",
        "list",
        "--all-remotes",
        "-T",
        r#"if(!conflict && normal_target && (!remote || (remote == "origin" && !tracked)),
            if(remote, "origin ", "local ") ++ normal_target.commit_id() ++ " " ++ stringify(name) ++ "\n")"#,
    ])?);
    let (local, untracked): (Vec<_>, Vec<_>) = refs.iter().partition(|r| r.starts_with("local "));
    for remote in untracked {
        let name_at = &remote["origin ".len()..];
        if !local.iter().any(|l| &l["local ".len()..] == name_at) {
            continue;
        }
        let (_, name) = name_at.split_once(' ').unwrap_or_default();
        let remote = at_origin(name);
        if dry_run {
            eprintln!("jjx: would track {name}@origin");
        } else {
            tools.jj_run(&["bookmark", "track", &remote])?;
        }
    }
    Ok(())
}

/// Move the changes on top of `merged` (a revset) that are not merged
/// themselves onto trunk, which holds what they build on. `jj abandon`
/// would put them on the merged changes' old parents, where changes to the
/// merged files conflict. They keep the other unmerged changes below them.
fn onto_trunk(tools: &Tools, merged: &str) -> Result<(), String> {
    // By commit ID, which a change ID is not: it may also name a divergent
    // twin. No root descends from another, so rebasing one keeps the
    // others' IDs.
    let roots = lines(&log(
        tools,
        &format!("roots(({merged}):: ~ ({merged}))"),
        r#"commit_id ++ "\n""#,
    )?);
    for root in &roots {
        let dest = format!("heads((::{root}- ~ ::trunk() ~ ({merged})) | trunk())");
        tools.jj_run(&["rebase", "-s", root, "-d", &dest])?;
    }
    Ok(())
}

/// The local changes that are already on trunk, as a revset of their
/// mutable commits, or `None` when there are none. By change ID, which
/// stays when `onto_trunk` rewrites them; `& mutable()`, as the change ID
/// of a divergent copy also names its twin on trunk.
fn merged(tools: &Tools) -> Result<Option<String>, String> {
    let local = lines(&log(tools, LOCAL, r#"change_id ++ "\n""#)?);
    if local.is_empty() {
        eprintln!("jjx: no local changes");
        return Ok(None);
    }
    let mut merged = emptied_on_trunk(tools, &local)?;
    let copies = copies_of_trunk(tools, &merged)?;
    merged.extend(copies);
    if merged.is_empty() {
        eprintln!("jjx: nothing merged");
        return Ok(None);
    }
    let changes: Vec<_> = merged.iter().map(|c| format!("change_id({c})")).collect();
    Ok(Some(format!("({}) & mutable()", changes.join(" | "))))
}

/// Of the `local` change IDs, those whose changes are all empty when
/// rebased onto trunk, e.g. squash-merged. Rebases all local stacks onto
/// trunk in an operation that is never integrated.
fn emptied_on_trunk(tools: &Tools, local: &[String]) -> Result<Vec<String>, String> {
    // Not `trunk()..mutable()`: that holds the immutable commits below
    // mutable ones, e.g. someone else's branch under a working copy, and
    // jj refuses to rebase them.
    let report = tools.jj_stderr(&[
        "--no-integrate-operation",
        "rebase",
        "-s",
        &format!("roots({LOCAL})"),
        "-d",
        "trunk()",
        "--skip-emptied",
    ])?;
    // No operation when all stacks are on trunk already.
    if report.lines().any(|l| l == "Nothing changed.") {
        return Ok(Vec::new());
    }
    let op = report
        .lines()
        .filter(|l| l.starts_with("Operation left uncommitted"))
        .find_map(|l| l.rsplit(' ').next())
        .ok_or_else(|| format!("no operation ID in jj's output: {report}"))?;
    let after = lines(&tools.jj(&[
        "--at-op",
        op,
        "log",
        "--no-graph",
        "-r",
        "mutable()",
        "-T",
        r#"change_id ++ "\n""#,
    ])?);
    Ok(local
        .iter()
        .filter(|c| !after.contains(c))
        .cloned()
        .collect())
}

/// The changes whose local commits are all copies of a commit on trunk:
/// divergent, with the same diff as their twin there. jj leaves them e.g.
/// when it reconciles concurrent operations. The rebase onto trunk misses
/// those whose lines trunk changed since: there they conflict. Skips the
/// changes in `merged`, found so already.
fn copies_of_trunk(tools: &Tools, merged: &[String]) -> Result<Vec<String>, String> {
    let copies = lines(&log(
        tools,
        &format!("({LOCAL}) & divergent()"),
        r#"change_id ++ " " ++ commit_id ++ "\n""#,
    )?);
    let mut by_change: Vec<(&str, Vec<&str>)> = Vec::new();
    for (change, commit) in copies.iter().filter_map(|l| l.split_once(' ')) {
        match by_change.iter_mut().find(|(c, _)| *c == change) {
            Some((_, commits)) => commits.push(commit),
            None => by_change.push((change, vec![commit])),
        }
    }
    let mut copies = Vec::new();
    for (change, commits) in by_change {
        if merged.iter().any(|m| m == change) {
            continue;
        }
        let twins = lines(&log(
            tools,
            &format!("change_id({change}) & ::trunk()"),
            r#"commit_id ++ "\n""#,
        )?);
        if twins.is_empty() {
            continue;
        }
        let mut same = true;
        for commit in &commits {
            let mut matched = false;
            for twin in &twins {
                let diff =
                    tools.jj(&["interdiff", "--from", twin, "--to", commit, "--name-only"])?;
                if diff.trim().is_empty() {
                    matched = true;
                    break;
                }
            }
            if !matched {
                eprintln!(
                    "jjx: keeping {commit:.12}: a copy of a trunk commit with other changes \
                     (jj interdiff --from {:.12} --to {commit:.12})",
                    twins[0]
                );
                same = false;
            }
        }
        if same {
            copies.push(change.to_owned());
        }
    }
    Ok(copies)
}

/// The nearest pushable commit as a revset of its commit ID.
fn pushable(tools: &Tools) -> Result<String, String> {
    match lines(&log(tools, PUSHABLE, r#"commit_id ++ "\n""#)?).as_slice() {
        [one] => Ok(one.clone()),
        [] => Err("nothing to push: describe the change first (jj describe)".into()),
        _ => Err("several heads to push below @; check out one of them".into()),
    }
}

/// The change's own bookmarks: the closest ones at or below `rev` that are
/// not on trunk, except trunk's. A bookmark on trunk or behind it is a
/// merged branch or someone else's, left over locally: never move it.
fn own_bookmarks(tools: &Tools, rev: &str, trunk: &str) -> Result<Vec<String>, String> {
    let names = lines(&log(
        tools,
        &format!("heads(::{rev} & bookmarks() ~ ::trunk())"),
        NAMES,
    )?);
    Ok(names.into_iter().filter(|n| n != trunk).collect())
}

/// What `jj push` takes without a bookmark of its own below `target`:
/// trunk's bookmark, `trunk`, when it is the closest bookmark and alone on
/// its commit. Another bookmark there, such as a branch just made on trunk
/// or a merged one, stops it: the change may be meant for that branch,
/// and trunk's must not move by mistake.
fn trunk_fallback(tools: &Tools, target: &str, trunk: String) -> Result<String, String> {
    let closest = format!("heads(::{target} & bookmarks() ~ ::trunk()-)");
    let names = lines(&log(tools, &closest, NAMES)?);
    let others: Vec<_> = names.iter().filter(|n| **n != trunk).collect();
    match others.as_slice() {
        [] if names.contains(&trunk) => Ok(trunk),
        [] => Err("no bookmark below the change; name one: jj push -b <name>".into()),
        [one] => Err(format!(
            "bookmark {one} is on trunk: jj pr for a new branch, or jj push -b {one} if {one} is new"
        )),
        several => Err(format!(
            "bookmarks {} are on trunk: jj pr for a new branch, or jj push -b <name> if it is new",
            several
                .iter()
                .map(|n| n.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// The trunk bookmark's name: from the `trunk()` alias when it names one,
/// else the main, master or trunk bookmark at `trunk()`.
fn trunk_name(tools: &Tools) -> Result<String, String> {
    if let Ok(alias) = tools.jj(&["config", "get", r#"revset-aliases."trunk()""#])
        && let Some(name) = alias.trim().strip_suffix("@origin")
        && !name.contains(['(', ')', ' ', '|'])
    {
        return Ok(name.trim_matches('"').to_owned());
    }
    let names = lines(&log(tools, "trunk()", ORIGIN_NAMES)?);
    ["main", "master", "trunk"]
        .into_iter()
        .find(|n| names.iter().any(|m| m == n))
        .map(str::to_owned)
        .or_else(|| names.into_iter().next())
        .ok_or_else(|| "trunk() has no bookmark on origin".to_owned())
}

/// The open pull request of branch `name`: its URL.
fn open_pr(tools: &Tools, repo: &str, name: &str) -> Result<Option<String>, String> {
    let open = tools.gh(&[
        "pr", "list", "--repo", repo, "--head", name, "--state", "open", "--json", "url",
    ])?;
    first_url(&open)
}

/// What `jj pr` says before it moves `bookmark` up, which puts the changes
/// on top into its open pull request at `url`. New branches start with
/// `prefix` (`CONVENTIONS_BRANCH_PREFIX`).
fn joins_open_pr(bookmark: &str, url: &str, prefix: &str) -> String {
    format!(
        "adding the changes on top of bookmark {bookmark} to its open pull request {url}; \
         for a pull request of their own, stacked on it: jj pr -b {prefix}<name>"
    )
}

/// The base of a pull request for bookmark `head` at `rev` in a stack of
/// pull requests: the closest bookmark on a change below `rev` that has an
/// open pull request. Not trunk, and not bookmarks behind it. Others are
/// no base: a branch without a pull request, or a merged one that is still
/// on origin.
fn branch_below(
    tools: &Tools,
    repo: &str,
    rev: &str,
    head: &str,
    trunk: &str,
) -> Result<Option<String>, String> {
    let below = format!("::{rev}- & bookmarks() ~ ::trunk()");
    // Newest first.
    for name in lines(&log(tools, &below, NAMES)?) {
        if name != head && name != trunk && open_pr(tools, repo, &name)?.is_some() {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

/// The branch on origin the stack forked from, when it is not trunk.
fn fork_branch(tools: &Tools, trunk: &str) -> Result<Option<String>, String> {
    let names = lines(&log(tools, FORK_POINT, ORIGIN_NAMES)?);
    if names.iter().any(|n| n == trunk) {
        return Ok(None);
    }
    Ok(names.into_iter().next())
}

/// The head branch of pull request `number`, which must be in this repository.
fn pr_branch(tools: &Tools, number: &str) -> Result<String, String> {
    let repo = github_repo(tools)?;
    let json = tools.gh(&[
        "pr",
        "view",
        number,
        "--repo",
        &repo,
        "--json",
        "headRefName,isCrossRepository",
    ])?;
    let value: serde_json::Value =
        serde_json::from_str(&json).map_err(|e| format!("gh pr view: {e}"))?;
    if value["isCrossRepository"].as_bool() == Some(true) {
        return Err(format!(
            "pull request {number} comes from a fork; not supported"
        ));
    }
    value["headRefName"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("gh pr view {number}: no headRefName"))
}

/// `HOST/OWNER/REPO` of origin, for `gh --repo`: gh needs no git checkout
/// then. `GH_REPO` overrides it, as it does for gh.
fn github_repo(tools: &Tools) -> Result<String, String> {
    if let Some(repo) = tools.var("GH_REPO").filter(|r| !r.is_empty()) {
        return repo
            .into_string()
            .map_err(|_| "GH_REPO is not UTF-8".to_owned());
    }
    let remotes = tools.jj(&["git", "remote", "list"])?;
    let url = remotes
        .lines()
        .find_map(|l| l.strip_prefix("origin "))
        .ok_or("no remote origin")?;
    repo_of_url(url.trim())
}

fn repo_of_url(url: &str) -> Result<String, String> {
    let parsed = gix_url::parse(url).map_err(|e| format!("remote url {url}: {e}"))?;
    let host = parsed
        .host()
        .ok_or_else(|| format!("remote url {url}: no host"))?;
    let path = parsed.path.to_string();
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    Ok(format!("{host}/{path}"))
}

fn first_url(json: &str) -> Result<Option<String>, String> {
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("gh pr list: {e}"))?;
    Ok(value[0]["url"].as_str().map(str::to_owned))
}

/// Pull request title and body from the descriptions of its commits, oldest
/// first, separated by NUL: one commit gives its message, several the first
/// line of the oldest and a list of all.
fn title_and_body(descriptions: &str) -> (String, String) {
    let messages: Vec<_> = descriptions
        .split('\0')
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .collect();
    let first_line = |m: &str| m.lines().next().unwrap_or_default().to_owned();
    match messages.as_slice() {
        [] => (String::new(), String::new()),
        [one] => {
            let (title, body) = one.split_once('\n').unwrap_or((one, ""));
            (title.trim().to_owned(), body.trim().to_owned())
        }
        [oldest, ..] => (
            first_line(oldest),
            messages
                .iter()
                .map(|m| format!("- {}", first_line(m)))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    }
}

fn log(tools: &Tools, revset: &str, template: &str) -> Result<String, String> {
    tools.jj(&["log", "--no-graph", "-r", revset, "-T", template])
}

fn log_reversed(tools: &Tools, revset: &str, template: &str) -> Result<String, String> {
    tools.jj(&[
        "log",
        "--no-graph",
        "--reversed",
        "-r",
        revset,
        "-T",
        template,
    ])
}

fn resolves(tools: &Tools, revset: &str) -> bool {
    log(tools, revset, r#""x""#).is_ok_and(|out| !out.is_empty())
}

/// Whether `revset` is empty; unlike `!resolves`, an error when jj fails:
/// for what decides whether something may go.
fn none(tools: &Tools, revset: &str) -> Result<bool, String> {
    log(tools, revset, r#""x""#).map(|out| out.is_empty())
}

fn lines(out: &str) -> Vec<String> {
    out.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `name@origin` as a revset.
fn at_origin(name: &str) -> String {
    format!("{}@origin", quote(name))
}

/// A revset string literal.
fn quote(s: &str) -> String {
    serde_json::Value::from(s).to_string()
}

mod auto;
mod direnv;
mod workspaces;

pub(crate) use auto::Idle;
pub(crate) use workspaces::{wr, wt};

#[cfg(test)]
mod tests;
