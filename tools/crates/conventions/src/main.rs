//! `conventions`: link shared agent conventions (rules, skills) into a project.
//!
//! `init` writes the project's instructions and session hook before running
//! `sync`. Subsequent sessions run `sync` directly. With repeated `--source`
//! options each layer comes from the first directory that contains it.

mod direnv;
mod init;
mod repo;
mod sandbox;
mod sync;

use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};

/// Link shared agent conventions (rules, skills) into a project.
///
/// Run from the project directory: the root of a git checkout, git worktree
/// or jj workspace, or a directory in it.
#[derive(Debug, Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Clone or update the conventions (or use a directory of the checkout),
    /// link rules and skills, print what the agent should read.
    Sync {
        /// Print less when this agent already loads the links natively. For
        /// Claude Code also run `claude-sandbox` and write the allowed direnv
        /// environment into `$CLAUDE_ENV_FILE`.
        #[arg(long)]
        agent: Option<Agent>,
        #[command(flatten)]
        source: Source,
    },
    /// Add the AGENTS.md block and Claude Code hook, then sync.
    Init {
        /// The Claude Code hook exits at once, before Nix, when this
        /// environment variable is `1`, `true` or `yes`, for a project whose
        /// other hook runs the sync itself. Repeated: when all of them are.
        /// Only the hook command changes; re-run `init` with it to keep it.
        #[arg(long = "skip-if-env", value_name = "NAME")]
        skip_if_env: Vec<String>,
        #[command(flatten)]
        source: Source,
    },
    /// Let Claude Code's Bash sandbox run jj: add the paths of the jj
    /// repository to `.claude/settings.local.json`. Does nothing outside jj,
    /// or when the environment variable `CONVENTIONS_CLAUDE_SANDBOX` is `0`.
    ClaudeSandbox,
}

#[derive(Debug, Args)]
struct Source {
    /// Conventions repository to clone if missing.
    #[arg(
        long,
        default_value = "https://github.com/twoblinks/conventions",
        conflicts_with = "dir"
    )]
    url: String,
    /// Use the conventions in this directory of the checkout instead of a
    /// clone, relative to the workspace root (a monorepo that holds them,
    /// e.g. `conventions`). Nothing is cloned or updated. Repeat it for
    /// layers in several directories: each layer comes from the first one
    /// that has it, and the first holds the tool's flake (`init`).
    #[arg(long = "source", value_name = "DIR")]
    dir: Vec<PathBuf>,
    /// Layers to use, e.g. `general team` for `general` and a layer of your own.
    #[arg(default_value = "general")]
    layers: Vec<String>,
}

impl Source {
    fn origin(&self) -> sync::Origin<'_> {
        if self.dir.is_empty() {
            sync::Origin::Url(&self.url)
        } else {
            sync::Origin::Dirs(&self.dir)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, ValueEnum)]
enum Agent {
    Claude,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let project = Path::new(".");
    let result = match &cli.command {
        Command::Sync { agent, source } => {
            let claude = *agent == Some(Agent::Claude);
            let out = sync::run(project, source.origin(), &source.layers, claude);
            if claude {
                claude_session_start(project);
            }
            out
        }
        Command::ClaudeSandbox => {
            claude_sandbox(project, OnOptOut::Explain).map(|()| String::new())
        }
        Command::Init {
            skip_if_env,
            source,
        } => init::run(project, source.origin(), &source.layers, skip_if_env).and_then(|()| {
            let out = sync::run(project, source.origin(), &source.layers, false)?;
            Ok(format!(
                "{out}\nUpdated AGENTS.md and .claude/settings.json. Review and commit them.\n"
            ))
        }),
    };
    match result {
        Ok(out) => {
            print!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("conventions: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The rest of Claude Code's `SessionStart` hook. Hooks run outside the
/// sandbox, so the settings can be written here also when Bash cannot.
/// Problems are reported, not fatal: the conventions are linked already.
fn claude_session_start(project: &Path) {
    if let Err(e) = claude_sandbox(project, OnOptOut::Quiet) {
        eprintln!("conventions: {}: {e}", sandbox::SETTINGS);
    }
    let Some(env_file) = std::env::var_os("CLAUDE_ENV_FILE").filter(|f| !f.is_empty()) else {
        return;
    };
    if let Err(e) = direnv::export(Path::new("direnv"), project, Path::new(&env_file)) {
        eprintln!("conventions: direnv environment not exported: {e}");
    }
}

/// Set to `0` where commands do not run in Claude Code's Bash sandbox (e.g.
/// in a sandbox of their own): `claude-sandbox` then does nothing.
const SANDBOX_OPT_OUT: &str = "CONVENTIONS_CLAUDE_SANDBOX";

fn sandbox_opted_out(value: Option<&OsStr>) -> bool {
    value.is_some_and(|v| v == "0")
}

/// What `claude-sandbox` does when [`SANDBOX_OPT_OUT`] turns it off.
#[derive(Debug, Clone, Copy, PartialEq)]
enum OnOptOut {
    /// Run as `conventions claude-sandbox`: one line that says why.
    Explain,
    /// From the session start hook: nothing.
    Quiet,
}

fn claude_sandbox(project: &Path, on_opt_out: OnOptOut) -> std::io::Result<()> {
    claude_sandbox_with(
        project,
        std::env::var_os(SANDBOX_OPT_OUT).as_deref(),
        on_opt_out,
        &mut std::io::stderr(),
    )
}

/// `opt_out`: the value of [`SANDBOX_OPT_OUT`]. Messages go to `err`.
fn claude_sandbox_with(
    project: &Path,
    opt_out: Option<&OsStr>,
    on_opt_out: OnOptOut,
    err: &mut dyn Write,
) -> std::io::Result<()> {
    if sandbox_opted_out(opt_out) {
        if on_opt_out == OnOptOut::Explain {
            writeln!(
                err,
                "conventions: {SANDBOX_OPT_OUT}=0, not changing {}",
                sandbox::SETTINGS
            )?;
        }
        return Ok(());
    }
    match sandbox::run(project)? {
        sandbox::Outcome::Written => {
            writeln!(
                err,
                "conventions: added the jj paths to {}",
                sandbox::SETTINGS
            )?;
        }
        // From a sandboxed command, often Claude Code's own; its session
        // start hook writes the settings.
        sandbox::Outcome::Denied => writeln!(
            err,
            "conventions: not allowed to write {} from this command; Claude \
             Code's session start hook writes it (in another sandbox, \
             {SANDBOX_OPT_OUT}=0 skips this step)",
            sandbox::SETTINGS
        )?,
        sandbox::Outcome::NoJj | sandbox::Outcome::Unchanged => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("conventions").chain(args.iter().copied()))
    }

    #[test]
    fn sandbox_opt_out_only_for_zero() {
        assert!(sandbox_opted_out(Some(OsStr::new("0"))));
        for value in ["", "1", "false", "no", " 0", "00"] {
            assert!(!sandbox_opted_out(Some(OsStr::new(value))), "{value:?}");
        }
        assert!(!sandbox_opted_out(None));
    }

    /// A secondary jj workspace, which needs the settings.
    fn second_workspace(dir: &Path) -> PathBuf {
        use crate::repo::tests::run as cmd;
        let main = dir.join("main");
        std::fs::create_dir(&main).unwrap();
        cmd(&main, "jj", &["git", "init", "--colocate"]);
        cmd(&main, "jj", &["workspace", "add", "../second"]);
        dir.join("second")
    }

    fn run_claude_sandbox(project: &Path, opt_out: Option<&str>, on_opt_out: OnOptOut) -> String {
        let mut err = Vec::new();
        claude_sandbox_with(project, opt_out.map(OsStr::new), on_opt_out, &mut err).unwrap();
        String::from_utf8(err).unwrap()
    }

    #[test]
    fn opted_out_claude_sandbox_writes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let second = second_workspace(tmp.path());
        let settings = second.join(sandbox::SETTINGS);

        // The session start hook: not a word.
        assert_eq!(run_claude_sandbox(&second, Some("0"), OnOptOut::Quiet), "");
        assert!(!settings.exists());
        // By hand: one line that says why.
        assert_eq!(
            run_claude_sandbox(&second, Some("0"), OnOptOut::Explain),
            "conventions: CONVENTIONS_CLAUDE_SANDBOX=0, not changing .claude/settings.local.json\n"
        );
        assert!(!settings.exists());
        // Any other value writes them.
        let err = run_claude_sandbox(&second, Some("1"), OnOptOut::Quiet);
        assert!(err.contains("added the jj paths"), "{err}");
        assert!(settings.exists());
    }

    #[test]
    fn cli_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn defaults() {
        let Command::Sync { agent, source } = parse(&["sync"]).unwrap().command else {
            panic!("expected sync");
        };
        assert_eq!(agent, None);
        assert_eq!(source.layers, ["general"]);
        assert_eq!(source.url, "https://github.com/twoblinks/conventions");
        assert_eq!(source.dir, Vec::<PathBuf>::new());
        assert!(matches!(source.origin(), sync::Origin::Url(u) if u == source.url));
    }

    #[test]
    fn local_source() {
        let cli = parse(&["init", "--source", "conventions", "general", "team"]).unwrap();
        let Command::Init {
            source,
            skip_if_env,
        } = cli.command
        else {
            panic!("expected init");
        };
        assert_eq!(source.layers, ["general", "team"]);
        assert_eq!(skip_if_env, Vec::<String>::new());
        assert!(
            matches!(source.origin(), sync::Origin::Dirs(d) if d == [PathBuf::from("conventions")])
        );
        let cli = parse(&["sync", "--agent", "claude", "--source", "c"]).unwrap();
        let Command::Sync { source, .. } = cli.command else {
            panic!("expected sync");
        };
        assert!(matches!(source.origin(), sync::Origin::Dirs(d) if d == [PathBuf::from("c")]));
    }

    #[test]
    fn flags_and_layers() {
        let cli = parse(&["sync", "--agent", "claude", "general", "--url", "u", "team"]).unwrap();
        let Command::Sync { agent, source } = cli.command else {
            panic!("expected sync");
        };
        assert_eq!(agent, Some(Agent::Claude));
        assert_eq!(source.url, "u");
        assert_eq!(source.layers, ["general", "team"]);
    }

    #[test]
    fn skip_if_env_is_repeated_and_only_for_init() {
        let cli = parse(&[
            "init",
            "--skip-if-env",
            "A",
            "--skip-if-env",
            "B",
            "general",
        ])
        .unwrap();
        let Command::Init { skip_if_env, .. } = cli.command else {
            panic!("expected init");
        };
        assert_eq!(skip_if_env, ["A", "B"]);
        assert!(parse(&["sync", "--skip-if-env", "A"]).is_err());
    }

    #[test]
    fn errors() {
        assert!(parse(&[]).is_err());
        assert!(parse(&["frob"]).is_err());
        assert!(parse(&["sync", "--agent", "other"]).is_err());
        assert!(parse(&["init", "--agent", "claude"]).is_err());
        assert!(parse(&["claude-sandbox", "general"]).is_err());
        assert!(parse(&["sync", "--source", "c", "--url", "u"]).is_err());
        assert!(parse(&["sync", "--source"]).is_err());
    }
}
