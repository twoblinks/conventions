//! jj workspace and revision checkouts in the form excluded from the sandbox.
//!
//! Checkouts and history rewrites can replace protected tracked files,
//! including in working-copy descendants. The managed exclusions match
//! only standalone canonical commands. Catch common nonmatching forms
//! before jj changes history and then fails its checkout. This is guidance,
//! not a shell security boundary; permission review still decides the call.

use crate::shell;

pub(crate) const USAGE: &str = "\
Run jj checkouts and history rewrites as one Bash call, starting with the \
excluded command: `jj rebase ...`, `jj edit ...`, `jj new ...`, or \
`jj workspace update-stale`. Put global options after those words, e.g. \
`jj rebase -R <repo> ...`, not `jj -R <repo> rebase ...`. No `cd ... &&`, \
wrappers, pipeline, redirection or `$(...)`: those forms stay sandboxed. \
A checkout may replace protected tracked files such as .claude/settings.json; \
jj can change history before that checkout fails. Make/remove workspaces \
with standalone `jjx wt <name> [-r <rev>]` / `jjx wr [<name>]`, not `jj wt`, \
`jt` or `jj workspace add`. `jjx wt` prints the workspace directory; use \
that directory in later calls.";

/// jj's global options that take a value: the subcommand comes after it.
const JJ_VALUE_OPTIONS: [&str; 7] = [
    "-R",
    "--repository",
    "--at-op",
    "--at-operation",
    "--color",
    "--config",
    "--config-file",
];
/// Words before a command that run it.
const WRAPPERS: [&str; 5] = ["command", "env", "exec", "nohup", "time"];

/// Whether a checkout command uses a form that stays in the sandbox.
pub(crate) fn blocks(command: &str) -> bool {
    let command = shell::without_heredocs(command);
    let Some(tokens) = shell::tokens(&command) else {
        return false;
    };
    let commands = shell::simple_commands(&tokens);
    if !commands.iter().any(|c| needs_outside(c)) {
        return false;
    }
    let alone = matches!(&commands[..], [c] if c.len() == tokens.len())
        && (matches!(&commands[0][..], ["jjx", "wt" | "wr", ..])
            || matches!(&commands[0][..], ["jj", args @ ..] if checkout(args)))
        && !command.contains(['$', '`', '\n']);
    !alone
}

/// The command's name and arguments, without assignments and wrappers.
fn program<'a>(words: &'a [&'a str]) -> Option<(&'a str, &'a [&'a str])> {
    let name = |w: &'a str| w.rsplit('/').next().unwrap_or(w);
    let mut i = 0;
    while i < words.len() {
        if words[i].contains('=') {
            i += 1;
        } else if WRAPPERS.contains(&name(words[i])) {
            i += 1;
            while i < words.len() && words[i].starts_with('-') {
                let takes_value = matches!(words[i], "-u" | "--unset" | "-C" | "--chdir");
                i += if takes_value { 2 } else { 1 };
            }
        } else {
            return Some((name(words[i]), &words[i + 1..]));
        }
    }
    None
}

/// Canonical operation prefixes also listed in the managed exclusions.
/// Read-only, metadata/config, diffedit and resolve stay sandboxed.
fn checkout(args: &[&str]) -> bool {
    matches!(
        args,
        [
            "abandon"
                | "absorb"
                | "edit"
                | "new"
                | "next"
                | "prev"
                | "parallelize"
                | "rebase"
                | "restore"
                | "revert"
                | "simplify-parents"
                | "split"
                | "squash"
                | "undo"
                | "redo",
            ..
        ] | ["workspace", "update-stale", ..]
            | ["op" | "operation", "restore", ..]
    )
}

fn needs_outside(words: &[&str]) -> bool {
    if is_workspace_command(words) {
        return true;
    }
    match program(words) {
        Some(("jj", args)) => {
            let args = subcommand(args, &JJ_VALUE_OPTIONS);
            checkout(args)
                || matches!(args, ["e" | "n" | "nt", ..])
                || matches!(args, ["workspace", rest @ ..]
                    if matches!(subcommand(rest, &JJ_VALUE_OPTIONS), ["update-stale", ..]))
                || matches!(args, ["op" | "operation", rest @ ..]
                    if matches!(subcommand(rest, &JJ_VALUE_OPTIONS), ["restore", ..]))
        }
        // Literal shell wrappers are common but do not match exclusions.
        Some(("sh" | "bash" | "zsh", args)) => args
            .windows(2)
            .find_map(|pair| {
                let flag = pair[0];
                (flag.starts_with('-') && !flag.starts_with("--") && flag.contains('c'))
                    .then_some(pair[1])
            })
            .and_then(|script| shell::tokens(&shell::without_heredocs(script)))
            .is_some_and(|tokens| {
                shell::simple_commands(&tokens)
                    .iter()
                    .any(|c| needs_outside(c))
            }),
        _ => false,
    }
}

/// The arguments from the first that is no option or an option's value.
fn subcommand<'a>(args: &'a [&'a str], value_options: &[&str]) -> &'a [&'a str] {
    let mut i = 0;
    while i < args.len() {
        if value_options.contains(&args[i]) {
            i += 2;
        } else if args[i].starts_with('-') {
            i += 1;
        } else {
            return &args[i..];
        }
    }
    &[]
}

fn is_workspace_command(words: &[&str]) -> bool {
    match program(words) {
        Some(("jt", _)) => true,
        Some(("jjx", args)) => matches!(subcommand(args, &[]), ["wt" | "wr", ..]),
        Some(("jj", args)) => match subcommand(args, &JJ_VALUE_OPTIONS) {
            ["wt" | "wr", ..] => true,
            // Elsewhere, such as in a scratch repository, it may work.
            ["workspace", "add", rest @ ..] => rest.iter().any(|a| a.contains("worktrees/")),
            _ => false,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows() {
        for c in [
            "jjx wt topic",
            "jjx wt topic -r main",
            "jjx wr",
            "jj workspace list",
            "grep \"jj workspace add\" README.md",
            "jj log -r wt",
            "jj git fetch",
            "cd \"$TMPDIR/repo\" && jj workspace add ../ws",
            "jjx wt topic \\\n  -r main",
            "cat > body.md <<'EOF'\njjx wt topic\njj workspace add .worktrees/x\nEOF",
            "echo 'unterminated",
        ] {
            assert!(!blocks(c), "blocked: {c}");
        }
    }

    #[test]
    fn checkout_commands_require_the_excluded_form() {
        for command in [
            "jj rebase -r @ -d main@origin",
            "jj edit @-",
            "jj new main@origin",
            "jj workspace update-stale",
            "jj abandon @",
            "jj squash --into @-",
            "jj restore --from @- experiments/fs/.claude/settings.json",
            "jj revert -r @-",
            "jj absorb",
            "jj parallelize -r @-",
            "jj simplify-parents -r @",
            "jj split -r @",
            "jj undo",
            "jj redo",
            "jj next",
            "jj prev",
            "jj op restore operation",
            "jj operation restore operation",
            "jj rebase -R /repo -r @ -d main@origin",
        ] {
            assert!(!blocks(command), "blocked standalone: {command}");
            assert!(
                blocks(&format!("cd /repo && {command}")),
                "not blocked: {command}"
            );
        }
        for command in [
            "jj e @-",
            "jj n main@origin",
            "jj nt",
            "jj -R /repo rebase -r @ -d main@origin",
            "jj --config-file config.toml edit @-",
            "jj --repository=/repo new main@origin",
            "jj workspace -R /repo update-stale",
            "jj op --color never restore operation",
            "jj rebase -r @ -d main@origin 2>&1",
            "jj edit @- | cat",
            "env -u NAME jj rebase -r @ -d main@origin",
            "env --chdir=/repo jj new main@origin",
            "/nix/store/example/bin/jj rebase -d main",
            "sh -c 'jj rebase -r @ -d main@origin'",
            "bash -lc 'jj workspace update-stale'",
            "bash -l -c 'jj rebase -d main'",
            "bash --noprofile --norc -c 'jj rebase -d main'",
            "jj new $(jj log --no-graph -r main -T commit_id)",
            "cd /repo && cat > .scratch/msg <<'EOF'\nmessage\nEOF\njj describe --stdin < .scratch/msg && jj bookmark create topic -r @ && jj git fetch && jj rebase -d main@origin && jj log -r @",
        ] {
            assert!(blocks(command), "not blocked nonmatching form: {command}");
        }
        for command in [
            "jj log",
            "jj status",
            "jj describe -m change",
            "jj bookmark set topic -r @",
            "jj config set --repo user.name example",
            "jj diffedit",
            "echo 'jj rebase -d main'",
        ] {
            assert!(!blocks(command), "not a checkout exclusion: {command}");
        }
    }

    #[test]
    fn blocks_forms_that_stay_in_the_sandbox() {
        for c in [
            "cd .. && jjx wt topic",
            "jjx wt topic 2>&1",
            "jjx wt topic | tail",
            "jjx wt $(echo topic)",
            "X=1 jjx wt topic",
            "jj -R /repo workspace add .worktrees/x",
            "jj workspace add .claude/worktrees/x",
            "jj wt topic",
            "/usr/bin/env jj --color never wr",
            "jt topic",
            "echo\njjx wr",
            "cat > f <<EOF\nx\nEOF\njj wt topic",
            "cat <<< x\njj wt topic\nx",
        ] {
            assert!(blocks(c), "not blocked: {c}");
        }
    }
}
