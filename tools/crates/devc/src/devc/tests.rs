//! The commands with fake `nix`, `docker`, `devcontainer`, `git`, `jj`, `id` and
//! `security`, which log their arguments and answer from files in the fixture.

use super::*;
use std::os::unix::net::UnixListener;

/// One script for all fakes, by its name. `state/` holds what the fake
/// runtime has: images by reference, the container and its image.
const FAKE: &str = r#"#!/bin/sh
d=$(dirname "$0")/..
name=$(basename "$0")
echo "$name $*" >> "$d/log"
case "$name $1 $2" in
  "nix build"*) echo "$d/out" ;;
  "nix eval"*) echo name:abc ;;
  "git rev-parse --show-toplevel") cat "$d/git-toplevel" 2>/dev/null || exit 1 ;;
  "git rev-parse --path-format=absolute") cat "$d/git-common-dir" 2>/dev/null || exit 1 ;;
  "jj workspace root") cat "$d/jj-root" 2>/dev/null || exit 1 ;;
  "git -C"*) cat "$d/git-$4" 2>/dev/null || exit 1 ;;
  "docker image inspect")
    case "$3 $4" in
      "-f "*Labels*) cat "$d/state/labels-$5" 2>/dev/null || true ;;
      -f*) cat "$d/state/layers-$5" ;;
      *) [ -e "$d/state/image-$3" ] ;;
    esac ;;
  "docker load"*)
    if [ "$2" = -i ]; then cat "$3"; else cat; fi > "$d/loaded"
    touch "$d/state/image-name:abc" ;;
  "docker ps"*) cat "$d/state/container" 2>/dev/null || true ;;
  "docker run"*) case "$*" in *devcontainer-agent-logins*) cat > "$d/logins" ;; esac ;;
  "security find-generic-password"*) cat "$d/keychain" 2>/dev/null || exit 44 ;;
  "id -u"*) echo 1001 ;;
  "id -g"*) echo 100 ;;
  "docker inspect"*) cat "$d/state/container-image" ;;
  "devcontainer exec"*)
    # Reading the identity: whether the container has one.
    case "$*" in *" --global user.name" | *" --global user.email") [ -e "$d/container-git" ] ;; esac ;;
esac
"#;

struct Fixture {
    tmp: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Fixture {
        // Canonical: the checkout's root is, and a Mac's temporary directory
        // is behind a link.
        let tmp = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
        let root = tmp.path();
        for dir in ["bin", "out", "state", "repo", "home"] {
            fs::create_dir(root.join(dir)).unwrap();
        }
        let fake = root.join("bin/fake");
        fs::write(&fake, FAKE).unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
        for program in [
            "nix",
            "git",
            "jj",
            "docker",
            "devcontainer",
            "id",
            "security",
        ] {
            std::os::unix::fs::symlink(&fake, root.join("bin").join(program)).unwrap();
        }
        fs::write(root.join("out/ref"), "name:abc\n").unwrap();
        let stream = root.join("out/stream");
        fs::write(&stream, "#!/bin/sh\necho image\n").unwrap();
        fs::write(root.join("out/image.tar.zst"), "image\n").unwrap();
        fs::set_permissions(&stream, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(root.join("config.json"), "{\"image\": \"name:latest\"}\n").unwrap();
        fs::write(root.join("initialize.sh"), "#!/bin/sh\n").unwrap();
        Fixture { tmp }
    }

    fn path(&self) -> &Path {
        self.tmp.path()
    }

    fn devc(&self, env: &[(&str, &Path)]) -> Devc {
        self.devc_in("repo", false, env).unwrap()
    }

    /// devc in the fixture's directory `dir`.
    fn devc_in(
        &self,
        dir: &str,
        mount_parent: bool,
        env: &[(&str, &Path)],
    ) -> Result<Devc, String> {
        let root = self.path();
        // The fakes first; the system's tools for their scripts.
        let path = std::env::join_paths(std::iter::once(root.join("bin")).chain(
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
        ))
        .unwrap();
        // Not the user's logins.
        let mut vars = vec![
            ("PATH".into(), path),
            ("HOME".into(), root.join("home").into_os_string()),
            ("CLAUDE_CONFIG_DIR".into(), "".into()),
            ("CODEX_HOME".into(), "".into()),
        ];
        vars.extend(
            env.iter()
                .map(|(k, v)| (k.into(), v.as_os_str().to_owned())),
        );
        // No agent unless a test gives one.
        if !env.iter().any(|(k, _)| *k == "SSH_AUTH_SOCK") {
            vars.push(("SSH_AUTH_SOCK".into(), "".into()));
        }
        let settings = Settings {
            name: "name".into(),
            flake: "nix".into(),
            attr: "devcontainer".into(),
            config: root.join("config.json"),
            initialize: Some(root.join("initialize.sh")),
            runtime: None,
            volume: None,
            mount_parent,
        };
        let tools = Tools {
            dir: root.join(dir),
            env: vars,
        };
        let devc = Devc::new(settings, tools);
        // Without finding the checkout's root.
        self.log();
        devc
    }

    fn mkdir(&self, dir: &str) {
        fs::create_dir_all(self.path().join(dir)).unwrap();
    }

    fn write(&self, name: &str, content: &str) {
        fs::write(self.path().join(name), content).unwrap();
    }

    /// The log's lines, and a fresh log.
    fn log(&self) -> Vec<String> {
        let path = self.path().join("log");
        let log = fs::read_to_string(&path).unwrap_or_default();
        let _ = fs::remove_file(path);
        let root = self.path().display().to_string();
        log.lines().map(|line| line.replace(&root, "T")).collect()
    }

    /// The log without the agent, which Docker on a Mac always forwards.
    fn log_without_agent(&self) -> Vec<String> {
        let mount = format!(" --mount type=bind,source={MAC_AGENT_SOCKET},target={AGENT_SOCKET}");
        let env = format!(" --remote-env SSH_AUTH_SOCK={AGENT_SOCKET}");
        self.log()
            .into_iter()
            .map(|line| line.replace(&mount, "").replace(&env, ""))
            .collect()
    }
}

fn system() -> &'static str {
    linux_system(std::env::consts::ARCH).unwrap()
}

/// What `build` runs for the image of `flake`, loaded unless the runtime
/// has it: on Linux the image script, elsewhere the evaluated reference and
/// the tarball.
fn build_log(flake: &str, load: bool) -> Vec<String> {
    let package = format!("{flake}#packages.{}.devcontainer", system());
    let build = |installable: &str| format!("nix build --no-link --print-out-paths {installable}");
    let inspect = "docker image inspect name:abc".to_owned();
    let mut log = if std::env::consts::OS == "linux" {
        let mut log = vec![build(&package), inspect];
        if load {
            log.push("docker load".to_owned());
        }
        log
    } else {
        let mut log = vec![format!("nix eval --raw {package}.ref"), inspect];
        if load {
            log.push(build(&format!("{package}.tarball")));
            log.push("docker load -i T/bin/../out/image.tar.zst".to_owned());
        }
        log
    };
    log.push("docker tag name:abc name:latest".to_owned());
    log
}

#[test]
fn build_loads_once_and_tags_latest() {
    let f = Fixture::new();
    let devc = f.devc(&[]);
    assert_eq!(devc.runtime, "docker");
    devc.build().unwrap();
    assert_eq!(f.log(), build_log("path:T/repo/nix", true));
    assert_eq!(
        fs::read_to_string(f.path().join("loaded")).unwrap(),
        "image\n"
    );

    devc.build().unwrap();
    assert_eq!(f.log(), build_log("path:T/repo/nix", false));
}

#[test]
fn build_takes_the_flake_from_git() {
    let f = Fixture::new();
    fs::create_dir(f.path().join("repo/.git")).unwrap();
    f.write("state/image-name:abc", "");
    let devc = f.devc(&[]);
    devc.build().unwrap();
    assert_eq!(f.log(), build_log("git+file:T/repo?dir=nix", false));
}

#[test]
fn build_copies_the_store_into_the_volume() {
    let f = Fixture::new();
    f.write("state/image-name:abc", "");
    let mut devc = f.devc(&[]);
    devc.settings.volume = Some("name-nix".into());
    devc.build().unwrap();
    let log = f.log();
    let sync = "docker run --rm --user 0 --env HOME=/root --mount type=volume,source=name-nix,target=/mnt/nix \
                name:abc devcontainer-sync-store /mnt";
    // Then whether the image has the agents: it has not.
    let label = format!(
        "docker image inspect -f {{{{index .Config.Labels \"{AGENT_LOGINS_LABEL}\"}}}} name:abc"
    );
    if std::env::consts::OS == "linux" {
        assert_eq!(
            log[3..],
            ["id -u", "id -g", &format!("{sync} 1001 100"), &label],
            "{log:#?}"
        );
    } else {
        assert_eq!(log[3..], [sync, &label], "{log:#?}");
    }
}

#[test]
fn build_takes_the_host_ids_of_initialize_sh() {
    let f = Fixture::new();
    f.write("state/image-name:abc", "");
    let mut devc = f.devc(&[
        ("DEVC_HOST_UID", Path::new("1002")),
        ("DEVC_HOST_GID", Path::new("1003")),
    ]);
    devc.settings.volume = Some("name-nix".into());
    devc.build().unwrap();
    let log = f.log();
    if std::env::consts::OS == "linux" {
        assert!(
            log[3].ends_with("devcontainer-sync-store /mnt 1002 1003"),
            "{log:#?}"
        );
        assert!(!log.iter().any(|line| line.starts_with("id ")), "{log:#?}");
    }
}

#[test]
fn build_copies_the_logins_into_the_volume() {
    let f = Fixture::new();
    f.write("state/image-name:abc", "");
    let mut devc = f.devc(&[]);
    devc.settings.volume = Some("name-nix".into());
    f.mkdir("home/.codex");
    f.write("home/.codex/auth.json", "{}");
    // Only into an image with the agents.
    devc.build().unwrap();
    assert!(!f.path().join("logins").exists());
    f.write("state/labels-name:abc", "true\n");
    // None on the host: no container for them.
    fs::remove_file(f.path().join("home/.codex/auth.json")).unwrap();
    devc.build().unwrap();
    assert!(!f.path().join("logins").exists());
    let logins = || -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(f.path().join("logins")).unwrap()).unwrap()
    };

    f.mkdir("home/.claude");
    f.write(
        "home/.claude/.credentials.json",
        r#"{"claudeAiOauth": {"expiresAt": 1}}"#,
    );
    f.write(
        "home/.claude.json",
        r#"{"oauthAccount": {"emailAddress": "a@b"}, "projects": {}}"#,
    );
    f.write("home/.codex/auth.json", "{\"last_refresh\": \"x\"}\n");
    f.log();
    devc.build().unwrap();
    let run = f
        .log()
        .into_iter()
        .find(|line| line.contains("devcontainer-agent-logins"))
        .unwrap();
    assert!(
        run.starts_with(
            "docker run --rm -i --user 0 --env HOME=/root \
             --mount type=volume,source=name-nix,target=/mnt/nix name:abc devcontainer-agent-logins /mnt"
        ),
        "{run}"
    );
    // On a Mac from the keychain, when it has them.
    let file = serde_json::json!({
        "claude": {
            "credentials": {"claudeAiOauth": {"expiresAt": 1}},
            "account": {"emailAddress": "a@b"},
        },
        "codex": {"auth": {"last_refresh": "x"}},
    });
    assert_eq!(logins(), file);
    f.write("keychain", r#"{"claudeAiOauth": {"expiresAt": 2}}"#);
    devc.build().unwrap();
    let mut keychain = file.clone();
    keychain["claude"]["credentials"]["claudeAiOauth"]["expiresAt"] = 2.into();
    let expected = if std::env::consts::OS == "macos" {
        keychain
    } else {
        file
    };
    assert_eq!(logins(), expected);

    // Only what is there and a JSON object; CLAUDE_CONFIG_DIR and
    // CODEX_HOME elsewhere. With CLAUDE_CONFIG_DIR, not the keychain's.
    f.write("home/.claude/.credentials.json", "not json");
    devc.tools.env.extend([
        (
            "CLAUDE_CONFIG_DIR".into(),
            f.path().join("home/.claude").into(),
        ),
        ("CODEX_HOME".into(), f.path().join("home/codex").into()),
    ]);
    f.mkdir("home/codex");
    f.write("home/codex/auth.json", r#"{"last_refresh": "y"}"#);
    devc.build().unwrap();
    assert_eq!(
        logins(),
        serde_json::json!({
            "claude": {"credentials": null, "account": null},
            "codex": {"auth": {"last_refresh": "y"}},
        })
    );
}

#[test]
fn up_recreates_an_outdated_container_and_copies_the_git_identity() {
    let f = Fixture::new();
    f.write("state/image-name:abc", "");
    f.write("state/container", "c1\n");
    f.write("state/container-image", "sha256:old\n");
    f.write("state/layers-name:latest", r#"["a","b"]"#);
    f.write("state/layers-sha256:old", r#"["a","x","uid"]"#);
    f.write("git-user.name", "A Person\n");
    let devc = f.devc(&[]);
    devc.up().unwrap();
    let log = f.log_without_agent();
    let cli = "--workspace-folder T/repo --docker-path docker --override-config T/config.json";
    assert_eq!(
        log[3..],
        [
            "docker ps -q --filter label=devcontainer.local_folder=T/repo -a".to_owned(),
            "docker image inspect -f {{json .RootFS.Layers}} name:latest".to_owned(),
            "docker inspect -f {{.Image}} c1".to_owned(),
            "docker image inspect -f {{json .RootFS.Layers}} sha256:old".to_owned(),
            format!("devcontainer up {cli} --remove-existing-container"),
            "git -C T/repo config user.name".to_owned(),
            format!("devcontainer exec {cli} sh -c {IN_DIR} / git config --global user.name"),
            format!(
                "devcontainer exec {cli} sh -c {IN_DIR} / git config --global user.name A Person"
            ),
            "git -C T/repo config user.email".to_owned(),
        ]
    );

    // Current: the container's image has NAME:latest's last layer. The
    // container has a git identity.
    f.write("state/layers-sha256:old", r#"["a","b","uid"]"#);
    f.write("container-git", "");
    fs::create_dir(f.path().join("repo/.devcontainer")).unwrap();
    f.write("repo/.devcontainer/devcontainer.json", "{}");
    devc.up().unwrap();
    let cli = "--workspace-folder T/repo --docker-path docker";
    let log = f.log_without_agent();
    assert!(log.contains(&format!("devcontainer up {cli}")), "{log:#?}");
    assert!(log.contains(&format!(
        "devcontainer exec {cli} sh -c {IN_DIR} / git config --global user.name"
    )));
    assert!(
        !log.iter().any(|line| line.ends_with("A Person")),
        "{log:#?}"
    );
}

#[test]
fn the_agent_is_forwarded() {
    let f = Fixture::new();
    let socket = f.path().join("agent.sock");
    let _listener = UnixListener::bind(&socket).unwrap();
    let devc = f.devc(&[("SSH_AUTH_SOCK", &socket)]);
    devc.up().unwrap();
    let up = f
        .log()
        .into_iter()
        .find(|line| line.starts_with("devcontainer up"))
        .unwrap();
    if std::env::consts::OS == "linux" {
        assert!(
            up.ends_with(
                "--mount type=bind,source=T/agent.sock,target=/run/ssh-agent.sock \
                 --remote-env SSH_AUTH_SOCK=/run/ssh-agent.sock"
            ),
            "{up}"
        );
    }
    let exec = devc.exec(&["ls".to_owned()]);
    let args: Vec<_> = exec
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args[args.len() - 7..],
        [
            "--remote-env",
            "SSH_AUTH_SOCK=/run/ssh-agent.sock",
            "sh",
            "-c",
            IN_DIR,
            "/workspaces/repo",
            "ls"
        ]
    );
}

#[test]
fn stop_rm_and_init() {
    let f = Fixture::new();
    let devc = f.devc(&[]);
    assert!(devc.stop().unwrap_err().starts_with("no container for "));
    f.write("state/container", "c1\n");
    devc.stop().unwrap();
    devc.remove().unwrap();
    let log = f.log();
    assert_eq!(log[log.len() - 1], "docker rm -f c1");
    assert_eq!(log[log.len() - 3], "docker stop c1");

    fs::remove_file(f.path().join("bin/docker")).unwrap();
    init(&devc.settings, &devc.tools).unwrap();
    let written = f.path().join("repo/.devcontainer/devcontainer.json");
    assert_eq!(
        fs::read_to_string(&written).unwrap(),
        "{\"image\": \"name:latest\"}\n"
    );
    assert_eq!(
        written.metadata().unwrap().permissions().mode() & 0o777,
        0o644
    );
    assert_eq!(
        fs::read_to_string(f.path().join("repo/.devcontainer/initialize.sh")).unwrap(),
        "#!/bin/sh\n"
    );
}

#[test]
fn runtime() {
    let f = Fixture::new();
    fs::remove_file(f.path().join("bin/docker")).unwrap();
    let tools = Tools {
        dir: f.path().join("repo"),
        env: vec![("PATH".into(), f.path().join("bin").into_os_string())],
    };
    let settings = Settings {
        name: "name".into(),
        flake: "nix".into(),
        attr: "devcontainer".into(),
        config: f.path().join("config.json"),
        initialize: None,
        runtime: None,
        volume: None,
        mount_parent: false,
    };
    assert_eq!(
        Devc::new(settings, tools).unwrap_err(),
        "neither docker nor podman is on PATH (DEVC_RUNTIME)"
    );
}

#[test]
fn a_git_worktree_uses_the_main_checkout() {
    let f = Fixture::new();
    f.mkdir("main/.git");
    f.mkdir("main/.worktrees/wt/sub");
    let root = f.path().display().to_string();
    f.write("git-toplevel", &format!("{root}/main/.worktrees/wt\n"));
    f.write("git-common-dir", &format!("{root}/main/.git\n"));
    let devc = f.devc_in("main/.worktrees/wt/sub", false, &[]).unwrap();
    assert_eq!(devc.root, f.path().join("main"));
    assert_eq!(
        devc.workdir,
        Path::new("/workspaces/main/.worktrees/wt/sub")
    );
    assert_eq!(devc.flake(), "git+file:T/main?dir=nix".replace('T', &root));
    devc.container(false).unwrap();
    assert_eq!(
        f.log(),
        ["docker ps -q --filter label=devcontainer.local_folder=T/main -a"]
    );
}

#[test]
fn a_jj_workspace_uses_the_main_checkout() {
    let f = Fixture::new();
    f.mkdir("main/.jj/repo");
    f.mkdir("main/.worktrees/ws/.jj");
    f.write("main/.worktrees/ws/.jj/repo", "../../../.jj/repo");
    let root = f.path().display().to_string();
    f.write("jj-root", &format!("{root}/main/.worktrees/ws\n"));
    let devc = f.devc_in("main/.worktrees/ws", false, &[]).unwrap();
    assert_eq!(devc.root, f.path().join("main"));
    assert_eq!(devc.workdir, Path::new("/workspaces/main/.worktrees/ws"));
}

#[test]
fn a_worktree_outside_the_main_checkout_needs_mount_parent() {
    let f = Fixture::new();
    f.mkdir("main/.git");
    f.mkdir("wt");
    let root = f.path().display().to_string();
    f.write("git-toplevel", &format!("{root}/wt\n"));
    f.write("git-common-dir", &format!("{root}/main/.git\n"));
    let error = f.devc_in("wt", false, &[]).unwrap_err();
    assert_eq!(
        error.replace(&root, "T"),
        "T/wt is outside T/main, which the container mounts (mountParent: also the checkouts next to it)"
    );
    let devc = f.devc_in("wt", true, &[]).unwrap();
    assert_eq!(devc.root, f.path().join("main"));
    assert_eq!(devc.workdir, Path::new("/workspaces/wt"));
}

#[test]
fn workdirs() {
    let root = Path::new("/src/repo");
    let workdir = |dir: &str, mount_parent| workdir(root, Path::new(dir), mount_parent);
    assert_eq!(
        workdir("/src/repo", false).unwrap(),
        Path::new("/workspaces/repo")
    );
    assert_eq!(
        workdir("/src/repo/a/b", false).unwrap(),
        Path::new("/workspaces/repo/a/b")
    );
    assert_eq!(workdir("/src/other", false), None);
    assert_eq!(
        workdir("/src/repo/a", true).unwrap(),
        Path::new("/workspaces/repo/a")
    );
    assert_eq!(
        workdir("/src/other", true).unwrap(),
        Path::new("/workspaces/other")
    );
    assert_eq!(workdir("/elsewhere", true), None);
}

#[test]
fn agent_sources() {
    let socket = Path::new("/nonexistent.sock");
    assert_eq!(
        agent_source("macos", "docker", None),
        Some(PathBuf::from(MAC_AGENT_SOCKET))
    );
    assert_eq!(agent_source("macos", "podman", Some(socket)), None);
    assert_eq!(agent_source("linux", "docker", Some(socket)), None);
    assert_eq!(agent_source("linux", "docker", None), None);
}

#[test]
fn systems() {
    assert_eq!(linux_system("x86_64").unwrap(), "x86_64-linux");
    assert_eq!(linux_system("aarch64").unwrap(), "aarch64-linux");
    assert!(linux_system("riscv64").is_err());
}
