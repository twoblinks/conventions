//! `jjx`: fetch, push, sync, pull request and workspace helpers for jj. jj
//! aliases run it (`jj util exec -- jjx <command>`), see `nix/jj/`.
//!
//! The shell uses the path printed by `wt` to enter a workspace and the
//! one printed by `wr` to return to the default workspace after removal.

mod flow;
mod run;

use std::io::{BufRead, IsTerminal};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Fetch, push, sync and pull request helpers for jj, on the remote `origin`.
///
/// Run in a jj workspace, usually through the jj aliases of the same names.
#[derive(Debug, Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Fetch and start a new change on BOOKMARK@origin (default: trunk).
    On { bookmark: Option<String> },
    /// Move the closest bookmark not on trunk (or NAME) to the nearest
    /// described change and push it; without one, trunk's bookmark when it
    /// is alone there.
    Push {
        /// Bookmark to create or move instead of the closest one not on
        /// trunk.
        #[arg(short, long)]
        bookmark: Option<String>,
    },
    /// Push the change on its own bookmark (push-<change id> after the
    /// prefix in `CONVENTIONS_BRANCH_PREFIX`, when it has none) and open a
    /// pull request, or print the open one. On top of a bookmark with an
    /// open pull request, the change goes into that one, unless `-b` names
    /// a new bookmark: then it gets a pull request against that branch.
    Pr {
        /// Bookmark to push instead of the closest one not on trunk; a new
        /// one starts a pull request of its own. Also after the arguments
        /// for gh.
        #[arg(short, long)]
        bookmark: Option<String>,
        /// Further arguments for `gh pr create`, e.g. `--draft`. After
        /// `--` all of them, also gh's own `-b`.
        // clap takes everything from the first of them on, also a later
        // `-b`: `pr_args` takes that back.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        gh_args: Vec<String>,
    },
    /// Fetch and rebase the stack onto BASE@origin (default: the branch it
    /// forked from, else trunk).
    Sync { base: Option<String> },
    /// Fetch a branch (default: the closest bookmark not on trunk) or pull
    /// request number, track it and put the local changes on top.
    Pull { target: Option<String> },
    /// Fetch and abandon the local changes that are already on trunk (e.g.
    /// squash-merged); other changes stay where they are. Then offer to
    /// remove the workspaces that hold nothing else, with their cargo build
    /// directories. Conflicted bookmarks get origin's version.
    Tidy {
        /// Only show the changes and workspaces.
        #[arg(short = 'n', long)]
        dry_run: bool,
        /// Do not fetch: use trunk as fetched last. Also what happens when
        /// the fetch cannot reach origin.
        #[arg(long)]
        offline: bool,
        /// Ask nothing, for a timer: remove only workspaces unused for
        /// `--idle-days`, without files that jj does not have, and abandon only
        /// merged and empty changes that old, on which nothing builds.
        #[arg(long)]
        auto: bool,
        /// Days without use after which --auto takes something.
        #[arg(long, requires = "auto", default_value_t = 7,
              value_parser = clap::value_parser!(u32).range(1..=3650))]
        idle_days: u32,
    },
    /// Print the root of workspace NAME, made in .claude/worktrees/NAME of the
    /// default workspace when there is none (default: the default
    /// workspace's). The `jj` shell function changes to it.
    Wt {
        name: Option<String>,
        /// Revision to start a new workspace on (default: trunk, after a
        /// fetch).
        #[arg(short, long, requires = "name")]
        revision: Option<String>,
    },
    /// Remove workspace NAME (default: the current one): forget it and
    /// delete its directory and cargo's build directories of it. Print the
    /// default workspace's root, which the `jj` shell function changes to.
    Wr {
        name: Option<String>,
        /// Keep external Cargo build caches without probing them. Caches
        /// inside the workspace are still removed with its directory.
        #[arg(long)]
        keep_external_cargo_cache: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let tools = run::Tools::new();
    let result = match &cli.command {
        Command::On { bookmark } => flow::on(&tools, bookmark.as_deref()),
        Command::Push { bookmark } => flow::push(&tools, bookmark.as_deref()).map(drop),
        Command::Pr { bookmark, gh_args } => pr_args(
            bookmark.as_deref(),
            gh_args,
            after_dashes(std::env::args_os()),
        )
        .and_then(|(bookmark, gh_args)| flow::pr(&tools, bookmark.as_deref(), &gh_args)),
        Command::Sync { base } => flow::sync(&tools, base.as_deref()),
        Command::Pull { target } => flow::pull(&tools, target.as_deref()),
        Command::Tidy {
            dry_run,
            offline,
            auto: true,
            idle_days,
        } => flow::Idle::days(*idle_days)
            .and_then(|idle| flow::tidy_auto(&tools, *dry_run, *offline, idle)),
        Command::Tidy {
            dry_run, offline, ..
        } => flow::tidy(&tools, *dry_run, *offline, &mut confirm),
        Command::Wt { name, revision } => flow::wt(&tools, name.as_deref(), revision.as_deref()),
        Command::Wr {
            name,
            keep_external_cargo_cache,
        } => flow::wr(&tools, name.as_deref(), *keep_external_cargo_cache),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("jjx: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `jj pr`'s bookmark and arguments for gh, from what clap parsed: a `-b` or
/// `--bookmark` among the arguments for gh is the bookmark too (`jj pr
/// --draft -b feat`, also `-bfeat` and `-b=feat`). Otherwise gh would take `-b feat` as the pull
/// request's body, or not see it at all when the pull request is open.
/// The last `verbatim` arguments, those after `--`, are all for gh.
fn pr_args(
    bookmark: Option<&str>,
    args: &[String],
    verbatim: usize,
) -> Result<(Option<String>, Vec<String>), String> {
    let (args, verbatim) = args.split_at(args.len().saturating_sub(verbatim));
    // clap keeps a `--` after the first argument for gh, and drops one
    // before it.
    let args = args.strip_suffix(&["--".to_owned()]).unwrap_or(args);
    let mut bookmarks: Vec<String> = bookmark.map(str::to_owned).into_iter().collect();
    let mut gh_args = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "-b" || arg == "--bookmark" {
            let name = args
                .next()
                .ok_or_else(|| format!("{arg} needs a bookmark name"))?;
            bookmarks.push(name.clone());
        } else if let Some(name) = arg.strip_prefix("--bookmark=") {
            bookmarks.push(name.to_owned());
        } else if let Some(name) = arg.strip_prefix("-b")
            && !arg.starts_with("--")
        {
            // `-bfeat` and `-b=feat`, as clap reads them.
            bookmarks.push(name.strip_prefix('=').unwrap_or(name).to_owned());
        } else {
            gh_args.push(arg.clone());
        }
    }
    if bookmarks.len() > 1 {
        return Err(format!(
            "several bookmarks named ({}); a pull request has one. For gh's own -b: jj pr -- -b <body>",
            bookmarks.join(", ")
        ));
    }
    gh_args.extend_from_slice(verbatim);
    Ok((bookmarks.pop(), gh_args))
}

/// How many of the command line's arguments follow its first `--`.
fn after_dashes<S: AsRef<std::ffi::OsStr>>(args: impl IntoIterator<Item = S>) -> usize {
    args.into_iter()
        .skip_while(|arg| arg.as_ref() != "--")
        .skip(1)
        .count()
}

/// Ask `question` on the terminal; no without one.
fn confirm(question: &str) -> bool {
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        eprintln!("jjx: {question} No: not a terminal");
        return false;
    }
    eprint!("jjx: {question} [y/N] ");
    let mut answer = String::new();
    stdin.lock().read_line(&mut answer).is_ok() && matches!(answer.trim(), "y" | "Y" | "yes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("jjx").chain(args.iter().copied()))
    }

    #[test]
    fn cli_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn pr_passes_gh_args() {
        let cli = parse(&["pr", "-b", "feat", "--draft", "--title", "T"]).unwrap();
        let Command::Pr { bookmark, gh_args } = cli.command else {
            panic!("expected pr");
        };
        assert_eq!(bookmark.as_deref(), Some("feat"));
        assert_eq!(gh_args, ["--draft", "--title", "T"]);
    }

    /// `jj pr`'s bookmark and arguments for gh, as `main` gets them.
    fn pr(args: &[&str]) -> Result<(Option<String>, Vec<String>), String> {
        let Command::Pr { bookmark, gh_args } = parse(args).unwrap().command else {
            panic!("expected pr");
        };
        pr_args(bookmark.as_deref(), &gh_args, after_dashes(args))
    }

    #[test]
    fn pr_takes_the_bookmark_after_gh_args() {
        let draft = vec!["--draft".to_owned()];
        for args in [
            &["pr", "--draft", "-b", "feat"][..],
            &["pr", "--draft", "--bookmark", "feat"],
            &["pr", "--draft", "--bookmark=feat"],
            &["pr", "--draft", "-bfeat"],
            &["pr", "--draft", "-b=feat"],
            &["pr", "-bfeat", "--draft"],
            &["pr", "-b=feat", "--draft"],
            &["pr", "-b", "feat", "--draft"],
        ] {
            assert_eq!(
                pr(args),
                Ok((Some("feat".to_owned()), draft.clone())),
                "{args:?}"
            );
        }
        assert_eq!(pr(&["pr", "--draft"]), Ok((None, draft.clone())));
        assert_eq!(pr(&["pr"]), Ok((None, vec![])));
        // After `--` everything is for gh, whose `-b` is the body.
        let body = ["--draft", "-b", "Body"].map(str::to_owned).to_vec();
        assert_eq!(
            pr(&["pr", "--draft", "--", "-b", "Body"]),
            Ok((None, body.clone()))
        );
        assert_eq!(
            pr(&["pr", "-b", "feat", "--draft", "--", "-b", "Body"]),
            Ok((Some("feat".to_owned()), body))
        );
        assert_eq!(
            pr(&["pr", "-b", "feat", "--", "-b", "Body"]),
            Ok((
                Some("feat".to_owned()),
                vec!["-b".to_owned(), "Body".to_owned()]
            ))
        );
        assert_eq!(
            pr(&["pr", "--", "-b", "Body", "--"]),
            Ok((None, ["-b", "Body", "--"].map(str::to_owned).to_vec()))
        );
        assert_eq!(pr(&["pr", "--draft", "--"]), Ok((None, draft)));
        assert_eq!(
            pr(&["pr", "--draft", "-b"]).unwrap_err(),
            "-b needs a bookmark name"
        );
        assert_eq!(
            pr(&["pr", "-b", "a", "--draft", "-b", "b"]).unwrap_err(),
            "several bookmarks named (a, b); a pull request has one. For gh's own -b: jj pr -- -b <body>"
        );
    }

    #[test]
    fn wr_external_cache_option() {
        for args in [
            vec!["wr", "--keep-external-cargo-cache", "feat"],
            vec!["wr", "feat", "--keep-external-cargo-cache"],
            vec!["wr", "--keep-external-cargo-cache"],
        ] {
            let Command::Wr {
                name,
                keep_external_cargo_cache,
            } = parse(&args).unwrap().command
            else {
                panic!("expected wr");
            };
            assert!(keep_external_cargo_cache);
            assert_eq!(
                name.as_deref(),
                if args.len() == 2 { None } else { Some("feat") }
            );
        }
        let Command::Wr {
            keep_external_cargo_cache,
            ..
        } = parse(&["wr", "feat"]).unwrap().command
        else {
            panic!("expected wr");
        };
        assert!(!keep_external_cargo_cache);
    }

    #[test]
    fn tidy_offline_option() {
        for (args, dry, off) in [
            (&["tidy"][..], false, false),
            (&["tidy", "--offline"][..], false, true),
            (&["tidy", "-n", "--offline"][..], true, true),
        ] {
            let Command::Tidy {
                dry_run,
                offline,
                auto,
                ..
            } = parse(args).unwrap().command
            else {
                panic!("expected tidy");
            };
            assert_eq!((dry_run, offline, auto), (dry, off, false));
        }
    }

    #[test]
    fn tidy_auto_options() {
        for (args, days) in [
            (&["tidy", "--auto"][..], 7),
            (&["tidy", "--auto", "--idle-days", "30"], 30),
        ] {
            let Command::Tidy {
                auto, idle_days, ..
            } = parse(args).unwrap().command
            else {
                panic!("expected tidy");
            };
            assert_eq!((auto, idle_days), (true, days));
        }
        assert!(parse(&["tidy", "--idle-days", "30"]).is_err());
        assert!(parse(&["tidy", "--auto", "--idle-days", "0"]).is_err());
    }

    #[test]
    fn errors() {
        assert!(parse(&[]).is_err());
        assert!(parse(&["sync", "a", "b"]).is_err());
        assert!(parse(&["wt", "-r", "trunk()"]).is_err());
        assert!(parse(&["wr", "a", "b"]).is_err());
    }
}
