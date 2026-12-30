//! `agent-hook`: Claude Code's `PreToolUse` hook for the conventions. Reads
//! the hook's JSON on stdin; exit status 2 blocks the call and shows
//! stderr to the agent; a permission decision `allow` on stdout skips the
//! permission prompt. It runs before every Bash call, file write and
//! `EnterWorktree`, so it starts no other program, except one jj call
//! (no snapshot, no import from git) with a time limit for an
//! `EnterWorktree` into a jj workspace.
//!
//! A successful exit with no output leaves the decision to Claude Code.
//! This also happens when the event cannot be read or parsed.

mod scratch;
mod shell;
mod workspaces;
mod worktree;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Parser;
use serde_json::Value;

/// Block tool calls that the conventions do differently, and say how; allow
/// some without asking.
///
/// Paths in shared temporary directories (rule `scratch-files`), for Bash,
/// Write, Edit and `NotebookEdit`. Allows `EnterWorktree` into a jj
/// workspace that `jjx wt` made on a recent trunk revision (with `--jj`).
#[derive(Debug, Parser)]
#[command(version)]
struct Cli {
    /// Also block jj workspace/checkouts in forms that stay sandboxed,
    /// with the standalone command form that runs outside it.
    #[arg(long)]
    jj_workspaces: bool,
    /// The jj that tells whether a workspace's working copy is on a recent
    /// trunk revision. Without it, `EnterWorktree` gets no decision.
    #[arg(long, value_name = "PATH")]
    jj: Option<PathBuf>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        return ExitCode::SUCCESS;
    }
    // Not a hook event: nothing to check.
    let Ok(event) = serde_json::from_str::<Value>(&input) else {
        return ExitCode::SUCCESS;
    };
    let reasons = check(&cli, &event);
    if reasons.is_empty() {
        let parents = |workspace: &Path| {
            let jj = cli.jj.as_deref()?;
            worktree::parents(jj, workspace)
        };
        if let Some(reason) = allow(&event, &parents) {
            println!("{}", decision(&reason));
        }
        return ExitCode::SUCCESS;
    }
    eprintln!("{}", reasons.join("\n\n"));
    ExitCode::from(2)
}

/// Why the call may run without asking the person. `parents` answers for
/// a jj workspace as `worktree::parents` does.
fn allow(event: &Value, parents: &dyn Fn(&Path) -> Option<String>) -> Option<String> {
    let cwd = Path::new(event["cwd"].as_str().unwrap_or_default());
    match event["tool_name"].as_str()? {
        "EnterWorktree" => worktree::allows(event["tool_input"]["path"].as_str()?, cwd, parents),
        _ => None,
    }
}

/// The hook's output that allows the call.
fn decision(reason: &str) -> Value {
    serde_json::json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "allow",
            "permissionDecisionReason": reason,
        }
    })
}

/// Why the call should not run, one entry per check that objects.
fn check(cli: &Cli, event: &Value) -> Vec<String> {
    let tool = event["tool_name"].as_str().unwrap_or_default();
    let input = &event["tool_input"];
    let cwd = Path::new(event["cwd"].as_str().unwrap_or_default());
    let mut reasons = Vec::new();
    match tool {
        "Bash" => {
            let command = input["command"].as_str().unwrap_or_default();
            // Outside the sandbox anyway: any form of jj workspace works.
            let unsandboxed = input["dangerouslyDisableSandbox"].as_bool() == Some(true);
            if cli.jj_workspaces && !unsandboxed && workspaces::blocks(command) {
                reasons.push(workspaces::USAGE.to_owned());
            }
            if let Some(path) = scratch::in_command(command) {
                reasons.push(scratch::usage(&path, cwd));
            }
        }
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => {
            let path = input["file_path"]
                .as_str()
                .or_else(|| input["notebook_path"].as_str())
                .unwrap_or_default();
            if scratch::is_shared_temp(path) {
                reasons.push(scratch::usage(path, cwd));
            }
        }
        _ => {}
    }
    reasons
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const NONE: [String; 0] = [];

    fn reasons(jj_workspaces: bool, event: &Value) -> Vec<String> {
        check(
            &Cli {
                jj_workspaces,
                jj: None,
            },
            event,
        )
    }

    #[test]
    fn bash() {
        let bash = |command: &str| json!({"tool_name": "Bash", "tool_input": {"command": command}, "cwd": "/w"});
        assert_eq!(reasons(true, &bash("ls")), NONE);
        assert_eq!(reasons(true, &bash("jj wt x")), [workspaces::USAGE]);
        assert_eq!(reasons(false, &bash("jj wt x")), NONE);
        assert_eq!(reasons(true, &bash("jj wt x > /tmp/out")).len(), 2);
        let unsandboxed = json!({"tool_name": "Bash", "tool_input": {"command": "cd x && jjx wt y", "dangerouslyDisableSandbox": true}});
        assert_eq!(reasons(true, &unsandboxed), NONE);
    }

    #[test]
    fn file_tools() {
        let write = json!({"tool_name": "Write", "tool_input": {"file_path": "/tmp/pr.md", "content": ""}, "cwd": "/w"});
        let [reason] = &reasons(false, &write)[..] else {
            panic!("not one reason");
        };
        assert!(reason.contains("`/tmp/pr.md`"), "{reason}");
        let notebook = json!({"tool_name": "NotebookEdit", "tool_input": {"notebook_path": "/private/tmp/n.ipynb"}});
        assert_eq!(reasons(false, &notebook).len(), 1);
        let edit = json!({"tool_name": "Edit", "tool_input": {"file_path": "/w/.scratch/pr.md"}});
        assert_eq!(reasons(false, &edit), NONE);
        let read = json!({"tool_name": "Read", "tool_input": {"file_path": "/tmp/pr.md"}});
        assert_eq!(reasons(false, &read), NONE);
    }

    #[test]
    fn enter_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let ws = root.join(".worktrees/topic");
        std::fs::create_dir_all(root.join(".jj/repo")).unwrap();
        std::fs::create_dir_all(ws.join(".jj")).unwrap();
        std::fs::write(ws.join(".jj/repo"), "../../../.jj/repo").unwrap();
        std::fs::write(ws.join(".git"), "gitdir: x").unwrap();
        let enter = |path: &str| json!({"tool_name": "EnterWorktree", "tool_input": {"path": path}, "cwd": root});
        let event = enter(ws.to_str().unwrap());
        assert_eq!(reasons(true, &event), NONE);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let on_trunk = |_: &Path| Some(format!("true {now}\n"));
        let allow = |event: &Value| allow(event, &on_trunk);
        let output = decision(&allow(&event).unwrap());
        assert_eq!(output["hookSpecificOutput"]["hookEventName"], "PreToolUse");
        assert_eq!(output["hookSpecificOutput"]["permissionDecision"], "allow");
        assert_eq!(allow(&enter(root.to_str().unwrap())), None);
        let by_name =
            json!({"tool_name": "EnterWorktree", "tool_input": {"name": "x"}, "cwd": root});
        assert_eq!(allow(&by_name), None);
        let bash = json!({"tool_name": "Bash", "tool_input": {"command": "ls"}, "cwd": root});
        assert_eq!(allow(&bash), None);
        // Without jj's answer.
        assert_eq!(super::allow(&event, &|_| None), None);
    }
}
