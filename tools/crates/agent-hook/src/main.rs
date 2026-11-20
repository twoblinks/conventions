//! `agent-hook`: Claude Code's `PreToolUse` hook for the conventions. Reads
//! the hook's JSON on stdin; exit status 2 blocks the call and shows
//! stderr to the agent. It runs before every Bash call and file write, so
//! it starts no other program.

mod scratch;
mod shell;
mod workspaces;

use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use serde_json::Value;

/// Block tool calls that the conventions do differently, and say how.
///
/// Paths in shared temporary directories (rule `scratch-files`), for Bash,
/// Write, Edit and `NotebookEdit`.
#[derive(Debug, Parser)]
#[command(version)]
struct Cli {
    /// Also block jj workspace/checkouts in forms that stay sandboxed,
    /// with the standalone command form that runs outside it.
    #[arg(long)]
    jj_workspaces: bool,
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
        return ExitCode::SUCCESS;
    }
    eprintln!("{}", reasons.join("\n\n"));
    ExitCode::from(2)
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
        check(&Cli { jj_workspaces }, event)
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
}
