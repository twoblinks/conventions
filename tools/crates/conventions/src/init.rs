//! Set up a project: a block in AGENTS.md and a Claude Code `SessionStart` hook.

use std::fs;
use std::io;
use std::path::Path;

use serde_json::{Value, json};

use crate::sync::Origin;

const BEGIN: &str = "<!-- conventions:begin -->";
const END: &str = "<!-- conventions:end -->";
/// Ends the hook command, so `init` can find and replace its own hook.
const HOOK_MARKER: &str = "# conventions:sync";

/// The values of a `--skip-if-env` variable that skip the hook, matched
/// exactly by a shell `case` pattern. A project's own hook that syncs
/// instead must use the same test.
const SKIP_VALUES: &str = "1|true|yes";

pub(crate) fn run(
    project: &Path,
    origin: Origin<'_>,
    layers: &[String],
    skip_if_env: &[String],
) -> io::Result<()> {
    let inv = Invocation::new(origin)?;
    update_agents_md(&project.join("AGENTS.md"), &block(&inv, layers)?)?;
    let hook = format!(
        "{}cd \"$CLAUDE_PROJECT_DIR\" && {} {HOOK_MARKER}",
        skip(skip_if_env)?,
        command(&inv, layers, true)?
    );
    update_settings(&project.join(".claude").join("settings.json"), &hook)
}

/// The start of the hook command that exits when every variable in `names`
/// has one of `SKIP_VALUES` (nested `case`s); empty without names.
fn skip(names: &[String]) -> io::Result<String> {
    let mut inner = "exit 0".to_string();
    for name in names.iter().rev() {
        let plain = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !plain {
            return Err(io::Error::other(format!(
                "--skip-if-env {name:?}: expected a variable name (letters, digits, '_')"
            )));
        }
        inner = format!("case \"${{{name}-}}\" in {SKIP_VALUES}) {inner};; esac");
    }
    Ok(if names.is_empty() {
        String::new()
    } else {
        format!("{inner}; ")
    })
}

/// How sessions run the tool, as shell words.
struct Invocation {
    /// The flake with the `conventions` package.
    flake: String,
    /// `--url <url>` or `--source <dir>`, once per directory.
    source: String,
    /// Where the conventions are, for AGENTS.md.
    describe: String,
}

impl Invocation {
    fn new(origin: Origin<'_>) -> io::Result<Invocation> {
        match origin {
            // From the conventions repository itself.
            Origin::Url(url) => Ok(Invocation {
                flake: quote(&format!("{}#conventions", flake_ref(url)?))?,
                source: format!("--url {}", quote(url)?),
                describe: format!("shared conventions from {url}"),
            }),
            // From the checkout. `git+file`, not `path:`: the package needs
            // the whole conventions directory, not only its `nix/`. The
            // first source holds the tool's flake.
            Origin::Dirs(dirs) => {
                let dirs = dirs
                    .iter()
                    .map(|d| local_dir(d))
                    .collect::<io::Result<Vec<_>>>()?;
                let Some(first) = dirs.first() else {
                    return Err(io::Error::other("no --source"));
                };
                let listed: Vec<String> = dirs.iter().map(|d| format!("`{d}/`")).collect();
                Ok(Invocation {
                    flake: format!(
                        "\"git+file:$(git rev-parse --show-toplevel)?dir={first}/nix#conventions\""
                    ),
                    source: dirs
                        .iter()
                        .map(|d| format!("--source {d}"))
                        .collect::<Vec<_>>()
                        .join(" "),
                    describe: format!(
                        "the shared conventions in {} of this repository",
                        listed.join(" and ")
                    ),
                })
            }
        }
    }
}

/// `dir` as written into the commands: relative to the workspace root and
/// plain enough to need no quoting, also inside double quotes.
fn local_dir(dir: &Path) -> io::Result<String> {
    let invalid = || {
        io::Error::other(format!(
            "--source {}: expected a relative path of letters, digits, '.', '_', '-' and '/'",
            dir.display()
        ))
    };
    let text = dir.to_str().ok_or_else(invalid)?.trim_end_matches('/');
    let plain = text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c));
    if !plain || text.is_empty() || text.starts_with('/') || text.split('/').any(|p| p == "..") {
        return Err(invalid());
    }
    Ok(text.to_string())
}

/// The command agents run each session: the tool via Nix.
fn command(inv: &Invocation, layers: &[String], claude: bool) -> io::Result<String> {
    let agent = if claude { " --agent claude" } else { "" };
    let layers = layers
        .iter()
        .map(|l| quote(l))
        .collect::<io::Result<Vec<_>>>()?;
    Ok(format!(
        "nix --extra-experimental-features 'nix-command flakes' run {} \
         -- sync{agent} {} {}",
        inv.flake,
        inv.source,
        layers.join(" ")
    ))
}

/// Quotes one argument for a POSIX shell.
fn quote(arg: &str) -> io::Result<String> {
    shlex::try_quote(arg)
        .map(std::borrow::Cow::into_owned)
        .map_err(|e| io::Error::other(format!("cannot quote {arg:?} for the shell: {e}")))
}

/// Flake reference for the `nix/` directory of the git repository at `url`
/// (any form git accepts, including `git@host:path` and local paths).
fn flake_ref(url: &str) -> io::Result<String> {
    let mut parsed = gix_url::parse(url)
        .map_err(|e| io::Error::other(format!("invalid repository URL '{url}': {e}")))?;
    // `git@host:o/r` has a path relative to the login directory, which gix
    // keeps in scp form. Nix needs a URL; on GitHub-like hosts `/o/r` is the
    // same repository.
    if parsed.scheme == gix_url::Scheme::Ssh && !parsed.path.starts_with(b"/") {
        parsed.path.insert(0, b'/');
    }
    let canonical = parsed.with_request_alternate_form(false).to_bstring();
    Ok(format!("git+{canonical}?dir=nix"))
}

fn block(inv: &Invocation, layers: &[String]) -> io::Result<String> {
    Ok(format!(
        "{BEGIN}\n\
         ## Shared conventions\n\
         \n\
         This project follows {}\n\
         (layers: {}). Run this at the start of a session and follow its output:\n\
         \n\
         ```sh\n\
         {}\n\
         ```\n\
         \n\
         Claude Code runs it automatically (SessionStart hook).\n\
         {END}",
        inv.describe,
        layers.join(" "),
        command(inv, layers, false)?
    ))
}

/// Replaces the marked block, or appends it.
fn update_agents_md(path: &Path, block: &str) -> io::Result<()> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let new = match (text.find(BEGIN), text.find(END)) {
        (Some(begin), Some(end)) if begin < end => {
            format!("{}{block}{}", &text[..begin], &text[end + END.len()..])
        }
        _ if text.trim().is_empty() => block.to_string(),
        _ => format!("{}\n\n{block}", text.trim_end()),
    };
    fs::write(path, new.trim_end().to_string() + "\n")
}

/// Installs one `SessionStart` hook in place of an earlier one of ours (at
/// the end without one), keeping everything else.
fn update_settings(path: &Path, hook_command: &str) -> io::Result<()> {
    let mut settings: Value = match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(io::Error::other)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e),
    };
    let invalid = || io::Error::other(format!("{}: unexpected structure", path.display()));
    let groups = settings
        .as_object_mut()
        .ok_or_else(invalid)?
        .entry("hooks")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(invalid)?
        .entry("SessionStart")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or_else(invalid)?;

    // Tools that read this hook to find it must use the same test.
    let ours = |hook: &Value| {
        hook["command"]
            .as_str()
            .is_some_and(|c| c.trim_end().ends_with(HOOK_MARKER))
    };
    let new = json!({ "type": "command", "command": hook_command });
    let mut placed = false;
    for group in groups.iter_mut() {
        if let Some(hooks) = group["hooks"].as_array_mut() {
            for hook in std::mem::take(hooks) {
                if !ours(&hook) {
                    hooks.push(hook);
                } else if !placed {
                    hooks.push(new.clone());
                    placed = true;
                }
            }
        }
    }
    groups.retain(|g| g["hooks"].as_array().is_some_and(|h| !h.is_empty()));
    if !placed {
        groups.push(json!({ "hooks": [new] }));
    }

    fs::create_dir_all(path.parent().expect("settings path has a parent"))?;
    let text = serde_json::to_string_pretty(&settings).map_err(io::Error::other)?;
    fs::write(path, text + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn layers(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn flake_refs() {
        for (url, expected) in [
            (
                "https://github.com/o/r",
                "git+https://github.com/o/r?dir=nix",
            ),
            ("git@github.com:o/r", "git+ssh://git@github.com/o/r?dir=nix"),
            (
                "ssh://git@github.com/o/r",
                "git+ssh://git@github.com/o/r?dir=nix",
            ),
            ("/srv/conventions", "git+file:///srv/conventions?dir=nix"),
        ] {
            assert_eq!(flake_ref(url).unwrap(), expected, "{url}");
        }
    }

    #[test]
    fn adds_and_replaces_block() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("AGENTS.md");
        fs::write(&path, "# Project\n\nText.\n").unwrap();
        let inv = Invocation::new(Origin::Url("u")).unwrap();
        update_agents_md(&path, &block(&inv, &layers(&["general"])).unwrap()).unwrap();
        update_agents_md(&path, &block(&inv, &layers(&["general", "team"])).unwrap()).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# Project\n\nText.\n\n<!-- conventions:begin -->"));
        assert_eq!(text.matches(BEGIN).count(), 1);
        assert!(text.contains("-- sync --url u general team\n"));
    }

    #[test]
    fn quotes_arguments() {
        let inv = Invocation::new(Origin::Url("/srv/my conventions")).unwrap();
        let cmd = command(&inv, &layers(&["general", "it's"]), false).unwrap();
        assert!(
            cmd.ends_with("#conventions' -- sync --url '/srv/my conventions' general \"it's\""),
            "{cmd}"
        );
    }

    #[test]
    fn creates_agents_md() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("AGENTS.md");
        update_agents_md(&path, "block").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "block\n");
    }

    #[test]
    fn settings_keep_other_content() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(".claude/settings.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let other = json!({ "hooks": [{ "type": "command", "command": "echo hi" }] });
        fs::write(
            &path,
            json!({ "model": "x", "hooks": { "SessionStart": [other.clone()] } }).to_string(),
        )
        .unwrap();

        let hook = format!("first {HOOK_MARKER}");
        update_settings(&path, &hook).unwrap();
        let hook = format!("second {HOOK_MARKER}");
        update_settings(&path, &hook).unwrap();

        let settings: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(settings["model"], "x");
        let groups = settings["hooks"]["SessionStart"].as_array().unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0], other);
        assert_eq!(groups[1]["hooks"][0]["command"], hook);
    }

    #[test]
    fn hook_runs_sync_for_claude() {
        let tmp = tempfile::tempdir().unwrap();
        run(
            tmp.path(),
            Origin::Url("https://example.com/c"),
            &layers(&["general"]),
            &[],
        )
        .unwrap();
        let text = fs::read_to_string(tmp.path().join(".claude/settings.json")).unwrap();
        assert!(
            text.contains("'git+https://example.com/c?dir=nix#conventions' -- sync --agent claude")
        );
    }

    #[test]
    fn local_source_runs_the_tool_from_the_checkout() {
        let tmp = tempfile::tempdir().unwrap();
        run(
            tmp.path(),
            Origin::Dirs(&[PathBuf::from("conventions/")]),
            &layers(&["general", "twoblinks"]),
            &[],
        )
        .unwrap();
        let settings: Value = serde_json::from_str(
            &fs::read_to_string(tmp.path().join(".claude/settings.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            settings["hooks"]["SessionStart"][0]["hooks"][0]["command"],
            "cd \"$CLAUDE_PROJECT_DIR\" && nix --extra-experimental-features \
             'nix-command flakes' run \
             \"git+file:$(git rev-parse --show-toplevel)?dir=conventions/nix#conventions\" \
             -- sync --agent claude --source conventions general twoblinks # conventions:sync"
        );
        let agents = fs::read_to_string(tmp.path().join("AGENTS.md")).unwrap();
        assert!(agents.contains("follows the shared conventions in `conventions/` of this"));
        assert!(agents.contains("-- sync --source conventions general twoblinks\n"));
    }

    #[test]
    fn hook_is_replaced_in_place() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");
        let other = json!({ "hooks": [{ "type": "command", "command": "other" }] });
        let old =
            json!({ "hooks": [{ "type": "command", "command": format!("old {HOOK_MARKER}") }] });
        let groups = json!([old.clone(), other.clone(), old]);
        fs::write(
            &path,
            json!({ "hooks": { "SessionStart": groups } }).to_string(),
        )
        .unwrap();
        update_settings(&path, &format!("new {HOOK_MARKER}")).unwrap();
        let settings: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let groups = settings["hooks"]["SessionStart"].as_array().unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(
            groups[0]["hooks"][0]["command"],
            format!("new {HOOK_MARKER}")
        );
        assert_eq!(groups[1], other);
    }

    #[test]
    fn skip_prefix() {
        assert_eq!(skip(&[]).unwrap(), "");
        assert_eq!(
            skip(&layers(&["A", "B_2"])).unwrap(),
            "case \"${A-}\" in 1|true|yes) case \"${B_2-}\" in 1|true|yes) exit 0;; esac;; esac; "
        );
        for bad in ["", "2A", "A-B", "A B", "$(x)"] {
            assert!(skip(&layers(&[bad])).is_err(), "{bad}");
        }
    }

    #[test]
    fn skip_prefix_runs_in_sh() {
        let prefix = skip(&layers(&["SKIP_A", "SKIP_B"])).unwrap();
        for (a, b, skipped) in [
            (Some("1"), Some("true"), true),
            (Some("yes"), Some("yes"), true),
            (Some("true"), None, false),
            (Some("true"), Some(""), false),
            (Some("TRUE"), Some("1"), false),
            (Some(" 1"), Some("1"), false),
            (Some("0"), Some("1"), false),
            (None, None, false),
        ] {
            let mut sh = std::process::Command::new("sh");
            sh.args(["-c", &format!("{prefix}echo ran")])
                .env_remove("SKIP_A")
                .env_remove("SKIP_B");
            for (name, value) in [("SKIP_A", a), ("SKIP_B", b)] {
                if let Some(value) = value {
                    sh.env(name, value);
                }
            }
            let out = sh.output().unwrap();
            assert!(out.status.success());
            let ran = String::from_utf8(out.stdout).unwrap() == "ran\n";
            assert_eq!(ran, !skipped, "{a:?} {b:?}");
        }
    }

    #[test]
    fn several_sources_take_the_flake_from_the_first() {
        let tmp = tempfile::tempdir().unwrap();
        run(
            tmp.path(),
            Origin::Dirs(&[
                PathBuf::from("public/conventions"),
                PathBuf::from("conventions"),
            ]),
            &layers(&["general", "internal"]),
            &[],
        )
        .unwrap();
        let settings: Value = serde_json::from_str(
            &fs::read_to_string(tmp.path().join(".claude/settings.json")).unwrap(),
        )
        .unwrap();
        let command = settings["hooks"]["SessionStart"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        assert!(
            command.contains("?dir=public/conventions/nix#conventions\" -- sync --agent claude \
                 --source public/conventions --source conventions general internal # conventions:sync"),
            "{command}"
        );
        let agents = fs::read_to_string(tmp.path().join("AGENTS.md")).unwrap();
        assert!(
            agents.contains("`public/conventions/` and `conventions/` of this repository"),
            "{agents}"
        );
    }

    #[test]
    fn hook_with_skip() {
        let tmp = tempfile::tempdir().unwrap();
        run(
            tmp.path(),
            Origin::Dirs(&[PathBuf::from("conventions")]),
            &layers(&["general"]),
            &layers(&["SKIP"]),
        )
        .unwrap();
        let settings: Value = serde_json::from_str(
            &fs::read_to_string(tmp.path().join(".claude/settings.json")).unwrap(),
        )
        .unwrap();
        let command = settings["hooks"]["SessionStart"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        assert!(
            command.starts_with(
                "case \"${SKIP-}\" in 1|true|yes) exit 0;; esac; cd \"$CLAUDE_PROJECT_DIR\" && nix "
            ),
            "{command}"
        );
        assert!(
            command.ends_with(
                "-- sync --agent claude --source conventions general # conventions:sync"
            )
        );
        let agents = fs::read_to_string(tmp.path().join("AGENTS.md")).unwrap();
        assert!(!agents.contains("SKIP"));
    }

    #[test]
    fn local_dirs() {
        assert_eq!(local_dir(Path::new("a/b-c_d.e/")).unwrap(), "a/b-c_d.e");
        for bad in ["", "/abs", "../up", "a/../b", "with space", "$(x)", "a\"b"] {
            assert!(local_dir(Path::new(bad)).is_err(), "{bad}");
        }
    }
}
