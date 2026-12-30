//! `devc`: the repository's dev container, from the host's dev shell. The
//! image is built with Nix (the conventions flake's `flakeModules.devcontainer`)
//! and loaded into Docker or Podman; the container is managed by the dev
//! container CLI from `.devcontainer/devcontainer.json`, as VS Code does.
//! docs/devcontainer.md.
//!
//! `config` and `init` work without a container runtime. `shell` (the
//! default) and `exec` replace this process with the dev container CLI
//! so the caller receives its exit status.

mod devc;
mod run;

use std::os::unix::process::CommandExt;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use devc::{Devc, Settings};

/// The repository's dev container: build its image, start it, enter it.
///
/// Run anywhere in the checkout. The dev shell's `devc` sets the options
/// through the environment.
#[derive(Debug, Parser)]
#[command(version)]
struct Cli {
    #[command(flatten)]
    settings: Settings,
    /// Default: shell.
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Start the container if needed, then a login shell in it.
    Shell,
    /// Run a command in the container, started if needed.
    Exec {
        #[arg(required = true, trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Build the image, then create or start the container; recreate it
    /// when the image changed.
    Up,
    /// Build the image and load it as NAME:latest.
    Build,
    /// Stop the container.
    Stop,
    /// Remove the container.
    Rm,
    /// Print the generated devcontainer.json.
    Config,
    /// Write it to .devcontainer/devcontainer.json.
    Init,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let tools = run::Tools::new();
    let result = match cli.command {
        // Without a container runtime.
        Some(Command::Config) => devc::print_config(&cli.settings),
        Some(Command::Init) => devc::init(&cli.settings, &tools),
        command => Devc::new(cli.settings, tools).and_then(|devc| containers(&devc, command)),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("devc: {e}");
            ExitCode::FAILURE
        }
    }
}

fn containers(devc: &Devc, command: Option<Command>) -> Result<(), String> {
    match command {
        None | Some(Command::Shell) => {
            devc.up()?;
            let mut shell = devc.exec(&["bash".into(), "-l".into()]);
            Err(format!("devcontainer: {}", shell.exec()))
        }
        Some(Command::Exec { command }) => {
            if devc.container(true)?.is_none() {
                devc.up()?;
            }
            Err(format!("devcontainer: {}", devc.exec(&command).exec()))
        }
        Some(Command::Up) => devc.up(),
        Some(Command::Build) => devc.build(),
        Some(Command::Stop) => devc.stop(),
        Some(Command::Rm) => devc.remove(),
        Some(Command::Config | Command::Init) => unreachable!("handled without a runtime"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        let base = ["devc", "--name", "n", "--config", "/c.json"];
        Cli::try_parse_from(base.iter().chain(args).copied())
    }

    #[test]
    fn cli_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn defaults() {
        let cli = parse(&[]).unwrap();
        assert!(cli.command.is_none());
        assert_eq!(cli.settings.flake, "nix");
        assert_eq!(cli.settings.attr, "devcontainer");
    }

    #[test]
    fn exec_passes_its_arguments() {
        let cli = parse(&["exec", "ls", "-la", "--color"]).unwrap();
        let Some(Command::Exec { command }) = cli.command else {
            panic!("expected exec");
        };
        assert_eq!(command, ["ls", "-la", "--color"]);
    }

    #[test]
    fn errors() {
        assert!(parse(&["exec"]).is_err());
        assert!(parse(&["up", "x"]).is_err());
        assert!(Cli::try_parse_from(["devc", "--config", "/c.json", "up"]).is_err());
    }
}
