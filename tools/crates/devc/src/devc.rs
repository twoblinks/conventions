//! The dev container of the checkout: its image, built with Nix and loaded
//! into the container runtime, and the container, through the dev
//! container CLI.

use std::fs;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use secrecy::{ExposeSecret, SecretString};

use crate::run::Tools;

/// What the dev shell's `devc` sets.
#[derive(Debug, clap::Args)]
pub(crate) struct Settings {
    /// Image name; the image is loaded as NAME:latest.
    #[arg(long, env = "DEVC_NAME")]
    pub(crate) name: String,
    /// The flake's directory in the repository, from its root.
    #[arg(long, env = "DEVC_FLAKE", default_value = "nix")]
    pub(crate) flake: String,
    /// The flake's image package.
    #[arg(long, env = "DEVC_ATTR", default_value = "devcontainer")]
    pub(crate) attr: String,
    /// The generated devcontainer.json, for checkouts without one.
    #[arg(long, env = "DEVC_CONFIG")]
    pub(crate) config: PathBuf,
    /// The generated initialize.sh: devcontainer.json's initializeCommand
    /// on a host without Nix.
    #[arg(long, env = "DEVC_INITIALIZE")]
    pub(crate) initialize: Option<PathBuf>,
    /// `docker` or `podman`. Default: whichever is on PATH, docker first.
    #[arg(long, env = "DEVC_RUNTIME")]
    pub(crate) runtime: Option<String>,
    /// The container's /nix volume, into which `build` copies the image's
    /// store paths.
    #[arg(long, env = "DEVC_VOLUME")]
    pub(crate) volume: Option<String>,
    /// The container mounts the directory that holds the checkout
    /// (`mountParent`), with the checkouts next to it.
    #[arg(long, env = "DEVC_MOUNT_PARENT")]
    pub(crate) mount_parent: bool,
}

/// Where the container sees the host's SSH agent.
const AGENT_SOCKET: &str = "/run/ssh-agent.sock";
/// Where Docker Desktop and `OrbStack` forward the Mac's agent.
const MAC_AGENT_SOCKET: &str = "/run/host-services/ssh-auth.sock";
/// Where the dev container CLI mounts the checkout, as /workspaces/<name>.
const WORKSPACES: &str = "/workspaces";
/// The label of an image with the coding agents, whose
/// devcontainer-agent-logins takes the host's logins.
const AGENT_LOGINS_LABEL: &str = "devc.agent-logins";
/// Where Claude Code keeps its login on a Mac: the keychain item, with
/// the default `CLAUDE_CONFIG_DIR`.
const CLAUDE_KEYCHAIN: &str = "Claude Code-credentials";
/// Runs a command in the directory `$0`.
const IN_DIR: &str = r#"cd "$0" && exec "$@""#;

#[derive(Debug)]
pub(crate) struct Devc {
    settings: Settings,
    tools: Tools,
    /// The repository's main checkout, which the container mounts: also
    /// from a git worktree or jj workspace in it, whose links to the
    /// repository are relative and resolve only there.
    root: PathBuf,
    /// The current directory in the container.
    workdir: PathBuf,
    runtime: String,
}

impl Devc {
    pub(crate) fn new(settings: Settings, tools: Tools) -> Result<Devc, String> {
        let runtime = match &settings.runtime {
            Some(runtime) => runtime.clone(),
            None => ["docker", "podman"]
                .into_iter()
                .find(|program| tools.has(program))
                .ok_or("neither docker nor podman is on PATH (DEVC_RUNTIME)")?
                .to_owned(),
        };
        let checkout = checkout(&tools)?;
        let root = main_checkout(&tools, &checkout);
        let dir = tools
            .dir
            .canonicalize()
            .map_err(|e| format!("{}: {e}", tools.dir.display()))?;
        let workdir = workdir(&root, &dir, settings.mount_parent).ok_or_else(|| {
            format!(
                "{} is outside {}, which the container mounts (mountParent: also the checkouts next to it)",
                checkout.display(),
                root.display()
            )
        })?;
        Ok(Devc {
            settings,
            tools,
            root,
            workdir,
            runtime,
        })
    }

    fn latest(&self) -> String {
        format!("{}:latest", self.settings.name)
    }

    /// The flake: with git when the checkout has it, so that the flake's
    /// relative inputs elsewhere in the repository are there (only tracked
    /// files are).
    fn flake(&self) -> String {
        let (root, flake) = (self.root.display(), &self.settings.flake);
        if self.root.join(".git").exists() {
            format!("git+file:{root}?dir={flake}")
        } else {
            format!("path:{root}/{flake}")
        }
    }

    /// Builds the image for this machine's CPU and loads it, unless the
    /// runtime has it, as NAME:<hash> and NAME:latest. Then copies its store
    /// paths into the volume.
    ///
    /// On Linux the image is a script that streams it. Elsewhere that
    /// script cannot run: the image is a compressed tarball, built by a
    /// Linux builder, without the image's store paths, and only when the
    /// runtime lacks the image, whose reference Nix evaluates.
    pub(crate) fn build(&self) -> Result<(), String> {
        let package = format!(
            "{}#packages.{}.{}",
            self.flake(),
            linux_system(std::env::consts::ARCH)?,
            self.settings.attr
        );
        let nix_build = |installable: &str| -> Result<PathBuf, String> {
            let out = self.tools.capture(
                "nix",
                &["build", "--no-link", "--print-out-paths", installable],
            )?;
            Ok(PathBuf::from(out.trim_end()))
        };
        let linux = std::env::consts::OS == "linux";
        let (reference, out) = if linux {
            let out = nix_build(&package)?;
            let reference = fs::read_to_string(out.join("ref"))
                .map_err(|e| format!("{}/ref: {e}", out.display()))?;
            (reference, Some(out))
        } else {
            let reference = self
                .tools
                .capture("nix", &["eval", "--raw", &format!("{package}.ref")])?;
            (reference, None)
        };
        let reference = reference.trim_end();
        if self
            .tools
            .query(&self.runtime, &["image", "inspect", reference])
            .is_none()
        {
            eprintln!("devc: loading {reference}");
            if let Some(out) = out {
                self.tools
                    .pipe(&out.join("stream"), &self.runtime, &["load"])?;
            } else {
                let out = nix_build(&format!("{package}.tarball"))?;
                let tarball = out.join("image.tar.zst").display().to_string();
                self.tools.run(&self.runtime, &["load", "-i", &tarball])?;
            }
        }
        self.tools
            .run(&self.runtime, &["tag", reference, &self.latest()])?;
        let Some(volume) = &self.settings.volume else {
            return Ok(());
        };
        // Each time, also when the image is loaded: the volume may be new.
        self.tools.run(
            &self.runtime,
            &self.in_volume(reference, volume, "devcontainer-sync-store", false),
        )?;
        // The image says: it is the main checkout's, whose devc may differ
        // from this one.
        let label = format!("{{{{index .Config.Labels \"{AGENT_LOGINS_LABEL}\"}}}}");
        if self
            .tools
            .query(
                &self.runtime,
                &["image", "inspect", "-f", &label, reference],
            )
            .is_some_and(|value| value.trim_end() == "true")
        {
            self.copy_logins(reference, volume)?;
        }
        Ok(())
    }

    /// The runtime's arguments that run `script` of the image in a
    /// container of it, as root, with the volume next to the image's store:
    /// it hides the image's own /nix in the dev container.
    /// devcontainer-sync-store copies the image's store paths into it.
    fn in_volume(&self, reference: &str, volume: &str, script: &str, stdin: bool) -> Vec<String> {
        let mount = format!("type=volume,source={volume},target=/mnt/nix");
        let mut args = vec!["run".to_owned(), "--rm".to_owned()];
        if stdin {
            args.push("-i".to_owned());
        }
        args.extend(
            [
                "--user",
                "0",
                "--env",
                "HOME=/root",
                "--mount",
                &mount,
                reference,
                script,
                "/mnt",
            ]
            .map(str::to_owned),
        );
        // What it writes belongs to the container's user, who collects the
        // garbage. On Linux the dev container CLI gives it the host user's
        // UID and GID, unless that is root.
        if std::env::consts::OS == "linux"
            && let Some(ids) = self.host_ids()
        {
            args.extend(ids);
        }
        args
    }

    /// Copies the host's logins of Claude Code and Codex into the volume,
    /// where the container's agents keep their state: on stdin, to
    /// devcontainer-agent-logins, which keeps a newer one of the volume's.
    fn copy_logins(&self, reference: &str, volume: &str) -> Result<(), String> {
        let Some(logins) = self.logins() else {
            return Ok(());
        };
        self.tools.feed(
            &self.runtime,
            &self.in_volume(reference, volume, "devcontainer-agent-logins", true),
            logins.expose_secret().as_bytes(),
        )
    }

    /// The host's logins, as devcontainer-agent-logins reads them:
    /// `{"claude": {"credentials", "account"}, "codex": {"auth"}}`, missing
    /// ones null. None without any.
    fn logins(&self) -> Option<SecretString> {
        let home = PathBuf::from(self.tools.var("HOME")?);
        // Empty is unset.
        let var = |name: &str| self.tools.var(name).filter(|value| !value.is_empty());
        let path =
            |name: &str, default: &str| var(name).map_or_else(|| home.join(default), PathBuf::from);
        let claude = path("CLAUDE_CONFIG_DIR", ".claude");
        // The keychain item of the default directory: another one has
        // another item.
        let credentials = (std::env::consts::OS == "macos" && var("CLAUDE_CONFIG_DIR").is_none())
            .then(|| {
                self.tools.query(
                    "security",
                    &["find-generic-password", "-s", CLAUDE_KEYCHAIN, "-w"],
                )
            })
            .flatten()
            .map(SecretString::from)
            .filter(is_object)
            .or_else(|| read_object(&claude.join(".credentials.json")));
        // Claude Code's settings are next to its directory, unless
        // CLAUDE_CONFIG_DIR.
        let settings = match var("CLAUDE_CONFIG_DIR") {
            Some(dir) => PathBuf::from(dir).join(".claude.json"),
            None => home.join(".claude.json"),
        };
        // Not a secret: the account's name, email and organization.
        let account = fs::read_to_string(settings)
            .ok()
            .and_then(|settings| serde_json::from_str::<serde_json::Value>(&settings).ok())
            .and_then(|mut settings| {
                settings
                    .get_mut("oauthAccount")
                    .map(serde_json::Value::take)
            })
            .filter(serde_json::Value::is_object);
        let auth = read_object(&path("CODEX_HOME", ".codex").join("auth.json"));
        if credentials.is_none() && auth.is_none() {
            return None;
        }
        let json = |secret: &Option<SecretString>| {
            secret
                .as_ref()
                .map_or("null", |secret| secret.expose_secret())
                .to_owned()
        };
        let account = account.map_or_else(|| "null".to_owned(), |account| account.to_string());
        Some(SecretString::from(format!(
            r#"{{"claude": {{"credentials": {}, "account": {account}}}, "codex": {{"auth": {}}}}}"#,
            json(&credentials).trim_end(),
            json(&auth).trim_end(),
        )))
    }

    /// The host user's UID and GID, unless root's: `DEVC_HOST_UID` and
    /// `DEVC_HOST_GID` when devc runs in a container for the host
    /// (initialize.sh), else its own.
    fn host_ids(&self) -> Option<[String; 2]> {
        let id = |var: &str, flag: &str| {
            self.tools
                .var(var)
                .and_then(|id| id.into_string().ok())
                .filter(|id| !id.is_empty())
                .or_else(|| self.tools.query("id", &[flag]))
                .map(|id| id.trim_end().to_owned())
        };
        let ids = [id("DEVC_HOST_UID", "-u")?, id("DEVC_HOST_GID", "-g")?];
        (ids[0] != "0").then_some(ids)
    }

    /// The checkout's container, with `running` only a running one.
    pub(crate) fn container(&self, running: bool) -> Result<Option<String>, String> {
        let filter = format!("label=devcontainer.local_folder={}", self.root.display());
        let mut args = vec!["ps", "-q", "--filter", &filter];
        if !running {
            args.push("-a");
        }
        let ids = self.tools.capture(&self.runtime, &args)?;
        Ok(ids.lines().next().map(str::to_owned))
    }

    /// The arguments of every dev container CLI command.
    fn cli_args(&self) -> Vec<String> {
        let mut args = vec![
            "--workspace-folder".to_owned(),
            self.root.display().to_string(),
            "--docker-path".to_owned(),
            self.runtime.clone(),
        ];
        let devcontainer = self.root.join(".devcontainer");
        if !devcontainer.join("devcontainer.json").exists()
            && !self.root.join(".devcontainer.json").exists()
        {
            args.push("--override-config".to_owned());
            args.push(self.settings.config.display().to_string());
        }
        args
    }

    /// The host's SSH agent in the container: its mount for `up`, its
    /// variable for the commands in the container.
    fn agent(&self) -> Option<(String, String)> {
        let source = agent_source(
            std::env::consts::OS,
            &self.runtime,
            self.tools
                .var("SSH_AUTH_SOCK")
                .map(PathBuf::from)
                .as_deref(),
        )?;
        Some((
            format!(
                "type=bind,source={},target={AGENT_SOCKET}",
                source.display()
            ),
            format!("SSH_AUTH_SOCK={AGENT_SOCKET}"),
        ))
    }

    /// Whether the container's image predates NAME:latest. Its image is
    /// NAME:latest with the layer of the dev container CLI that sets the
    /// user's UID, so it holds NAME:latest's last layer while it is current.
    fn outdated(&self, id: &str) -> Result<bool, String> {
        let layers = |image: &str| -> Result<Vec<String>, String> {
            let json = self.tools.capture(
                &self.runtime,
                &["image", "inspect", "-f", "{{json .RootFS.Layers}}", image],
            )?;
            serde_json::from_str(&json).map_err(|e| format!("layers of {image}: {e}"))
        };
        let latest = layers(&self.latest())?;
        let image = self
            .tools
            .capture(&self.runtime, &["inspect", "-f", "{{.Image}}", id])?;
        let current = layers(image.trim_end())?;
        Ok(latest.last().is_some_and(|last| !current.contains(last)))
    }

    /// Builds the image, then creates or starts the container, and gives
    /// it the host's git identity unless it has one.
    pub(crate) fn up(&self) -> Result<(), String> {
        // Before the dev container CLI, whose initializeCommand builds too,
        // so that a changed image is known.
        self.build()?;
        let mut args = vec!["up".to_owned()];
        args.extend(self.cli_args());
        if let Some(id) = self.container(false)?
            && self.outdated(&id)?
        {
            eprintln!("devc: the image changed, recreating the container");
            args.push("--remove-existing-container".to_owned());
        }
        if let Some((mount, env)) = self.agent() {
            args.extend(["--mount".to_owned(), mount, "--remote-env".to_owned(), env]);
        }
        // Its stdout is a JSON result.
        self.tools.capture("devcontainer", &args)?;
        let root = self.root.display().to_string();
        for key in ["user.name", "user.email"] {
            let Some(value) = self.tools.query("git", &["-C", &root, "config", key]) else {
                continue;
            };
            let value = value.trim_end();
            if !value.is_empty()
                && self
                    .tools
                    .query(
                        "devcontainer",
                        &self.exec_args(Path::new("/"), &["git", "config", "--global", key]),
                    )
                    .is_none()
            {
                self.tools.run(
                    "devcontainer",
                    &self.exec_args(Path::new("/"), &["git", "config", "--global", key, value]),
                )?;
            }
        }
        Ok(())
    }

    /// `command` in the container, in `dir`: the dev container CLI runs it
    /// in the workspace's root.
    fn exec_args<S: AsRef<str>>(&self, dir: &Path, command: &[S]) -> Vec<String> {
        let mut args = vec!["exec".to_owned()];
        args.extend(self.cli_args());
        if let Some((_, env)) = self.agent() {
            args.extend(["--remote-env".to_owned(), env]);
        }
        args.extend(["sh", "-c", IN_DIR].map(str::to_owned));
        args.push(dir.display().to_string());
        args.extend(command.iter().map(|arg| arg.as_ref().to_owned()));
        args
    }

    /// `command` in the container, in the current directory, with the
    /// terminal: for `exec`.
    pub(crate) fn exec(&self, command: &[String]) -> Command {
        self.tools
            .command("devcontainer", &self.exec_args(&self.workdir, command))
    }

    fn existing(&self) -> Result<String, String> {
        self.container(false)?
            .ok_or_else(|| format!("no container for {}", self.root.display()))
    }

    pub(crate) fn stop(&self) -> Result<(), String> {
        let id = self.existing()?;
        self.tools.capture(&self.runtime, &["stop", &id]).map(drop)
    }

    pub(crate) fn remove(&self) -> Result<(), String> {
        let id = self.existing()?;
        self.tools
            .capture(&self.runtime, &["rm", "-f", &id])
            .map(drop)
    }
}

/// The checkout's root: of the git worktree or jj workspace, else the
/// directory.
fn checkout(tools: &Tools) -> Result<PathBuf, String> {
    tools
        .query("git", &["rev-parse", "--show-toplevel"])
        .or_else(|| tools.query("jj", &["workspace", "root"]))
        .map_or_else(
            || {
                tools
                    .dir
                    .canonicalize()
                    .map_err(|e| format!("{}: {e}", tools.dir.display()))
            },
            |root| Ok(PathBuf::from(root.trim_end())),
        )
}

/// The repository's main checkout, of `checkout`: the parent of git's
/// common directory, or of the `.jj/repo` that a further jj workspace's
/// `.jj/repo` file names. Else the checkout itself, also of a submodule or
/// a bare repository.
fn main_checkout(tools: &Tools, checkout: &Path) -> PathBuf {
    let git = || {
        let common = tools.query(
            "git",
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?;
        let common = Path::new(common.trim_end());
        (common.file_name()? == ".git").then(|| common.parent().map(Path::to_path_buf))?
    };
    let jj = || {
        // A directory in the main workspace.
        let link = fs::read_to_string(checkout.join(".jj/repo")).ok()?;
        let repo = checkout.join(".jj").join(link.trim_end());
        let repo = repo.canonicalize().ok()?;
        repo.ends_with(".jj/repo")
            .then(|| repo.parent()?.parent().map(Path::to_path_buf))?
    };
    git()
        .or_else(jj)
        .and_then(|root| root.canonicalize().ok())
        .unwrap_or_else(|| checkout.to_path_buf())
}

/// Where the container sees `dir`: the dev container CLI mounts the main
/// checkout `root` at /workspaces/<its name>, with `mountParent` its parent
/// at /workspaces.
fn workdir(root: &Path, dir: &Path, mount_parent: bool) -> Option<PathBuf> {
    let (source, target) = if mount_parent {
        (root.parent()?, PathBuf::from(WORKSPACES))
    } else {
        (root, Path::new(WORKSPACES).join(root.file_name()?))
    };
    let relative = dir.strip_prefix(source).ok()?;
    if relative.as_os_str().is_empty() {
        Some(target)
    } else {
        Some(target.join(relative))
    }
}

/// Prints the generated devcontainer.json.
pub(crate) fn print_config(settings: &Settings) -> Result<(), String> {
    let config = fs::read_to_string(&settings.config)
        .map_err(|e| format!("{}: {e}", settings.config.display()))?;
    print!("{config}");
    Ok(())
}

/// Writes the generated devcontainer.json and initialize.sh into the
/// checkout.
pub(crate) fn init(settings: &Settings, tools: &Tools) -> Result<(), String> {
    let dir = checkout(tools)?.join(".devcontainer");
    let files = [
        Some((&settings.config, "devcontainer.json")),
        settings
            .initialize
            .as_ref()
            .map(|initialize| (initialize, "initialize.sh")),
    ];
    for (source, name) in files.into_iter().flatten() {
        let target = dir.join(name);
        let write = || -> std::io::Result<()> {
            fs::create_dir_all(&dir)?;
            fs::write(&target, fs::read(source)?)?;
            fs::set_permissions(&target, fs::Permissions::from_mode(0o644))
        };
        write().map_err(|e| format!("{}: {e}", target.display()))?;
        eprintln!("devc: wrote .devcontainer/{name}");
    }
    Ok(())
}

/// The file, when it holds a JSON object.
fn read_object(path: &Path) -> Option<SecretString> {
    fs::read_to_string(path)
        .ok()
        .map(SecretString::from)
        .filter(is_object)
}

/// Whether the secret is a JSON object, which devcontainer-agent-logins
/// takes.
fn is_object(secret: &SecretString) -> bool {
    serde_json::from_str::<serde_json::Value>(secret.expose_secret())
        .is_ok_and(|value| value.is_object())
}

/// The Nix system of the image for a CPU: Linux, also on a Mac.
fn linux_system(arch: &str) -> Result<&'static str, String> {
    match arch {
        "x86_64" => Ok("x86_64-linux"),
        "aarch64" => Ok("aarch64-linux"),
        _ => Err(format!("no image for {arch}")),
    }
}

/// The host's agent socket to mount: on a Mac Docker's forward of it, on
/// Linux `SSH_AUTH_SOCK`. None with Podman on a Mac: its VM cannot mount
/// the Mac's sockets.
fn agent_source(os: &str, runtime: &str, ssh_auth_sock: Option<&Path>) -> Option<PathBuf> {
    match (os, runtime) {
        ("macos", "docker") => Some(PathBuf::from(MAC_AGENT_SOCKET)),
        ("macos", _) => None,
        _ => ssh_auth_sock
            .filter(|path| path.metadata().is_ok_and(|m| m.file_type().is_socket()))
            .map(Path::to_path_buf),
    }
}

#[cfg(test)]
mod tests;
