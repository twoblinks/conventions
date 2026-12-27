//! The commands on real repositories: a bare git repository as origin and
//! jj clones of it, with a fake `gh` that logs its arguments. Its open
//! pull requests: `open-<head>.json` for one branch, `open.json` for all.

use super::*;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The repository for `gh --repo`; origin is a local path.
const GH_REPO: &str = "github.com/owner/repo";

const FAKE_GH: &str = r#"#!/bin/sh
d=$(dirname "$0")
printf '%s\n' "$@" > "$d/gh-$1-$2"
case "$1 $2" in
  "pr list")
    head=
    while [ $# -gt 1 ]; do
      [ "$1" = --head ] && head=$2
      shift
    done
    cat "$d/open-$head.json" 2>/dev/null || cat "$d/open.json" 2>/dev/null || echo '[]' ;;
  "pr create") echo https://github.com/owner/repo/pull/1 ;;
  "pr view") echo '{"headRefName":"feat","isCrossRepository":false}' ;;
esac
"#;

struct Fixture {
    tmp: tempfile::TempDir,
}

impl Fixture {
    /// Origin with one commit on `main`.
    fn new() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir(root.join("home")).unwrap();
        let gh = root.join("gh");
        fs::write(&gh, FAKE_GH).unwrap();
        cmd(root, "chmod", &["+x", gh.to_str().unwrap()]);
        cmd(
            root,
            "git",
            &["init", "-q", "--bare", "-b", "main", "origin.git"],
        );
        let fixture = Fixture { tmp };
        let seed = fixture.clone("seed");
        seed.write("a", "a");
        seed.jj(&["commit", "-m", "init"]);
        seed.jj(&["bookmark", "create", "main", "-r", "@-"]);
        seed.jj(&["git", "push", "-b", "main"]);
        fixture
    }

    fn path(&self) -> &Path {
        self.tmp.path()
    }

    fn clone(&self, name: &str) -> Repo {
        let root = self.path();
        let tools = Tools {
            dir: root.to_path_buf(),
            env: [
                ("HOME", root.join("home")),
                ("XDG_CONFIG_HOME", root.join("home")),
                ("JJ_CONFIG", PathBuf::new()),
                ("GIT_CONFIG_GLOBAL", PathBuf::from("/dev/null")),
                ("GIT_CONFIG_NOSYSTEM", "1".into()),
            ]
            .into_iter()
            .map(|(k, v)| (k.into(), v.into_os_string()))
            .chain(
                [
                    ("JJ_USER", "Test"),
                    ("JJ_EMAIL", "test@example.com"),
                    ("GH_REPO", GH_REPO),
                    ("CONVENTIONS_BRANCH_PREFIX", ""),
                ]
                .map(|(k, v)| (k.into(), v.into())),
            )
            .collect(),
            gh: root.join("gh").into_os_string(),
        };
        tools.jj(&["git", "clone", "origin.git", name]).unwrap();
        Repo {
            tools: Tools {
                dir: root.join(name),
                ..tools
            },
        }
    }

    /// Arguments of the last `gh <a> <b>` call, one per line.
    fn gh_args(&self, a: &str, b: &str) -> String {
        fs::read_to_string(self.path().join(format!("gh-{a}-{b}"))).unwrap_or_default()
    }

    /// Subjects on origin's `branch`, newest first.
    fn origin_log(&self, branch: &str) -> Vec<String> {
        lines(&cmd(
            &self.path().join("origin.git"),
            "git",
            &["log", "--format=%s", branch],
        ))
    }
}

struct Repo {
    tools: Tools,
}

impl Repo {
    fn jj(&self, args: &[&str]) -> String {
        self.tools
            .jj(args)
            .unwrap_or_else(|e| panic!("in {}: {e}", self.tools.dir.display()))
    }

    fn write(&self, file: &str, content: &str) {
        fs::write(self.tools.dir.join(file), content).unwrap();
    }

    /// A described change with a new file, and an empty change on top.
    fn change(&self, file: &str, message: &str) {
        self.write(file, file);
        self.jj(&["commit", "-m", message]);
    }

    /// Workspace `name` from `jj wt`, new on `rev` when there is none.
    fn workspace(&self, name: &str, rev: Option<&str>) -> Repo {
        Repo {
            tools: Tools {
                dir: workspaces::wt_dir(&self.tools, Some(name), rev).unwrap(),
                env: self.tools.env.clone(),
                gh: self.tools.gh.clone(),
            },
        }
    }

    /// `description | bookmarks` of the ancestors of `@`, newest first,
    /// without the root.
    fn graph(&self) -> Vec<String> {
        let out = self.jj(&[
            "log",
            "--no-graph",
            "-r",
            "::@ ~ root()",
            "-T",
            r#"description.first_line() ++ " | " ++ local_bookmarks.map(|b| b.name()).join(",") ++ "\n""#,
        ]);
        out.lines().map(|l| l.trim().to_owned()).collect()
    }
}

fn cmd(dir: &Path, program: &str, args: &[&str]) -> String {
    let output = std::process::Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn on_and_push_to_trunk() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    assert_eq!(
        push(&w.tools, None).unwrap_err(),
        "nothing to push: describe the change first (jj describe)"
    );
    w.change("b", "Add b");
    assert_eq!(push(&w.tools, None).unwrap(), "main");
    assert_eq!(f.origin_log("main"), ["Add b", "init"]);
}

#[test]
fn push_named_bookmark_and_its_next_change() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    push(&w.tools, Some("feat")).unwrap();
    w.change("c", "Add c");
    assert_eq!(push(&w.tools, None).unwrap(), "feat");
    assert_eq!(f.origin_log("feat"), ["Add c", "Add b", "init"]);
    assert_eq!(f.origin_log("main"), ["init"]);
}

#[test]
fn push_takes_the_topmost_bookmark_and_refuses_several() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    push(&w.tools, Some("base")).unwrap();
    w.change("c", "Add c");
    push(&w.tools, Some("feat")).unwrap();
    // A stack of branches: the topmost one moves.
    w.change("d", "Add d");
    assert_eq!(push(&w.tools, None).unwrap(), "feat");
    assert_eq!(f.origin_log("base"), ["Add b", "init"]);
    // Two bookmarks on the same change: which one is unclear.
    w.jj(&["bookmark", "create", "other", "-r", "feat"]);
    w.change("e", "Add e");
    assert_eq!(
        push(&w.tools, None).unwrap_err(),
        "several bookmarks below the change (feat, other); pick one: jj push -b <name>"
    );
    assert_eq!(push(&w.tools, Some("other")).unwrap(), "other");
}

#[test]
fn pr_creates_bookmark_and_pull_request() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.write("b", "b");
    w.jj(&["describe", "-m", "Add b\n\nBecause."]);
    pr(&w.tools, None, &["--draft".to_owned()]).unwrap();
    let args = f.gh_args("pr", "create");
    let head = args.lines().skip_while(|l| *l != "--head").nth(1).unwrap();
    assert!(head.starts_with("push-"), "{args}");
    assert!(args.contains("--repo\ngithub.com/owner/repo\n"), "{args}");
    assert!(
        args.contains("--base\nmain\n--title\nAdd b\n--body\nBecause.\n--draft"),
        "{args}"
    );
    assert_eq!(f.origin_log(head), ["Add b", "init"]);

    // Once it is open, a new change on top goes to the same bookmark.
    fs::write(f.path().join("open.json"), r#"[{"url":"u1"}]"#).unwrap();
    fs::remove_file(f.path().join("gh-pr-create")).unwrap();
    w.jj(&["new"]);
    w.change("c", "Add c");
    pr(&w.tools, None, &[]).unwrap();
    assert_eq!(f.gh_args("pr", "create"), "");
    assert_eq!(f.origin_log(head), ["Add c", "Add b", "init"]);
}

#[test]
fn pr_notice_names_the_stacked_pull_request() {
    assert_eq!(
        joins_open_pr("feat", "u1", ""),
        "adding the changes on top of bookmark feat to its open pull request u1; \
         for a pull request of their own, stacked on it: jj pr -b <name>"
    );
    assert!(joins_open_pr("feat", "u1", "jdoe/").ends_with(": jj pr -b jdoe/<name>"));
}

#[test]
fn pr_names_bookmark_with_prefix() {
    let f = Fixture::new();
    let mut w = f.clone("w");
    w.tools
        .env
        .push(("CONVENTIONS_BRANCH_PREFIX".into(), "jdoe/".into()));
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    pr(&w.tools, None, &[]).unwrap();
    let args = f.gh_args("pr", "create");
    let head = args.lines().skip_while(|l| *l != "--head").nth(1).unwrap();
    assert!(head.starts_with("jdoe/push-"), "{args}");
    assert_eq!(f.origin_log(head), ["Add b", "init"]);
}

#[test]
fn pr_skips_merged_bookmarks_behind_trunk() {
    let f = Fixture::new();
    let w = f.clone("w");
    // A merged branch left over locally, with an untracked main next to it.
    w.jj(&["bookmark", "create", "old", "-r", "main"]);
    w.jj(&["bookmark", "untrack", "main@origin"]);
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("x", "Upstream");
    push(&other.tools, None).unwrap();

    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    assert!(push(&w.tools, None).is_err());
    pr(&w.tools, None, &[]).unwrap();
    let args = f.gh_args("pr", "create");
    assert!(args.contains("--head\npush-"), "{args}");
    assert_eq!(w.graph()[2], "Upstream |");
}

#[test]
fn pr_push_and_pull_skip_bookmarks_on_trunk() {
    let f = Fixture::new();
    let w = f.clone("w");
    // Someone else's local bookmark on trunk itself, never pushed.
    w.jj(&["bookmark", "create", "stray", "-r", "main"]);
    on(&w.tools, None).unwrap();
    // On trunk, `jj pull` has no branch of its own to pull.
    pull(&w.tools, None).unwrap();
    w.change("b", "Add b");
    pr(&w.tools, None, &[]).unwrap();
    let args = f.gh_args("pr", "create");
    assert!(args.contains("--head\npush-"), "{args}");
    assert!(resolves(&w.tools, "stray & trunk()"), "{:?}", w.graph());
    assert!(!resolves(&w.tools, "stray@origin"));

    // `jj push` moves neither: it names the bookmark on trunk.
    let w = f.clone("w2");
    w.jj(&["bookmark", "create", "stray", "-r", "main"]);
    on(&w.tools, None).unwrap();
    w.change("c", "Add c");
    assert_eq!(
        push(&w.tools, None).unwrap_err(),
        "bookmark stray is on trunk: jj pr for a new branch, or jj push -b stray if stray is new"
    );
    assert_eq!(f.origin_log("main"), ["init"]);
    assert!(resolves(&w.tools, "stray & main & trunk()"));
    assert!(!resolves(&w.tools, "stray@origin"));
}

#[test]
fn push_names_a_new_branch_on_trunk() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    // A branch made on trunk before its first change, as `git switch -c`.
    w.jj(&["bookmark", "create", "feat", "-r", "@-"]);
    w.change("b", "Add b");
    assert_eq!(
        push(&w.tools, None).unwrap_err(),
        "bookmark feat is on trunk: jj pr for a new branch, or jj push -b feat if feat is new"
    );
    assert!(resolves(&w.tools, "main & trunk()"));
    assert_eq!(f.origin_log("main"), ["init"]);
    w.jj(&["bookmark", "create", "other", "-r", "main"]);
    assert_eq!(
        push(&w.tools, None).unwrap_err(),
        "bookmarks feat, other are on trunk: jj pr for a new branch, or jj push -b <name> if it is new"
    );
    assert_eq!(push(&w.tools, Some("feat")).unwrap(), "feat");
    assert_eq!(f.origin_log("feat"), ["Add b", "init"]);
    // From then on, it is the change's own.
    w.change("c", "Add c");
    assert_eq!(push(&w.tools, None).unwrap(), "feat");
}

#[test]
fn pr_on_stacked_branch_targets_it() {
    let f = Fixture::new();
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("x", "Base");
    push(&other.tools, Some("base")).unwrap();
    let w = f.clone("w");
    on(&w.tools, Some("base")).unwrap();
    w.change("b", "Add b");
    pr(&w.tools, Some("feat"), &[]).unwrap();
    let args = f.gh_args("pr", "create");
    assert!(args.contains("--head\nfeat\n--base\nbase\n"), "{args}");
}

#[test]
fn pr_with_new_bookmark_on_open_pull_request_stacks() {
    let f = Fixture::new();
    let w = on_open_pull_request(&f);

    // A change on top with a bookmark of its own: a second pull request
    // against the first one's branch, which stays where it is.
    w.jj(&["describe", "-r", "@-", "-m", "Add c\n\nOn top."]);
    pr(&w.tools, Some("second"), &["--draft".to_owned()]).unwrap();
    let args = f.gh_args("pr", "create");
    assert!(
        args.contains("--head\nsecond\n--base\nfirst\n--title\nAdd c\n--body\nOn top.\n--draft"),
        "{args}"
    );
    assert_eq!(f.origin_log("first"), ["Add b", "init"]);
    assert_eq!(f.origin_log("second"), ["Add c", "Add b", "init"]);
    assert_eq!(
        w.graph()[1..],
        ["Add c | second", "Add b | first", "init | main"]
    );

    // More changes go to the topmost pull request, and a third one's base
    // is the second.
    fs::write(f.path().join("open-second.json"), r#"[{"url":"u2"}]"#).unwrap();
    fs::remove_file(f.path().join("gh-pr-create")).unwrap();
    w.change("d", "Add d");
    pr(&w.tools, None, &[]).unwrap();
    assert_eq!(f.gh_args("pr", "create"), "");
    assert_eq!(f.origin_log("second"), ["Add d", "Add c", "Add b", "init"]);
    assert_eq!(f.origin_log("first"), ["Add b", "init"]);
    w.change("e", "Add e");
    pr(&w.tools, Some("third"), &[]).unwrap();
    let args = f.gh_args("pr", "create");
    assert!(args.contains("--head\nthird\n--base\nsecond\n"), "{args}");
}

/// `main`, a change with the bookmark `first` and its open pull request,
/// and a change `Add c` on top.
fn on_open_pull_request(f: &Fixture) -> Repo {
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    pr(&w.tools, Some("first"), &[]).unwrap();
    fs::write(f.path().join("open-first.json"), r#"[{"url":"u1"}]"#).unwrap();
    fs::remove_file(f.path().join("gh-pr-create")).unwrap();
    w.change("c", "Add c");
    w
}

#[test]
fn pr_base_is_the_closest_bookmark_with_an_open_pull_request() {
    let f = Fixture::new();
    let w = on_open_pull_request(&f);
    // On the same change as `first`: one that sorts before it, pushed but
    // without a pull request, and a local one. Above them a pushed branch
    // whose pull request is not open (merged or closed).
    w.jj(&["bookmark", "create", "a-pushed", "a-local", "-r", "first"]);
    w.jj(&["git", "push", "-b", "a-pushed"]);
    w.jj(&["bookmark", "create", "closed", "-r", "@-"]);
    w.jj(&["git", "push", "-b", "closed"]);
    w.change("d", "Add d");
    pr(&w.tools, Some("second"), &[]).unwrap();
    let args = f.gh_args("pr", "create");
    assert!(
        args.contains("--head\nsecond\n--base\nfirst\n--title\nAdd c\n--body\n- Add c\n- Add d\n"),
        "{args}"
    );
}

#[test]
fn pr_base_without_open_pull_request_below_is_trunk() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    w.jj(&["bookmark", "create", "local", "-r", "@-"]);
    // Pushed, without a pull request.
    push(&w.tools, Some("merged")).unwrap();
    w.change("c", "Add c");
    pr(&w.tools, Some("feat"), &[]).unwrap();
    let args = f.gh_args("pr", "create");
    assert!(args.contains("--head\nfeat\n--base\nmain\n"), "{args}");
}

#[test]
fn pr_refuses_a_base_that_differs_from_origin() {
    let f = Fixture::new();
    let w = on_open_pull_request(&f);
    w.jj(&["describe", "-r", "first", "-m", "Add b, reworded"]);
    assert_eq!(
        pr(&w.tools, Some("second"), &[]).unwrap_err(),
        "bookmark first, the base of the pull request, differs from origin's: the pull \
         request would show its changes too. Push it first: jj git push -b first"
    );
    // Before it pushed or made the bookmark.
    assert_eq!(f.gh_args("pr", "create"), "");
    assert!(!resolves(&w.tools, "second@origin"));
    assert_eq!(w.graph()[1], "Add c |");

    w.jj(&["git", "push", "-b", "first"]);
    pr(&w.tools, Some("second"), &[]).unwrap();
    let args = f.gh_args("pr", "create");
    assert!(
        args.contains("--head\nsecond\n--base\nfirst\n--title\nAdd c\n--body\n\n"),
        "{args}"
    );
    assert_eq!(f.origin_log("first"), ["Add b, reworded", "init"]);
}

#[test]
fn pr_refuses_a_given_base_that_differs_from_origin() {
    let f = Fixture::new();
    let w = on_open_pull_request(&f);
    w.jj(&["describe", "-r", "first", "-m", "Add b, reworded"]);
    let gh_args = ["--base", "first"].map(str::to_owned);
    assert_eq!(
        pr(&w.tools, Some("second"), &gh_args).unwrap_err(),
        "bookmark first, the base of the pull request, differs from origin's: the pull \
         request would show its changes too. Push it first: jj git push -b first"
    );
    assert_eq!(f.gh_args("pr", "create"), "");
    assert!(!resolves(&w.tools, "second@origin"));

    w.jj(&["git", "push", "-b", "first"]);
    pr(&w.tools, Some("second"), &gh_args).unwrap();
    let args = f.gh_args("pr", "create");
    assert!(
        args.contains("--head\nsecond\n--title\nAdd c\n--body\n\n--base\nfirst\n"),
        "{args}"
    );
}

#[test]
fn pr_bookmark_moves_only_with_changes_on_top() {
    let f = Fixture::new();
    let w = f.clone("w");
    let bookmark = |name| {
        let target = pushable(&w.tools).unwrap();
        pr_bookmark(&w.tools, &target, "main", name).unwrap()
    };
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    // A new bookmark, generated or named, moves none.
    assert!(matches!(bookmark(None), (name, false) if name.starts_with("push-")));
    assert_eq!(bookmark(Some("feat")), ("feat".to_owned(), false));
    pr(&w.tools, Some("feat"), &[]).unwrap();
    // Nothing new: `jj pr` again has nothing to say.
    assert_eq!(bookmark(None), ("feat".to_owned(), false));
    // A change on top: it moves `feat`, which the notice is for. Not when
    // the bookmark is named.
    w.change("c", "Add c");
    assert_eq!(bookmark(None), ("feat".to_owned(), true));
    assert_eq!(bookmark(Some("feat")), ("feat".to_owned(), false));
    assert_eq!(bookmark(Some("other")), ("other".to_owned(), false));
}

#[test]
fn pr_leaves_the_base_to_gh_args() {
    let f = Fixture::new();
    for base in [
        &["--base", "main"][..],
        &["-B", "main"],
        &["--base=main"],
        &["-Bmain"],
    ] {
        assert_eq!(
            base_arg(&base.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>()).as_deref(),
            Some("main"),
            "{base:?}"
        );
    }
    assert_eq!(base_arg(&["--draft".to_owned()]), None);

    let w = on_open_pull_request(&f);
    // Not stacked on `first`: against main, with both changes.
    let gh_args = ["--draft", "--base", "main"].map(str::to_owned);
    pr(&w.tools, Some("second"), &gh_args).unwrap();
    let args = f.gh_args("pr", "create");
    assert!(
        args.contains(
            "--head\nsecond\n--title\nAdd b\n--body\n- Add b\n- Add c\n--draft\n--base\nmain\n"
        ),
        "{args}"
    );
}

#[test]
fn sync_after_push_rebases_onto_trunk() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    push(&w.tools, Some("feat")).unwrap();
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("x", "Upstream");
    push(&other.tools, None).unwrap();

    sync(&w.tools, None).unwrap();
    assert_eq!(
        w.graph(),
        ["|", "Add b | feat", "Upstream | main", "init |"]
    );
}

#[test]
fn sync_drops_merged_changes() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    push(&w.tools, Some("feat")).unwrap();
    // Squash-merged: the same change lands on main as another commit.
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("b", "Add b (#1)");
    push(&other.tools, None).unwrap();

    sync(&w.tools, None).unwrap();
    assert_eq!(w.graph(), ["|", "Add b (#1) | feat,main", "init |"]);

    // The merged branch is on trunk now: the next change goes neither to
    // it nor to trunk without being named.
    w.change("c", "Add c");
    assert_eq!(
        push(&w.tools, None).unwrap_err(),
        "bookmark feat is on trunk: jj pr for a new branch, or jj push -b feat if feat is new"
    );
    assert_eq!(f.origin_log("main"), ["Add b (#1)", "init"]);
    assert_eq!(f.origin_log("feat"), ["Add b", "init"]);
    // `jj pr` starts a new branch for it.
    pr(&w.tools, None, &[]).unwrap();
    let args = f.gh_args("pr", "create");
    assert!(args.contains("--head\npush-"), "{args}");
    assert_eq!(f.origin_log("feat"), ["Add b", "init"]);
}

#[test]
fn sync_keeps_other_workspaces_fresh() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    // On top of the stack, with an edit not snapshotted yet.
    let ws = w.workspace("ws", Some("@-"));
    ws.write("c", "c");
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("x", "Upstream");
    push(&other.tools, None).unwrap();

    sync(&w.tools, None).unwrap();
    // Not stale, else jj fails; the edit went along.
    assert_eq!(ws.graph(), ["|", "Add b |", "Upstream | main", "init |"]);
    assert_eq!(ws.jj(&["diff", "--name-only"]), "c\n");
}

#[test]
fn sync_follows_the_branch_it_forked_from() {
    let f = Fixture::new();
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("x", "Base");
    push(&other.tools, Some("base")).unwrap();
    let w = f.clone("w");
    on(&w.tools, Some("base")).unwrap();
    w.change("b", "Add b");
    other.change("y", "Base 2");
    push(&other.tools, None).unwrap();

    sync(&w.tools, None).unwrap();
    assert_eq!(
        w.graph(),
        ["|", "Add b |", "Base 2 |", "Base |", "init | main"]
    );
}

#[test]
fn pull_branch_and_updates() {
    let f = Fixture::new();
    let author = f.clone("author");
    on(&author.tools, None).unwrap();
    author.change("b", "Add b");
    push(&author.tools, Some("feat")).unwrap();

    // Check out the pull request's branch by its number.
    let w = f.clone("w");
    pull(&w.tools, Some("7")).unwrap();
    assert!(f.gh_args("pr", "view").starts_with("pr\nview\n7\n"));
    assert_eq!(w.graph(), ["|", "Add b | feat", "init | main"]);
    pull(&w.tools, None).unwrap();
    assert_eq!(w.graph(), ["|", "Add b | feat", "init | main"]);

    // New commits on the branch, local ones on top.
    author.change("c", "Add c");
    push(&author.tools, None).unwrap();
    w.change("d", "Local d");
    pull(&w.tools, None).unwrap();
    assert_eq!(
        w.graph(),
        ["|", "Local d |", "Add c | feat", "Add b |", "init | main"]
    );

    // The branch rewritten: the local change moves without the old commits.
    author.jj(&["describe", "-r", "feat", "-m", "Add c, reworded"]);
    author.jj(&["git", "push", "-b", "feat"]);
    pull(&w.tools, None).unwrap();
    assert_eq!(
        w.graph(),
        [
            "|",
            "Local d |",
            "Add c, reworded | feat",
            "Add b |",
            "init | main"
        ]
    );
}

#[test]
fn pull_on_trunk_syncs() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Local b");
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("x", "Upstream");
    push(&other.tools, None).unwrap();

    pull(&w.tools, None).unwrap();
    assert_eq!(w.graph(), ["|", "Local b |", "Upstream | main", "init |"]);
}

#[test]
fn tidy_abandons_merged_changes_only() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    w.change("c", "Add c");
    push(&w.tools, Some("feat")).unwrap();
    w.jj(&["new", "main"]);
    w.change("d", "Unmerged d");
    // b and c squash-merged as one commit.
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.write("b", "b");
    other.change("c", "Add b and c (#1)");
    push(&other.tools, None).unwrap();

    tidy(&w.tools, true, false, &mut |_| panic!("no workspaces")).unwrap();
    let all = || {
        w.jj(&[
            "log",
            "--no-graph",
            "-r",
            "mutable()",
            "-T",
            r#"description.first_line() ++ "\n""#,
        ])
    };
    assert_eq!(all(), "\nUnmerged d\nAdd c\nAdd b\n");
    tidy(&w.tools, false, false, &mut |_| panic!("no workspaces")).unwrap();
    // Unmerged d stays on the old trunk; jj sync moves it.
    assert_eq!(all(), "\nUnmerged d\n");
    assert_eq!(w.graph(), ["|", "Unmerged d |", "init |"]);
    tidy(&w.tools, false, false, &mut |_| panic!("no workspaces")).unwrap();
}

#[test]
fn tidy_keeps_other_workspaces_fresh() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    push(&w.tools, Some("feat")).unwrap();
    let ws = w.workspace("ws", Some("@-"));
    ws.write("c", "c");
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("b", "Add b (#1)");
    push(&other.tools, None).unwrap();

    let mut asked = Vec::new();
    tidy(&w.tools, false, false, &mut |q| {
        asked.push(q.to_owned());
        false
    })
    .unwrap();
    assert!(asked.is_empty(), "{asked:?}");
    assert_eq!(ws.graph(), ["|", "Add b (#1) | main", "init |"]);
    assert_eq!(ws.jj(&["diff", "--name-only"]), "c\n");
}

#[test]
fn tidy_with_stacks_on_trunk() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Local b");
    tidy(&w.tools, false, false, &mut |_| panic!("no workspaces")).unwrap();
    assert_eq!(w.graph(), ["|", "Local b |", "init | main"]);
}

#[test]
fn tidy_moves_changes_on_merged_ones_to_trunk() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    push(&w.tools, Some("feat")).unwrap();
    w.write("b", "b2");
    w.jj(&["commit", "-m", "Change b"]);
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("b", "Add b (#1)");
    push(&other.tools, None).unwrap();

    tidy(&w.tools, false, false, &mut |_| panic!("no workspaces")).unwrap();
    // Onto trunk, not onto the old base without b: no conflict.
    assert_eq!(
        w.graph(),
        ["|", "Change b |", "Add b (#1) | main", "init |"]
    );
    assert_eq!(
        w.jj(&["log", "--no-graph", "-r", "conflicts()", "-T", "change_id"]),
        ""
    );
}

#[test]
fn tidy_keeps_unmerged_changes_below_merged_ones() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("x", "Unmerged x");
    w.change("b", "Add b");
    w.write("b", "b2");
    w.jj(&["commit", "-m", "Change b"]);
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("b", "Add b (#1)");
    push(&other.tools, None).unwrap();

    tidy(&w.tools, false, false, &mut |_| panic!("no workspaces")).unwrap();
    // On both: x below, b from trunk.
    assert_eq!(
        w.jj(&[
            "log",
            "--no-graph",
            "-r",
            "@--",
            "-T",
            r#"description.first_line() ++ "\n""#
        ]),
        "Add b (#1)\nUnmerged x\n"
    );
    assert_eq!(
        w.jj(&["log", "--no-graph", "-r", "conflicts()", "-T", "change_id"]),
        ""
    );
}

#[test]
fn tidy_tracks_branches_pushed_without_jj() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    push(&w.tools, Some("feat")).unwrap();
    // As after a plain `git push`: untracked, so immutable.
    w.jj(&["bookmark", "untrack", "feat@origin"]);
    w.change("c", "Add c");
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("b", "Add b (#1)");
    push(&other.tools, None).unwrap();

    tidy(&w.tools, false, false, &mut |_| panic!("no workspaces")).unwrap();
    assert_eq!(w.graph(), ["|", "Add c |", "Add b (#1) | main", "init |"]);
}

#[test]
fn tidy_abandons_divergent_copies_of_trunk_commits() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    push(&w.tools, Some("feat")).unwrap();
    // Reworded locally only: a new commit of the same change.
    w.jj(&["describe", "-r", "@-", "-m", "Add b, reworded"]);
    w.change("d", "Unmerged d");
    // Merged as is, and more on trunk after it.
    let origin = f.path().join("origin.git");
    cmd(
        &origin,
        "git",
        &["update-ref", "refs/heads/main", "refs/heads/feat"],
    );
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("c", "Add c");
    push(&other.tools, None).unwrap();
    w.jj(&["git", "fetch"]);
    // The pushed commit, now on trunk, and the reworded copy.
    assert_eq!(
        w.jj(&[
            "log",
            "--no-graph",
            "-r",
            "divergent() & mutable()",
            "-T",
            r#"description.first_line() ++ "\n""#
        ]),
        "Add b, reworded\n"
    );

    tidy(&w.tools, false, false, &mut |_| panic!("no workspaces")).unwrap();
    // The copy's bookmark goes with it, as with any merged change.
    assert_eq!(
        w.graph(),
        ["|", "Unmerged d |", "Add c | main", "Add b |", "init |"]
    );
    assert_eq!(
        w.jj(&["log", "--no-graph", "-r", "divergent()", "-T", "change_id"]),
        ""
    );
}

#[test]
fn tidy_abandons_copies_of_trunk_commits_that_trunk_changed_since() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    w.change("e", "Add e");
    push(&w.tools, Some("feat")).unwrap();
    // Local copies: b reworded, e with other content.
    w.jj(&["describe", "-r", "@--", "-m", "Add b, reworded"]);
    w.write("e", "e, amended");
    w.jj(&["squash", "--into", "@-"]);
    let origin = f.path().join("origin.git");
    cmd(
        &origin,
        "git",
        &["update-ref", "refs/heads/main", "refs/heads/feat"],
    );
    // Trunk changes b's lines after it: a copy of b on trunk conflicts.
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.write("b", "b2");
    other.jj(&["commit", "-m", "Change b"]);
    push(&other.tools, None).unwrap();
    w.jj(&["git", "fetch"]);

    let changes = || {
        w.jj(&[
            "log",
            "--no-graph",
            "-r",
            "mutable() & divergent()",
            "-T",
            r#"description.first_line() ++ "\n""#,
        ])
    };
    assert_eq!(changes(), "Add e\nAdd b, reworded\n");
    tidy(&w.tools, false, false, &mut |_| panic!("no workspaces")).unwrap();
    // e's copy holds other work: it stays, on trunk, where it conflicts
    // with its twin.
    assert_eq!(changes(), "Add e\n");
    assert_eq!(
        w.jj(&[
            "log",
            "--no-graph",
            "-r",
            "@- & conflicts()",
            "-T",
            r#"description.first_line() ++ "\n""#
        ]),
        "Add e\n"
    );
    assert_eq!(
        w.graph()[2..],
        ["Change b | main", "Add e |", "Add b |", "init |"]
    );
}

/// A clone with `Add b` on `feat`, squash-merged on origin's main by
/// someone else as `Add b (#1)`, which the clone has not fetched.
fn merged_upstream(f: &Fixture) -> Repo {
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    push(&w.tools, Some("feat")).unwrap();
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("b", "Add b (#1)");
    push(&other.tools, None).unwrap();
    w
}

#[test]
fn tidy_offline_does_not_fetch() {
    let f = Fixture::new();
    let w = merged_upstream(&f);
    // Not even tried: origin is gone.
    w.jj(&["git", "remote", "set-url", "origin", "missing.git"]);
    tidy(&w.tools, false, true, &mut |_| panic!("no workspaces")).unwrap();
    assert_eq!(w.graph(), ["|", "Add b | feat", "init | main"]);
}

#[test]
fn tidy_goes_on_offline_when_origin_is_unreachable() {
    let f = Fixture::new();
    let mut w = merged_upstream(&f);
    w.jj(&["git", "fetch"]);
    // A port nothing listens on: the connection is refused. Not through a
    // proxy from the environment, which would answer instead.
    w.tools
        .env
        .extend([("no_proxy", "*"), ("NO_PROXY", "*")].map(|(k, v)| (k.into(), v.into())));
    w.jj(&[
        "git",
        "remote",
        "set-url",
        "origin",
        "http://127.0.0.1:1/origin.git",
    ]);
    tidy(&w.tools, false, false, &mut |_| panic!("no workspaces")).unwrap();
    assert_eq!(w.graph(), ["|", "Add b (#1) | main", "init |"]);
}

#[test]
fn tidy_stops_when_the_fetch_fails_otherwise() {
    let f = Fixture::new();
    let w = merged_upstream(&f);
    w.jj(&["git", "remote", "set-url", "origin", "missing.git"]);
    let err = tidy(&w.tools, false, false, &mut |_| panic!("no workspaces")).unwrap_err();
    assert!(err.starts_with("jj git fetch failed"), "{err}");
    assert_eq!(w.graph(), ["|", "Add b | feat", "init | main"]);
}

#[test]
fn unreachable_origins() {
    for report in [
        "fatal: unable to access 'https://github.com/o/r/': Could not resolve host: github.com",
        "ssh: Could not resolve hostname github.com: Temporary failure in name resolution",
        "ssh: Could not resolve hostname github.com: nodename nor servname provided, or not known",
        "ssh: connect to host github.com port 22: Network is unreachable",
        "ssh: connect to host github.com port 22: Operation timed out",
        "fatal: unable to access 'https://github.com/o/r/': Failed to connect to github.com port 443 after 3 ms: Couldn't connect to server",
        "fatal: unable to access 'http://127.0.0.1:1/o.git/': Failed to connect to 127.0.0.1:1 after 0 ms: Could not connect to server",
        "fatal: unable to access 'https://github.com/o/r/': Could not resolve proxy: proxy.example",
        "fatal: unable to access 'https://github.com/o/r/': Resolving timed out after 10000 milliseconds",
        "ssh: connect to host github.com port 22: Connection timed out",
        "ssh: connect to host github.com port 22: Connection refused",
    ] {
        assert!(unreachable(report), "{report}");
    }
    for report in [
        "remote: Repository not found.\nfatal: repository 'https://github.com/o/r/' not found",
        "fatal: Authentication failed for 'https://github.com/o/r/'",
        "git@github.com: Permission denied (publickey).",
        "fatal: 'missing.git' does not appear to be a git repository",
        "fatal: unable to access 'https://github.com/o/r/': CONNECT tunnel failed, response 407",
        "fatal: unable to access 'https://github.com/o/r/': The requested URL returned error: 403",
        "remote: upstream: connection refused\nfatal: unable to access 'https://github.com/o/r/': The requested URL returned error: 502",
    ] {
        assert!(!unreachable(report), "{report}");
    }
}

#[test]
fn wt_makes_and_finds_workspaces() {
    let f = Fixture::new();
    let w = f.clone("w");
    let main = fs::canonicalize(&w.tools.dir).unwrap();
    let wt = |tools: &Tools, name, rev| {
        fs::canonicalize(workspaces::wt_dir(tools, name, rev).unwrap()).unwrap()
    };
    assert_eq!(wt(&w.tools, None, None), main);
    let a = wt(&w.tools, Some("a"), Some("main"));
    assert_eq!(a, main.join(".claude/worktrees/a"));
    assert_eq!(
        fs::read_to_string(main.join(".claude/worktrees/.gitignore")).unwrap(),
        "*\n"
    );
    // The default workspace does not see it.
    assert_eq!(w.jj(&["diff", "--summary"]), "");
    assert_eq!(wt(&w.tools, Some("a"), None), a);
    assert!(workspaces::wt_dir(&w.tools, Some("a"), Some("main")).is_err());
    assert!(workspaces::wt_dir(&w.tools, Some("../x"), None).is_err());

    // From a workspace, new ones go next to it, and back to the default.
    let in_a = Tools {
        dir: a.clone(),
        ..w.tools
    };
    assert_eq!(wt(&in_a, Some("b"), None), main.join(".claude/worktrees/b"));
    assert_eq!(wt(&in_a, None, None), main);
    assert_eq!(wt(&in_a, Some("default"), None), main);
}

#[test]
fn wt_starts_new_workspaces_on_the_latest_trunk() {
    let f = Fixture::new();
    let w = f.clone("w");
    w.change("b", "Local b");
    let first = w.workspace("first", None);
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("x", "Upstream");
    push(&other.tools, None).unwrap();

    // An existing workspace and -r do not fetch.
    w.workspace("first", None);
    let on_rev = w.workspace("on_rev", Some("main@origin"));
    assert_eq!(on_rev.graph(), ["|", "init | main"]);
    // A new one fetches and starts on trunk, not on the parents of @.
    let latest = w.workspace("latest", None);
    assert_eq!(latest.graph(), ["|", "Upstream | main", "init |"]);
    assert_eq!(first.graph(), ["|", "init |"]);
}

#[test]
fn wr_removes_workspaces() {
    let f = Fixture::new();
    let w = f.clone("w");
    let main = fs::canonicalize(&w.tools.dir).unwrap();
    let wr = |tools: &Tools, name| {
        fs::canonicalize(workspaces::wr_dir(tools, name, false).unwrap()).unwrap()
    };
    let a = w.workspace("a", Some("main"));
    // Not snapshotted yet: wr does that.
    a.write("x", "x");
    let b = w.workspace("b", Some("main"));
    // The current one.
    assert_eq!(wr(&a.tools, None), main);
    assert!(!a.tools.dir.exists());
    assert_eq!(w.jj(&["file", "show", "-r", "trunk()..~empty()", "x"]), "x");
    // A named one, from the default workspace.
    assert_eq!(wr(&w.tools, Some("b")), main);
    assert!(!b.tools.dir.exists());
    assert_eq!(
        w.jj(&["workspace", "list", "-T", r#"name ++ "\n""#]),
        "default\n"
    );
    assert!(workspaces::wr_dir(&w.tools, None, false).is_err());
    assert!(workspaces::wr_dir(&w.tools, Some("default"), false).is_err());
    assert!(workspaces::wr_dir(&w.tools, Some("b"), false).is_err());
}

#[test]
fn wr_abandons_merged_changes_and_keeps_the_others() {
    let f = Fixture::new();
    let w = f.clone("w");
    let a = w.workspace("a", Some("main"));
    a.change("b", "Add b");
    a.change("c", "Add c");
    // Squash-merged: the same change lands on main as another commit.
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("b", "Add b (#1)");
    push(&other.tools, None).unwrap();

    workspaces::wr_dir(&a.tools, None, false).unwrap();
    assert_eq!(
        w.jj(&[
            "log",
            "--no-graph",
            "-r",
            "trunk()..~empty()",
            "-T",
            r#"description.first_line() ++ "\n""#
        ]),
        "Add c\n"
    );
    assert_eq!(
        w.jj(&[
            "log",
            "--no-graph",
            "-r",
            "trunk()..~empty()",
            "-T",
            r#"parents.map(|p| p.description().first_line()) ++ "\n""#
        ]),
        "Add b (#1)\n"
    );
}

#[test]
fn wr_leaves_changes_alone_that_would_conflict_or_sit_on_others() {
    let f = Fixture::new();
    let w = f.clone("w");
    let a = w.workspace("a", Some("main"));
    a.change("b", "Add b");
    a.write("b", "bb");
    a.jj(&["commit", "-m", "Edit b"]);
    // One commit on main for both: rebasing the first one conflicts.
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.write("b", "bb");
    other.jj(&["commit", "-m", "Add b (#1)"]);
    push(&other.tools, None).unwrap();
    workspaces::wr_dir(&a.tools, None, false).unwrap();
    assert_eq!(
        w.jj(&["log", "--no-graph", "-r", "conflicts()", "-T", "\"x\""]),
        ""
    );
    assert_eq!(
        w.jj(&[
            "log",
            "--no-graph",
            "-r",
            "trunk()..~empty()",
            "-T",
            r#"description.first_line() ++ "\n""#
        ]),
        "Edit b\nAdd b\n"
    );
}

#[test]
fn wr_abandons_changes_that_were_rebase_merged() {
    let f = Fixture::new();
    let w = f.clone("w");
    let a = w.workspace("a", Some("main"));
    a.change("b", "Add b");
    a.change("c", "Add c");
    // Rebase-merged: each change lands on main as its own new commit.
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("b", "Add b");
    other.change("c", "Add c");
    push(&other.tools, None).unwrap();

    workspaces::wr_dir(&a.tools, None, false).unwrap();
    assert_eq!(
        w.jj(&[
            "log",
            "--no-graph",
            "-r",
            "trunk()..~empty()",
            "-T",
            "\"x\""
        ]),
        ""
    );
}

#[test]
fn wr_removes_cargo_build_dirs() {
    let f = Fixture::new();
    let mut w = f.clone("w");
    // Cargo workspaces, their build directories outside of the workspaces.
    let env = |k: &str, v: PathBuf| (k.into(), v.into_os_string());
    w.tools.env.extend([
        env("CARGO_HOME", f.path().join("cargo")),
        env(
            "CARGO_BUILD_BUILD_DIR",
            f.path().join("build/{workspace-path-hash}"),
        ),
    ]);
    let cargo_workspace = |repo: &Repo, name: &str| {
        fs::create_dir_all(repo.tools.dir.join(name).join("src")).unwrap();
        repo.write(
            &format!("{name}/Cargo.toml"),
            &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
        );
        repo.write(
            &format!("{name}/Cargo.lock"),
            &format!("version = 4\n\n[[package]]\nname = \"{name}\"\nversion = \"0.1.0\"\n"),
        );
        repo.write(&format!("{name}/src/lib.rs"), "");
    };
    cargo_workspace(&w, "c");
    w.jj(&["commit", "-m", "Add c"]);
    // What cargo makes when it builds there.
    let built = |repo: &Repo, name: &str| {
        let dir = workspaces::build_dir(&repo.tools, &repo.tools.dir.join(name)).unwrap();
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172789f06886806bc55\n",
        )
        .unwrap();
        dir
    };
    let with_build_dir = |mut repo: Repo, dir: PathBuf| {
        repo.tools.env.push(env("CARGO_BUILD_BUILD_DIR", dir));
        repo
    };

    let a = w.workspace("a", Some("@-"));
    let (ours, main) = (built(&a, "c"), built(&w, "c"));
    assert_ne!(ours, main);
    workspaces::wr_dir(&a.tools, None, false).unwrap();
    assert!(!a.tools.dir.exists());
    assert!(!ours.exists());
    assert!(main.exists());

    // One build directory for all workspaces: it stays.
    let shared = f.path().join("shared");
    let b = with_build_dir(w.workspace("b", Some("@-")), shared.clone());
    assert_eq!(built(&b, "c"), shared);
    workspaces::wr_dir(&b.tools, None, false).unwrap();
    assert!(!b.tools.dir.exists());
    assert!(shared.exists());

    // One for the workspaces in .claude/worktrees, another for the default one: it
    // stays until the last of them goes.
    let siblings = PathBuf::from("{workspace-root}/../../siblings");
    let first = with_build_dir(w.workspace("s", Some("@-")), siblings.clone());
    let second = with_build_dir(w.workspace("t", Some("@-")), siblings.clone());
    // Canonical: the path cargo reports goes through the workspace.
    let shared = fs::canonicalize(built(&first, "c")).unwrap();
    assert_eq!(fs::canonicalize(built(&second, "c")).unwrap(), shared);
    workspaces::wr_dir(&first.tools, None, false).unwrap();
    assert!(shared.exists());
    workspaces::wr_dir(&second.tools, None, false).unwrap();
    assert!(!shared.exists());

    // When cargo fails in another workspace, that one may share it: it stays.
    let first = with_build_dir(w.workspace("u", Some("@-")), siblings.clone());
    let broken = with_build_dir(w.workspace("v", Some("@-")), siblings);
    broken.write("c/Cargo.toml", "[package");
    let shared = fs::canonicalize(built(&first, "c")).unwrap();
    workspaces::wr_dir(&first.tools, None, false).unwrap();
    assert!(!first.tools.dir.exists());
    assert!(shared.exists());

    // A Cargo workspace that no other workspace has: it cannot tell.
    let lone = w.workspace("n", Some("@-"));
    cargo_workspace(&lone, "d");
    let only = built(&lone, "d");
    workspaces::wr_dir(&lone.tools, None, false).unwrap();
    assert!(!lone.tools.dir.exists());
    assert!(only.exists());
}

#[test]
fn wr_keeps_external_cargo_cache_without_discovery() {
    let f = Fixture::new();
    let w = f.clone("w");
    // A Cargo workspace that discovery would inspect, plus a cache outside it.
    w.write("Cargo.toml", "[workspace]\nmembers = []\n");
    w.write("Cargo.lock", "version = 4\n");
    w.jj(&["commit", "-m", "Cargo workspace"]);
    let mut a = w.workspace("a", Some("@-"));
    let cache = f.path().join("external-cache");
    fs::create_dir(&cache).unwrap();
    fs::write(
        cache.join("CACHEDIR.TAG"),
        "Signature: 8a477f597d28d172789f06886806bc55\n",
    )
    .unwrap();
    fs::write(cache.join("artifact"), "keep me").unwrap();
    a.tools.env.push((
        "CARGO_BUILD_BUILD_DIR".into(),
        cache.clone().into_os_string(),
    ));
    // Even Cargo's version/metadata probe must be skipped, not only deletion.
    let cargo_called = failing_cargo(&f, &mut a.tools);

    let main = workspaces::wr_dir(&a.tools, None, true).unwrap();
    assert_eq!(
        fs::canonicalize(main).unwrap(),
        fs::canonicalize(&w.tools.dir).unwrap()
    );
    assert!(!a.tools.dir.exists());
    assert_eq!(
        w.jj(&["workspace", "list", "-T", r#"name ++ "\n""#]),
        "default\n"
    );
    assert_eq!(
        fs::read_to_string(cache.join("artifact")).unwrap(),
        "keep me"
    );
    assert!(cache.join("CACHEDIR.TAG").exists());
    assert!(!cargo_called.exists());
}

/// Puts a `cargo` first on the `PATH` of `tools` that fails and leaves a
/// file next to it. Returns that file.
fn failing_cargo(f: &Fixture, tools: &mut Tools) -> PathBuf {
    let bin = f.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let cargo = bin.join("cargo");
    fs::write(
        &cargo,
        "#!/bin/sh\nprintf called > \"$0.called\"\nexit 97\n",
    )
    .unwrap();
    cmd(f.path(), "chmod", &["+x", cargo.to_str().unwrap()]);
    let original_path = std::env::var_os("PATH").unwrap_or_default();
    let path =
        std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&original_path)))
            .unwrap();
    tools.env.push(("PATH".into(), path));
    cargo.with_file_name("cargo.called")
}

/// A directory whose mode a test changes. Writable again when dropped, so
/// that the temporary directory goes also after a failed assertion.
struct Locked(PathBuf);

impl Locked {
    fn mode(&self, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&self.0, fs::Permissions::from_mode(mode)).unwrap();
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
    }
}

#[test]
fn wr_and_tidy_keep_what_they_cannot_delete_all_of() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    // On trunk, for cargo's discovery to look at.
    w.write("Cargo.toml", "[workspace]\nmembers = []\n");
    w.write("Cargo.lock", "version = 4\n");
    w.jj(&["commit", "-m", "Cargo workspace"]);
    push(&w.tools, None).unwrap();
    let mut a = w.workspace("a", Some("main"));
    let cargo_called = failing_cargo(&f, &mut a.tools);
    // A directory it cannot empty, as root's files in a chroot. Its entry
    // is a directory, which jj does not track: the workspace has no changes.
    let locked = Locked(a.tools.dir.join("locked"));
    fs::create_dir_all(locked.0.join("empty")).unwrap();
    locked.mode(0o555);
    if rustix::fs::access(&locked.0, rustix::fs::Access::WRITE_OK).is_ok() {
        eprintln!("skipped: as root, which may delete anything");
        return;
    }
    let err = workspaces::wr_dir(&a.tools, None, false).unwrap_err();
    assert!(
        err.contains("\n  locked: mode 555, chmod -R u+rwX"),
        "{err}"
    );
    assert!(a.tools.dir.join(".jj").is_dir());
    // It checks before it asks cargo.
    assert!(!cargo_called.exists());
    let tidy_asks = || {
        let mut asked = Vec::new();
        tidy(&w.tools, false, false, &mut |q| {
            asked.push(q.to_owned());
            false
        })
        .unwrap();
        asked
    };
    assert_eq!(tidy_asks(), Vec::<String>::new());
    assert_eq!(
        lines(&w.jj(&["workspace", "list", "-T", r#"name ++ "\n""#])),
        ["a", "default"]
    );
    locked.mode(0o755);
    let asked = tidy_asks();
    assert!(
        asked.len() == 1 && asked[0].starts_with("remove workspace a ("),
        "{asked:?}"
    );
    workspaces::wr_dir(&a.tools, None, false).unwrap();
    assert!(!a.tools.dir.exists());
    // So the check above means something.
    assert!(cargo_called.exists());
}

#[test]
fn tidy_goes_on_after_a_failed_removal() {
    let f = Fixture::new();
    let w = f.clone("w");
    let a = w.workspace("a", Some("main"));
    let b = w.workspace("b", Some("main"));
    // No workspace root, which it never deletes.
    let sub = a.tools.dir.join("sub");
    fs::create_dir(&sub).unwrap();
    let removable = [
        workspaces::Workspace {
            name: "a".to_owned(),
            root: Some(sub.clone()),
        },
        workspaces::Workspace {
            name: "b".to_owned(),
            root: Some(b.tools.dir.clone()),
        },
    ];
    let mut asked = 0;
    let err = workspaces::remove_confirmed(&w.tools, &removable, false, &mut |_| {
        asked += 1;
        true
    })
    .unwrap_err();
    assert_eq!(err, "could not remove: a");
    assert_eq!(asked, 2);
    assert!(sub.is_dir());
    assert!(!b.tools.dir.exists());
    assert_eq!(
        lines(&w.jj(&["workspace", "list", "-T", r#"name ++ "\n""#])),
        ["a", "default"]
    );
}

#[test]
fn wr_names_what_a_failed_removal_left_behind() {
    let f = Fixture::new();
    let w = f.clone("w");
    let a = w.workspace("a", Some("main"));
    let err = workspaces::wr_dir(&a.tools, Some("default"), false).unwrap_err();
    assert!(
        err.contains("workspace default is the default one"),
        "{err}"
    );
    // What a failed removal leaves: a forgotten workspace, without `.git`
    // and maybe without `.jj`, where jj finds the default one.
    w.jj(&["workspace", "forget", "a"]);
    let locked = Locked(a.tools.dir.join("locked"));
    fs::create_dir_all(locked.0.join("empty")).unwrap();
    locked.mode(0o555);
    let err = workspaces::wr_dir(&a.tools, None, false).unwrap_err();
    assert!(
        err.contains(".claude/worktrees/a is no workspace any more"),
        "{err}"
    );
    // As root, it may delete anything.
    if rustix::fs::access(&locked.0, rustix::fs::Access::WRITE_OK).is_err() {
        assert!(err.contains("\n  locked: mode 555"), "{err}");
    }
    fs::remove_dir_all(a.tools.dir.join(".jj")).unwrap();
    let err = workspaces::wr_dir(&a.tools, None, false).unwrap_err();
    assert!(
        err.contains(".claude/worktrees/a is no workspace any more"),
        "{err}"
    );
}

#[test]
fn wr_works_in_worktrees() {
    let f = Fixture::new();
    let w = f.clone("w");
    // Both directories there.
    let new = w.workspace("c", Some("main"));
    assert!(new.tools.dir.ends_with(".claude/worktrees/c"));
    // Where `jj wt` made all workspaces before.
    let old = w.tools.dir.join(".worktrees");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join(".gitignore"), "*\n").unwrap();
    let at = |dir: PathBuf| Repo {
        tools: Tools {
            dir,
            env: w.tools.env.clone(),
            gh: w.tools.gh.clone(),
        },
    };
    for name in ["a", "b"] {
        let path = old.join(name);
        w.jj(&[
            "workspace",
            "add",
            "--name",
            name,
            "-r",
            "main",
            path.to_str().unwrap(),
        ]);
    }
    let a = at(old.join("a"));
    assert_eq!(
        fs::canonicalize(workspaces::wt_dir(&w.tools, Some("a"), None).unwrap()).unwrap(),
        fs::canonicalize(&a.tools.dir).unwrap()
    );
    workspaces::wr_dir(&a.tools, None, false).unwrap();
    assert!(!a.tools.dir.exists());
    // A leftover in either is named.
    w.jj(&["workspace", "forget", "b"]);
    let b = at(old.join("b"));
    let err = workspaces::wr_dir(&b.tools, None, false).unwrap_err();
    assert!(
        err.contains(".worktrees/b is no workspace any more"),
        "{err}"
    );
    assert!(!err.contains(".claude"), "{err}");
    w.jj(&["workspace", "forget", "c"]);
    let err = workspaces::wr_dir(&new.tools, None, false).unwrap_err();
    assert!(
        err.contains(".claude/worktrees/c is no workspace any more"),
        "{err}"
    );
}

#[test]
fn wt_makes_workspaces_in_claude_worktrees() {
    let f = Fixture::new();
    let w = f.clone("w");
    let main = fs::canonicalize(&w.tools.dir).unwrap();
    let wt = |name, rev| {
        fs::canonicalize(workspaces::wt_dir(&w.tools, Some(name), rev).unwrap()).unwrap()
    };
    assert_eq!(wt("latest", None), main.join(".claude/worktrees/latest"));
    // Also off trunk.
    w.change("x", "Local x");
    assert_eq!(wt("off", Some("@-")), main.join(".claude/worktrees/off"));
    assert_eq!(
        fs::read_to_string(main.join(".claude/worktrees/.gitignore")).unwrap(),
        "*\n"
    );
    assert!(!main.join(".worktrees").exists());
    assert_eq!(w.jj(&["diff", "--summary"]), "");
    // Claude Code's names for its subagents' worktrees there.
    for name in ["agent-a1", "Agent-a1", "AGENT-a1"] {
        let err = workspaces::wt_dir(&w.tools, Some(name), None).unwrap_err();
        assert!(err.contains("`agent-`"), "{err}");
    }
}

#[test]
fn wr_does_not_call_a_moved_workspace_without_git_left_behind() {
    let f = Fixture::new();
    let w = f.clone("w");
    // Makes `.claude/worktrees`, which ignores itself.
    w.workspace("a", Some("main"));
    let worktrees = w.tools.dir.join(".claude/worktrees");
    let b = worktrees.join("b");
    w.jj(&[
        "workspace",
        "add",
        "--no-colocate",
        "--name",
        "b",
        b.to_str().unwrap(),
    ]);
    // jj keeps the path it added the workspace at.
    let c = Repo {
        tools: Tools {
            dir: worktrees.join("c"),
            env: w.tools.env.clone(),
            gh: w.tools.gh.clone(),
        },
    };
    fs::rename(&b, &c.tools.dir).unwrap();
    let err = workspaces::wr_dir(&c.tools, None, false).unwrap_err();
    assert!(err.starts_with("no workspace at "), "{err}");
    assert!(c.tools.dir.join(".jj").is_dir());
}

/// A file with `chflags uchg`, which not even its owner may delete, without
/// the flag again when dropped.
#[cfg(target_os = "macos")]
struct Immutable(PathBuf);

#[cfg(target_os = "macos")]
impl Immutable {
    /// None when it cannot set the flag.
    fn new(path: PathBuf) -> Option<Immutable> {
        fs::write(&path, "").unwrap();
        let set = std::process::Command::new("chflags")
            .arg("uchg")
            .arg(&path)
            .status();
        set.is_ok_and(|status| status.success())
            .then_some(Immutable(path))
    }
}

#[cfg(target_os = "macos")]
impl Drop for Immutable {
    fn drop(&mut self) {
        let _ = std::process::Command::new("chflags")
            .arg("nouchg")
            .arg(&self.0)
            .status();
    }
}

#[cfg(target_os = "macos")]
#[test]
fn wr_and_tidy_after_a_failed_delete() {
    let f = Fixture::new();
    let mut w = f.clone("w");
    let env = |k: &str, v: PathBuf| (k.into(), v.into_os_string());
    w.tools.env.extend([
        env("CARGO_HOME", f.path().join("cargo")),
        env(
            "CARGO_BUILD_BUILD_DIR",
            f.path().join("build/{workspace-path-hash}"),
        ),
    ]);
    on(&w.tools, None).unwrap();
    // A Cargo workspace on trunk, its build directories outside of the
    // workspaces.
    fs::create_dir_all(w.tools.dir.join("c/src")).unwrap();
    w.write(
        "c/Cargo.toml",
        "[package]\nname = \"c\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    w.write(
        "c/Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"c\"\nversion = \"0.1.0\"\n",
    );
    w.write("c/src/lib.rs", "");
    w.jj(&["commit", "-m", "Add c"]);
    push(&w.tools, None).unwrap();
    // What the check misses. In `.jj`, so that the workspace has no changes.
    let stuck = |repo: &Repo| Immutable::new(repo.tools.dir.join(".jj/stuck"));
    let a = w.workspace("a", Some("main"));
    let built = workspaces::build_dir(&a.tools, &a.tools.dir.join("c")).unwrap();
    fs::create_dir_all(&built).unwrap();
    fs::write(
        built.join("CACHEDIR.TAG"),
        "Signature: 8a477f597d28d172789f06886806bc55\n",
    )
    .unwrap();
    let Some(_a_stuck) = stuck(&a) else {
        eprintln!("skipped: chflags uchg failed");
        return;
    };
    let err = workspaces::wr_dir(&a.tools, None, false).unwrap_err();
    assert!(
        err.starts_with("forgot workspace a, but could not delete all of "),
        "{err}"
    );
    assert!(!built.exists());
    let listed = || lines(&w.jj(&["workspace", "list", "-T", r#"name ++ "\n""#]));
    assert_eq!(listed(), ["default"]);
    // tidy goes on with the next one.
    let jammed = w.workspace("t", Some("main"));
    let next = w.workspace("u", Some("main"));
    let _jammed_stuck = stuck(&jammed).unwrap();
    let err = tidy(&w.tools, false, false, &mut |_| true).unwrap_err();
    assert_eq!(err, "could not remove: t");
    assert!(!next.tools.dir.exists());
    assert_eq!(listed(), ["default"]);
}

#[test]
fn wt_and_wr_keep_the_subdirectory() {
    let f = Fixture::new();
    let w = f.clone("w");
    fs::create_dir_all(w.tools.dir.join("sub/deep")).unwrap();
    w.write("sub/deep/f", "f");
    w.jj(&["commit", "-m", "Add sub"]);
    let main = fs::canonicalize(&w.tools.dir).unwrap();
    let a = main.join(".claude/worktrees/a");
    let at = |dir: PathBuf| Tools {
        dir,
        env: w.tools.env.clone(),
        gh: w.tools.gh.clone(),
    };
    let wt = |dir, name, rev| {
        fs::canonicalize(workspaces::wt_dir(&at(dir), name, rev).unwrap()).unwrap()
    };
    assert_eq!(
        wt(main.join("sub/deep"), Some("a"), Some("@-")),
        a.join("sub/deep")
    );
    // Not in the other workspace: the closest directory above that is.
    fs::create_dir(main.join("sub/deep/new")).unwrap();
    assert_eq!(
        wt(main.join("sub/deep/new"), Some("a"), None),
        a.join("sub/deep")
    );
    assert_eq!(wt(a.join("sub"), None, None), main.join("sub"));
    let wr = fs::canonicalize(workspaces::wr_dir(&at(a.join("sub/deep")), None, false).unwrap());
    assert_eq!(wr.unwrap(), main.join("sub/deep"));
    assert!(!a.exists());
}

#[test]
fn tidy_removes_workspaces_without_changes() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    let ws = |name: &str| w.workspace(name, Some("main"));
    let merged = ws("merged");
    merged.change("b", "Add b");
    push(&merged.tools, Some("feat")).unwrap();
    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    other.change("b", "Add b (#1)");
    push(&other.tools, None).unwrap();
    ws("busy").change("c", "Unmerged c");
    ws("idle");
    // Not snapshotted yet: tidy does that.
    ws("dirty").write("d", "d");
    let gone = ws("gone");
    fs::remove_dir_all(&gone.tools.dir).unwrap();
    let open = ws("open");
    let mut sleep = std::process::Command::new("sleep")
        .arg("60")
        .current_dir(&open.tools.dir)
        .spawn()
        .unwrap();
    // Holds the root open from elsewhere, as IDEs do to watch it.
    let watched = ws("watched");
    let mut holder = std::process::Command::new("sh")
        .args(["-c", r#"exec 3< "$1"; exec sleep 60"#, "-"])
        .arg(&watched.tools.dir)
        .current_dir(f.path())
        .spawn()
        .unwrap();

    let mut asked = Vec::new();
    tidy(&w.tools, true, false, &mut |q| {
        asked.push(q.to_owned());
        true
    })
    .unwrap();
    assert!(asked.is_empty(), "{asked:?}");
    tidy(&w.tools, false, false, &mut |q| {
        asked.push(q.to_owned());
        true
    })
    .unwrap();
    for process in [&mut sleep, &mut holder] {
        process.kill().unwrap();
        process.wait().unwrap();
    }

    let names: Vec<_> = asked
        .iter()
        .map(|q| q.split(' ').nth(2).unwrap().trim_end_matches(','))
        .collect();
    assert_eq!(names, ["gone", "idle", "merged"], "{asked:?}");
    assert_eq!(
        lines(&w.jj(&["workspace", "list", "-T", r#"name ++ "\n""#])),
        ["busy", "default", "dirty", "open", "watched"]
    );
    assert!(!merged.tools.dir.exists());
    assert!(open.tools.dir.exists());
    // Their empty working-copy commits went with them: left are those of
    // default, busy, dirty, open and watched, and Unmerged c.
    let mut left = w.jj(&[
        "log",
        "--no-graph",
        "-r",
        "mutable()",
        "-T",
        r#"description.first_line() ++ "\n""#,
    ]);
    left = left
        .lines()
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(",")
        + &format!(" +{}", left.lines().filter(|l| l.is_empty()).count());
    assert_eq!(left, "Unmerged c +5");
}

#[test]
fn title_and_body_from_descriptions() {
    assert_eq!(
        title_and_body("Fix it\n\nDetails\nmore\n\0"),
        ("Fix it".to_owned(), "Details\nmore".to_owned())
    );
    assert_eq!(
        title_and_body("First\n\nx\n\0Second\n\0"),
        ("First".to_owned(), "- First\n- Second".to_owned())
    );
}

#[test]
fn repo_of_remote_urls() {
    for url in [
        "git@github.com:owner/repo.git",
        "https://github.com/owner/repo",
        "ssh://git@github.com/owner/repo.git",
    ] {
        assert_eq!(repo_of_url(url).unwrap(), "github.com/owner/repo", "{url}");
    }
}

/// direnv that allows an `.envrc` whose directory has a file `.allowed`,
/// denies it with `.denied`, and logs `allow`'s and `deny`'s arguments to
/// `allowed` and `denied`. `allow` changes an `.envrc` beside a `.swap`,
/// as a process writing the workspace at the same moment could.
const FAKE_DIRENV: &str = r#"#!/bin/sh
d=$(dirname "$0")
case "$1" in
  status)
    a=1
    if [ -e .allowed ]; then a=0; fi
    if [ -e .denied ]; then a=2; fi
    printf '{"state":{"foundRC":{"allowed":%s,"path":"%s/.envrc"}}}\n' "$a" "$(pwd -P)" ;;
  allow)
    printf '%s\n' "$2" >> "$d/allowed"
    if [ -e "$(dirname "$2")/.swap" ]; then echo swapped > "$2"; fi ;;
  deny) printf '%s\n' "$2" >> "$d/denied" ;;
esac
"#;

#[test]
fn wt_allows_envrc_files_allowed_in_the_default_workspace() {
    let f = Fixture::new();
    let seed = f.clone("seed2");
    for dir in ["same", "changed", "other", "denied", "done", "link", "swap"] {
        fs::create_dir(seed.tools.dir.join(dir)).unwrap();
        if dir != "link" {
            seed.write(&format!("{dir}/.envrc"), dir);
        }
    }
    std::os::unix::fs::symlink("../same/.envrc", seed.tools.dir.join("link/.envrc")).unwrap();
    seed.write(".envrc", "root");
    seed.jj(&["commit", "-m", "envrc"]);
    seed.jj(&["bookmark", "set", "main", "-r", "@-"]);
    seed.jj(&["git", "push", "-b", "main"]);
    let main = f.clone("main");
    let ws = main.workspace("a", None);
    for dir in [".", "same", "changed", "denied", "done", "link", "swap"] {
        fs::write(main.tools.dir.join(dir).join(".allowed"), "").unwrap();
    }
    // Already decided in the workspace: left as they are.
    fs::write(ws.tools.dir.join("denied/.denied"), "").unwrap();
    fs::write(ws.tools.dir.join("done/.allowed"), "").unwrap();
    // "other" is not allowed in the default workspace, "changed" differs,
    // "link" is a symlink, "swap" changes during `direnv allow`.
    fs::write(ws.tools.dir.join("swap/.swap"), "").unwrap();
    fs::write(main.tools.dir.join("changed/.envrc"), "edited").unwrap();
    let direnv = f.path().join("direnv");
    fs::write(&direnv, FAKE_DIRENV).unwrap();
    cmd(f.path(), "chmod", &["+x", direnv.to_str().unwrap()]);

    let done = direnv::allow_same(
        &main.tools,
        direnv.as_os_str(),
        &main.tools.dir,
        &ws.tools.dir,
    );
    assert_eq!(done.allowed, [".envrc", "same/.envrc"]);
    assert_eq!(
        done.left,
        [
            "changed/.envrc",
            "denied/.envrc",
            "link/.envrc",
            "other/.envrc",
            "swap/.envrc"
        ]
    );
    let denied = fs::read_to_string(f.path().join("denied")).unwrap();
    assert_eq!(
        lines(&denied),
        [ws.tools.dir.join("swap/.envrc").display().to_string()]
    );
    let logged = fs::read_to_string(f.path().join("allowed")).unwrap();
    assert_eq!(
        lines(&logged),
        [
            ws.tools.dir.join(".envrc").display().to_string(),
            ws.tools.dir.join("same/.envrc").display().to_string(),
            ws.tools.dir.join("swap/.envrc").display().to_string(),
        ]
    );

    // Without direnv: nothing.
    let none = direnv::allow_same(
        &main.tools,
        OsStr::new("/nonexistent/direnv"),
        &main.tools.dir,
        &ws.tools.dir,
    );
    assert_eq!(none, direnv::Allowed::default());
}

#[test]
fn claude_code_hint_only_for_git_worktrees() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert_eq!(workspaces::claude_code_hint(root), None);
    fs::create_dir(root.join(".git")).unwrap();
    assert_eq!(workspaces::claude_code_hint(root), None);
    fs::remove_dir(root.join(".git")).unwrap();
    fs::write(root.join(".git"), "gitdir: ../../.git/worktrees/a\n").unwrap();
    let hint = workspaces::claude_code_hint(root).unwrap();
    assert!(hint.contains("EnterWorktree"), "{hint}");
    assert!(hint.contains(&root.display().to_string()), "{hint}");
}

/// Unused for a day. A file's change time cannot be set back, so for files
/// and operations that day starts tomorrow: only those of `later` and
/// `Repo::write_later` count as use.
fn day() -> Idle {
    let tomorrow = SystemTime::now() + Duration::from_hours(24);
    Idle {
        since: tomorrow,
        ..Idle::days(1).unwrap()
    }
}

impl Repo {
    /// The same repository, with jj recording operations and commits as
    /// made long ago.
    fn long_ago(&self) -> Repo {
        let mut env = self.tools.env.clone();
        env.extend(
            ["JJ_TIMESTAMP", "JJ_OP_TIMESTAMP"]
                .map(|k| (k.into(), "2020-01-01T00:00:00+00:00".into())),
        );
        Repo {
            tools: Tools {
                dir: self.tools.dir.clone(),
                env,
                gh: self.tools.gh.clone(),
            },
        }
    }

    /// The same repository, with jj recording operations as made after the
    /// start of `day`.
    fn later(&self) -> Repo {
        let mut env = self.tools.env.clone();
        env.push(("JJ_OP_TIMESTAMP".into(), "2099-01-01T00:00:00+00:00".into()));
        Repo {
            tools: Tools {
                dir: self.tools.dir.clone(),
                env,
                gh: self.tools.gh.clone(),
            },
        }
    }

    /// Write a file after the start of `day`.
    fn write_later(&self, file: &str) {
        self.write(file, "x");
        let path = self.tools.dir.join(file);
        let args = ["-d", "2099-01-01", path.to_str().unwrap()];
        cmd(&self.tools.dir, "touch", &args);
    }

    fn mkdir(&self, dir: &str) {
        fs::create_dir_all(self.tools.dir.join(dir)).unwrap();
    }

    fn workspaces(&self) -> Vec<String> {
        lines(&self.jj(&["workspace", "list", "-T", r#"stringify(name) ++ "\n""#]))
    }

    /// Descriptions (`-` for none) of the local changes no workspace is on.
    fn left(&self) -> Vec<String> {
        let mut left = lines(&self.jj(&[
            "log",
            "--no-graph",
            "-r",
            "mutable() ~ ::trunk() ~ working_copies()",
            "-T",
            r#"if(description, description.first_line(), "-") ++ "\n""#,
        ]));
        left.sort();
        left
    }
}

#[test]
fn auto_removes_only_idle_workspaces_with_nothing_to_lose() {
    let f = Fixture::new();
    let w = f.clone("w");
    let old = w.long_ago();
    let ws = |name: &str| old.workspace(name, Some("main"));

    ws("idle");
    // Untracked, but build output or a workspace's own.
    let built = ws("built");
    built.write(".gitignore", "target/\n.scratch/\ncache/\nresult\n");
    built.jj(&["commit", "-m", "Ignore"]);
    built.jj(&["bookmark", "set", "main", "-r", "@-"]);
    built.jj(&["git", "push", "-b", "main"]);
    for dir in ["sub/target", ".scratch", "cache"] {
        fs::create_dir_all(built.tools.dir.join(dir)).unwrap();
        built.write(&format!("{dir}/x"), "x");
    }
    for dir in ["cache", "sub/target"] {
        built.write(&format!("{dir}/CACHEDIR.TAG"), "");
    }
    std::os::unix::fs::symlink("/", built.tools.dir.join("result")).unwrap();
    let gone = ws("gone");
    fs::remove_dir_all(&gone.tools.dir).unwrap();

    // Used lately: made now, a file written now, an operation now.
    w.workspace("new", Some("main"));
    let ignored = ws("written");
    fs::create_dir(ignored.tools.dir.join("target")).unwrap();
    ignored.write_later("target/x");
    let used = ws("used");
    used.later()
        .jj(&["bookmark", "create", "elsewhere", "-r", "main"]);
    // With something to lose.
    let unmerged = ws("unmerged");
    unmerged.change("c", "Unmerged c");
    let dirty = ws("dirty");
    dirty.write("d", "d");
    let secrets = ws("secrets");
    secrets.write(".env", "x");
    fs::write(w.tools.dir.join(".git/info/exclude"), ".env\n").unwrap();
    // Not one of `jj wt`.
    old.jj(&[
        "workspace",
        "add",
        "--name",
        "placed",
        "-r",
        "main",
        "../placed",
    ]);
    // In use by a process.
    let open = ws("open");
    let mut sleep = std::process::Command::new("sleep")
        .arg("60")
        .current_dir(&open.tools.dir)
        .spawn()
        .unwrap();

    let before = w.workspaces();
    let dry = tidy_auto(&w.tools, true, true, day());
    let after_dry = w.workspaces();
    let run = tidy_auto(&w.tools, false, true, day());
    sleep.kill().unwrap();
    sleep.wait().unwrap();
    dry.unwrap();
    run.unwrap();
    assert_eq!(before, after_dry);
    assert_eq!(
        w.workspaces(),
        [
            "default", "dirty", "new", "open", "placed", "secrets", "unmerged", "used", "written"
        ]
    );
    assert!(!built.tools.dir.exists());
    assert!(secrets.tools.dir.join(".env").exists());
    assert_eq!(dirty.jj(&["file", "show", "d"]), "d");
}

/// A run must not make workspaces look used for the next one.
#[test]
fn auto_does_not_count_as_use() {
    let f = Fixture::new();
    let w = f.clone("w");
    w.long_ago().workspace("idle", Some("main"));
    let idle = || auto::idle_names(&w.tools, day());
    assert_eq!(idle(), ["idle"]);
    tidy_auto(&w.tools, true, true, day()).unwrap();
    // As `jj sync` and `jj tidy` do from other workspaces.
    workspaces::keeping_fresh(&w.tools, || Ok(())).unwrap();
    assert_eq!(idle(), ["idle"]);
}

#[test]
fn auto_removes_nested_workspaces_first_and_keeps_what_holds_one() {
    let f = Fixture::new();
    let w = f.clone("w");
    let old = w.long_ago();
    let outer = |name: &str| {
        let outer = old.workspace(name, Some("main"));
        let scratch = outer.tools.dir.join(".scratch");
        fs::create_dir(&scratch).unwrap();
        fs::write(scratch.join(".gitignore"), "*\n").unwrap();
        outer
    };
    let both = outer("both");
    both.jj(&[
        "workspace",
        "add",
        "--name",
        "in",
        "-r",
        "main",
        ".scratch/in",
    ]);
    // The inner one's changes are not merged.
    let holds = outer("holds");
    holds.jj(&[
        "workspace",
        "add",
        "--name",
        "busy",
        "-r",
        "main",
        ".scratch/busy",
    ]);
    let busy = Repo {
        tools: Tools {
            dir: holds.tools.dir.join(".scratch/busy"),
            env: holds.tools.env.clone(),
            gh: holds.tools.gh.clone(),
        },
    };
    busy.change("c", "Unmerged c");
    // A git worktree, and one that git has locked.
    let git = outer("git");
    let inner = git.tools.dir.join(".scratch/git");
    let add = ["worktree", "add", "-q", "--detach", inner.to_str().unwrap()];
    cmd(&w.tools.dir, "git", &add);
    let locked = outer("locked");
    cmd(&locked.tools.dir, "git", &["worktree", "lock", "."]);

    // A dry run finds the same.
    let candidates = || {
        let found = auto::would_remove(&w.tools, day());
        found.into_iter().collect::<Vec<_>>()
    };
    assert_eq!(candidates(), ["both", "in"]);
    tidy_auto(&w.tools, false, true, day()).unwrap();
    assert_eq!(
        w.workspaces(),
        ["busy", "default", "git", "holds", "locked"]
    );
}

#[test]
fn auto_abandons_only_old_changes_that_nothing_builds_on() {
    let f = Fixture::new();
    let w = f.clone("w");
    let old = w.long_ago();
    let on_main = |repo: &Repo, file: &str, message: &str| {
        repo.jj(&["new", "main"]);
        repo.change(file, message);
    };
    // Squash-merged below: `merged`, one under unmerged work, one under
    // another workspace, one new, one still a branch on origin.
    on_main(&old, "b", "Merged");
    on_main(&old, "c", "Merged below");
    old.change("d", "Unmerged");
    on_main(&old, "e", "Merged in use");
    old.jj(&["workspace", "add", "--name", "user", "-r", "@-", "../user"]);
    on_main(&old, "g", "Merged on origin");
    old.jj(&["bookmark", "create", "feat", "-r", "@-"]);
    old.jj(&["git", "push", "-b", "feat"]);
    on_main(&w, "h", "Merged new");
    // Empty ones: old, described, new.
    old.jj(&["new", "main"]);
    old.jj(&["new", "main", "-m", "Planned"]);
    w.jj(&["new", "main"]);
    w.jj(&["new", "--no-edit", "main"]);

    let other = f.clone("other");
    on(&other.tools, None).unwrap();
    for file in ["b", "c", "e", "g", "h"] {
        other.write(file, file);
    }
    other.jj(&["commit", "-m", "All (#1)"]);
    push(&other.tools, None).unwrap();

    tidy_auto(&w.tools, true, false, day()).unwrap();
    assert!(w.left().contains(&"Merged".to_owned()));
    tidy_auto(&w.tools, false, false, day()).unwrap();
    assert_eq!(
        w.left(),
        [
            "-",
            "Merged below",
            "Merged in use",
            "Merged new",
            "Merged on origin",
            "Planned",
            "Unmerged"
        ]
    );
    // None of them moved.
    assert_eq!(
        w.jj(&["log", "--no-graph", "-r", "conflicts()", "-T", "commit_id"]),
        ""
    );
}

/// `feat` moved locally to `Local b` and on origin to `Remote b`, or was
/// deleted there.
fn conflicted(f: &Fixture, deleted: bool) -> Repo {
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("a1", "Feat");
    push(&w.tools, Some("feat")).unwrap();
    let other = f.clone("other");
    other.jj(&["bookmark", "track", "feat@origin"]);
    if deleted {
        other.jj(&["bookmark", "delete", "feat"]);
    } else {
        other.jj(&["new", "feat"]);
        other.change("b", "Remote b");
        other.jj(&["bookmark", "set", "feat", "-r", "@-"]);
    }
    other.jj(&["git", "push", "-b", "feat"]);
    w.change("b", "Local b");
    w.jj(&["bookmark", "set", "feat", "-r", "@-"]);
    w
}

impl Repo {
    fn conflicts(&self) -> String {
        self.jj(&[
            "bookmark",
            "list",
            "--conflicted",
            "-T",
            "if(!remote, name)",
        ])
    }
}

#[test]
fn tidy_gives_conflicted_bookmarks_origins_version() {
    for auto in [false, true] {
        let f = Fixture::new();
        let w = conflicted(&f, false);
        let run = |dry_run| {
            if auto {
                tidy_auto(&w.tools, dry_run, false, day()).unwrap();
            } else {
                tidy(&w.tools, dry_run, false, &mut |_| false).unwrap();
            }
        };
        run(true);
        assert_eq!(w.conflicts(), "feat");
        run(false);
        assert_eq!(w.conflicts(), "");
        assert!(resolves(
            &w.tools,
            r#"feat & feat@origin & description(substring:"Remote b")"#
        ));
        // The local version stays, without the bookmark.
        assert!(w.left().contains(&"Local b".to_owned()), "{:?}", w.left());
    }
}

#[test]
fn tidy_forgets_conflicted_bookmarks_gone_from_origin_only_when_merged() {
    let f = Fixture::new();
    let w = conflicted(&f, true);
    tidy_auto(&w.tools, false, false, day()).unwrap();
    assert_eq!(w.conflicts(), "feat");
    let other = f.clone("third");
    on(&other.tools, None).unwrap();
    other.write("a1", "a1");
    other.write("b", "b");
    other.jj(&["commit", "-m", "Feat and b (#1)"]);
    push(&other.tools, None).unwrap();
    tidy_auto(&w.tools, false, false, day()).unwrap();
    assert_eq!(w.jj(&["bookmark", "list", "-T", r#"name ++ " ""#]), "main ");
}

/// What an idle workspace may hold that jj does not have: each keeps it.
#[test]
fn auto_keeps_workspaces_with_files_not_in_jj() {
    let f = Fixture::new();
    let w = f.clone("w");
    let old = w.long_ago();
    old.jj(&["new", "main"]);
    for dir in [".claude/skills", "docs"] {
        old.mkdir(dir);
        old.write(&format!("{dir}/x"), "x");
    }
    old.jj(&["commit", "-m", "Docs"]);
    old.jj(&["bookmark", "set", "main", "-r", "@-"]);
    old.jj(&["git", "push", "-b", "main"]);
    old.jj(&["new", "main"]);
    old.jj(&[
        "config",
        "set",
        "--repo",
        "snapshot.max-new-file-size",
        "10",
    ]);
    let ws = |name: &str| old.workspace(name, Some("main"));
    let large = "larger than the limit";

    ws("idle");
    // Too large for jj to track, below names of build output and caches.
    ws("skill").write(".claude/skills/big", large);
    let target = ws("target");
    target.mkdir("docs/target");
    target.write("docs/target/data", large);
    // git has it, jj does not.
    let git = ws("git");
    fs::write(w.tools.dir.join(".git/info/exclude"), ".env\n").unwrap();
    git.write(".env", "x");
    cmd(&git.tools.dir, "git", &["add", "-f", ".env"]);
    // jj does not see the edit.
    let sparse = ws("sparse");
    sparse.jj(&["sparse", "set", "--clear", "--add", "docs"]);
    sparse.write("a", "edited");
    // Repositories, whose commits may be nowhere else.
    let scratch = ws("scratch");
    scratch.mkdir(".scratch/lib/.git");
    let bare = ws("bare");
    bare.mkdir(".scratch/x");
    let init = ["init", "-q", "--bare", ".scratch/x/y.git"];
    cmd(&bare.tools.dir, "git", &init);
    let own = ws("own");
    fs::remove_file(own.tools.dir.join(".git")).unwrap();
    cmd(&own.tools.dir, "git", &["init", "-q"]);
    let nested = ws("nested");
    nested.mkdir("lib");
    cmd(&nested.tools.dir.join("lib"), "git", &["init", "-q"]);

    tidy_auto(&w.tools, false, true, day()).unwrap();
    assert_eq!(
        w.workspaces(),
        [
            "bare", "default", "git", "nested", "own", "scratch", "skill", "sparse", "target"
        ]
    );
}

#[test]
fn auto_sees_a_workspace_that_wt_changed_to() {
    let f = Fixture::new();
    let w = f.clone("w");
    let ws = w.long_ago().workspace("feat", Some("main"));
    assert_eq!(auto::idle_names(&w.tools, day()), ["feat"]);
    w.workspace("feat", None);
    let used = ws.tools.dir.join(workspaces::USED);
    assert!(used.is_file());
    cmd(
        f.path(),
        "touch",
        &["-d", "2099-01-01", used.to_str().unwrap()],
    );
    assert_eq!(auto::idle_names(&w.tools, day()), [""; 0]);
}

/// By their change time, which `touch` does not set back.
#[test]
fn auto_sees_files_moved_in_with_an_old_time() {
    let f = Fixture::new();
    let w = f.clone("w");
    let ws = w.long_ago().workspace("moved", Some("main"));
    ws.write("b", "b");
    let args = ["-exec", "touch", "-h", "-d", "2020-01-01", "{}", "+"];
    let dir = ws.tools.dir.to_str().unwrap();
    cmd(f.path(), "find", &[&[dir][..], &args].concat());
    assert_eq!(auto::idle_names(&w.tools, Idle::days(1).unwrap()), [""; 0]);
}

/// Someone edits a tracked file while tidy runs: the last check sees it.
#[test]
fn auto_keeps_a_workspace_edited_during_the_run() {
    // `jj file list` is among the last checks, after the snapshot.
    edited_during_the_run("file", false);
}

/// The same in a stale workspace, whose files an update would replace: the
/// trial rebase is after the first check and before the update.
#[test]
fn auto_does_not_update_a_stale_workspace_edited_during_the_run() {
    edited_during_the_run("--no-integrate-operation", true);
}

/// Tidy while a file in an idle workspace is edited as `jj <first> ...` runs.
fn edited_during_the_run(first: &str, stale: bool) {
    let f = Fixture::new();
    let mut w = f.clone("w");
    let old = w.long_ago();
    let ws = old.workspace("resumed", Some("main"));
    if stale {
        old.jj(&["rebase", "-r", "resumed@", "-d", "root()"]);
    }
    let bin = f.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let path = std::env::var_os("PATH").unwrap();
    let jj = std::env::split_paths(&path)
        .map(|dir| dir.join("jj"))
        .find(|jj| jj.is_file())
        .unwrap();
    let file = ws.tools.dir.join("a");
    let wrapper = format!(
        "#!/bin/sh\ncase \"$1\" in {2}) echo edited > '{0}'; touch -d 2099-01-01 '{0}' ;; esac\nexec '{1}' \"$@\"\n",
        file.display(),
        jj.display(),
        first
    );
    fs::write(bin.join("jj"), wrapper).unwrap();
    cmd(&bin, "chmod", &["+x", "jj"]);
    let dirs = std::iter::once(bin).chain(std::env::split_paths(&path));
    let path = std::env::join_paths(dirs).unwrap();
    w.tools.env.push(("PATH".into(), path));
    tidy_auto(&w.tools, false, true, day()).unwrap();
    assert_eq!(fs::read_to_string(file).unwrap(), "edited\n");
    assert_eq!(w.workspaces(), ["default", "resumed"]);
}

/// Names that a revset takes only in quotes.
#[test]
fn auto_with_names_in_need_of_quotes() {
    let f = Fixture::new();
    let w = f.clone("w");
    let old = w.long_ago();
    old.workspace("idle#1", Some("main"));
    let used = old.workspace("used(x)", Some("main"));
    used.write_later("b");
    let at = |repo: &Repo| repo.jj(&["log", "--no-graph", "-r", "@", "-T", "change_id"]);
    let before = at(&used);
    tidy_auto(&w.tools, true, true, day()).unwrap();
    tidy_auto(&w.tools, false, true, day()).unwrap();
    assert_eq!(w.workspaces(), ["default", "used(x)"]);
    assert_eq!(at(&used), before);
    assert_eq!(used.jj(&["file", "show", "b"]), "x");
}

#[test]
fn auto_with_stale_workspaces() {
    let f = Fixture::new();
    let w = f.clone("w");
    let old = w.long_ago();
    let stale = old.workspace("stale", Some("main"));
    // Their files change from another workspace, the default one's too.
    let other = old.workspace("other", Some("main"));
    other.jj(&["rebase", "-r", "stale@ | default@", "-d", "root()"]);
    let ops = || {
        w.jj(&[
            "--ignore-working-copy",
            "op",
            "log",
            "--no-graph",
            "-T",
            "id",
        ])
    };
    assert!(w.tools.jj(&["status"]).is_err());
    let before = ops();
    // It does not replace edits there that jj has not seen.
    w.write("a", "unsaved");
    for dry_run in [true, false] {
        let e = tidy_auto(&w.tools, dry_run, true, day()).unwrap_err();
        assert!(e.contains("jj workspace update-stale"), "{e}");
    }
    assert_eq!(ops(), before);
    assert_eq!(
        fs::read_to_string(w.tools.dir.join("a")).unwrap(),
        "unsaved"
    );
    old.jj(&["workspace", "update-stale"]);
    tidy_auto(&w.tools, false, true, day()).unwrap();
    // It wrote to the stale one: kept for now.
    assert_eq!(w.workspaces(), ["default", "stale"]);
    tidy_auto(&w.tools, false, true, day()).unwrap();
    assert_eq!(w.workspaces(), ["default"]);
    assert!(!stale.tools.dir.exists());
}

#[test]
fn auto_dry_run_records_nothing() {
    let f = Fixture::new();
    let w = f.clone("w");
    let ws = w.long_ago().workspace("dirty", Some("main"));
    ws.write("b", "b");
    let ops = || {
        w.jj(&[
            "--ignore-working-copy",
            "op",
            "log",
            "--no-graph",
            "-T",
            "id",
        ])
    };
    let before = ops();
    tidy_auto(&w.tools, true, true, day()).unwrap();
    assert_eq!(ops(), before);
}

#[test]
fn tidy_with_conflicted_bookmarks_in_need_of_quotes() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Feat");
    let name = r#""dep/@types#1""#;
    w.jj(&["bookmark", "create", name, "-r", "@-"]);
    w.jj(&["git", "push", "-b", r#"exact:"dep/@types#1""#]);
    let other = f.clone("other");
    other.jj(&["bookmark", "track", r#""dep/@types#1"@origin"#]);
    other.jj(&["new", name]);
    other.change("c", "Remote c");
    other.jj(&["bookmark", "set", name, "-r", "@-"]);
    other.jj(&["git", "push", "-b", r#"exact:"dep/@types#1""#]);
    w.change("d", "Local d");
    w.jj(&["bookmark", "set", name, "-r", "@-"]);
    w.jj(&["git", "fetch"]);
    assert_ne!(w.conflicts(), "");
    tidy_auto(&w.tools, false, true, day()).unwrap();
    assert_eq!(w.conflicts(), "");
    assert!(resolves(
        &w.tools,
        r#""dep/@types#1" & "dep/@types#1"@origin"#
    ));
}

#[test]
fn tidy_tracks_branches_in_need_of_quotes() {
    let f = Fixture::new();
    let w = f.clone("w");
    on(&w.tools, None).unwrap();
    w.change("b", "Add b");
    w.jj(&["bookmark", "create", r#""fix#2""#, "-r", "@-"]);
    cmd(&w.tools.dir, "git", &["push", "-q", "origin", "fix#2"]);
    w.jj(&["git", "fetch"]);
    let untracked = || {
        w.jj(&[
            "bookmark",
            "list",
            "--all-remotes",
            "-T",
            r#"if(remote == "origin" && !tracked, name)"#,
        ])
    };
    assert_ne!(untracked(), "");
    tidy(&w.tools, false, true, &mut |_| false).unwrap();
    assert_eq!(untracked(), "");
}

/// For `auto_ignores_its_own_starting_children`: a child with this program.
#[test]
#[ignore = "waits to be killed"]
fn waits() {
    std::thread::sleep(Duration::from_secs(60));
}

/// A child of tidy that has not started its program yet has the files open
/// that tidy has. It looks like one that runs tidy's own program.
#[cfg(target_os = "linux")]
#[test]
fn auto_ignores_its_own_starting_children() {
    let f = Fixture::new();
    let w = f.clone("w");
    let ws = w.long_ago().workspace("idle", Some("main"));
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "flow::tests::waits"])
        .current_dir(&ws.tools.dir)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let idle = auto::idle_names(&w.tools, day());
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(idle, ["idle"]);
}
