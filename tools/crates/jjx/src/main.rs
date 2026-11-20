//! `jjx`: fetch, push, sync, pull request and workspace helpers for jj. jj
//! aliases run it (`jj util exec -- jjx <command>`), see `nix/jj/`.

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
    /// Move the closest bookmark (or NAME) to the nearest described change
    /// and push it.
    Push {
        /// Bookmark to create or move instead of the closest one.
        #[arg(short, long)]
        bookmark: Option<String>,
    },
    /// Push the change on its own bookmark (push-<change id> after the
    /// prefix in `CONVENTIONS_BRANCH_PREFIX`, when it has none) and open a
    /// pull request, or print the open one.
    Pr {
        /// Bookmark to push instead of the closest one.
        #[arg(short, long)]
        bookmark: Option<String>,
        /// Further arguments for `gh pr create`, e.g. `--draft`.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        gh_args: Vec<String>,
    },
    /// Fetch and rebase the stack onto BASE@origin (default: the branch it
    /// forked from, else trunk).
    Sync { base: Option<String> },
    /// Fetch a branch (default: the closest bookmark) or pull request
    /// number, track it and put the local changes on top.
    Pull { target: Option<String> },
    /// Fetch and abandon the local changes that are already on trunk (e.g.
    /// squash-merged); other changes stay where they are. Then offer to
    /// remove the workspaces that hold nothing else, with their cargo build
    /// directories.
    Tidy {
        /// Only show the changes and workspaces.
        #[arg(short = 'n', long)]
        dry_run: bool,
        /// Do not fetch: use trunk as fetched last. Also what happens when
        /// the fetch cannot reach origin.
        #[arg(long)]
        offline: bool,
    },
    /// Print the root of workspace NAME, made in .worktrees/NAME of the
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
        Command::Pr { bookmark, gh_args } => flow::pr(&tools, bookmark.as_deref(), gh_args),
        Command::Sync { base } => flow::sync(&tools, base.as_deref()),
        Command::Pull { target } => flow::pull(&tools, target.as_deref()),
        Command::Tidy { dry_run, offline } => flow::tidy(&tools, *dry_run, *offline, &mut confirm),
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
            let Command::Tidy { dry_run, offline } = parse(args).unwrap().command else {
                panic!("expected tidy");
            };
            assert_eq!((dry_run, offline), (dry, off));
        }
    }

    #[test]
    fn errors() {
        assert!(parse(&[]).is_err());
        assert!(parse(&["sync", "a", "b"]).is_err());
        assert!(parse(&["wt", "-r", "trunk()"]).is_err());
        assert!(parse(&["wr", "a", "b"]).is_err());
    }
}
