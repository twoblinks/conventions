//! `sysv-shm-gc`: removes the System V shared memory segments on macOS
//! that nothing uses any more: no process attached, and neither the process
//! that made one nor the last one attached still running.
//!
//! PostgreSQL leaves one behind each time it starts in Claude Code's
//! sandbox (`shmget` makes it, the sandbox refuses what follows), and macOS
//! has 32 for the whole machine (`kern.sysv.shmmni`): once they are taken,
//! PostgreSQL fails outside the sandbox too. As root it removes every
//! user's segments, otherwise one's own; a segment meant to outlive its
//! creator with nothing attached goes too. darwinModules.claude-sandbox runs
//! it every minute (docs/claude-sandbox.md).
//!
//! `--dry-run` prints candidates for all owners without calling
//! [`sysv_shm::remove`]. A normal run skips segments that disappeared
//! or belong to someone else when the kernel refuses permission.

use std::io::Error;
use std::process::{Command, ExitCode};

use clap::Parser;
use rustix::io::Errno;
use rustix::process::{Pid, test_kill_process};

/// Remove System V shared memory segments that nothing uses any more.
#[derive(Debug, Parser)]
#[command(version)]
struct Cli {
    /// Only list them, other users' too, which only root removes.
    #[arg(long)]
    dry_run: bool,
}

/// A row of `ipcs -m -o -p`.
#[derive(Debug, PartialEq, Eq)]
struct Segment {
    id: i32,
    owner: String,
    attached: u64,
    creator: i32,
    last: i32,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let segments = match list() {
        Ok(segments) => segments,
        Err(e) => {
            eprintln!("sysv-shm-gc: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut failed = false;
    for s in segments.iter().filter(|s| unused(s, running)) {
        let what = format!("segment {} of {} ({})", s.id, s.owner, why(s));
        if cli.dry_run {
            println!("would remove {what}");
            continue;
        }
        match remove(s.id) {
            Ok(true) => println!("removed {what}"),
            // Another user's, or gone meanwhile.
            Ok(false) => {}
            Err(e) => {
                eprintln!("sysv-shm-gc: cannot remove {what}: {e}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// The machine's segments, from `ipcs`: the kernel lists them only through
/// a private sysctl.
fn list() -> Result<Vec<Segment>, String> {
    let out = Command::new("/usr/bin/ipcs")
        .args(["-m", "-o", "-p"])
        .output()
        .map_err(|e| format!("cannot run /usr/bin/ipcs: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "ipcs failed ({}): {} (in Claude Code's sandbox it cannot read the table: run it outside)",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    parse(&String::from_utf8_lossy(&out.stdout))
}

fn parse(text: &str) -> Result<Vec<Segment>, String> {
    let header: Vec<&str> = text
        .lines()
        .find(|l| l.starts_with("T "))
        .ok_or("no header in the output of ipcs")?
        .split_whitespace()
        .collect();
    let column = |name: &str| {
        header
            .iter()
            .position(|h| *h == name)
            .ok_or(format!("no column {name} in the output of ipcs"))
    };
    let (id, owner, attached, creator, last) = (
        column("ID")?,
        column("OWNER")?,
        column("NATTCH")?,
        column("CPID")?,
        column("LPID")?,
    );
    text.lines()
        .filter(|l| l.starts_with("m "))
        .map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let field = |i: usize| {
                fields
                    .get(i)
                    .copied()
                    .ok_or(format!("short row in the output of ipcs: {line}"))
            };
            let number = |i: usize| {
                field(i)?
                    .parse::<i64>()
                    .map_err(|e| format!("{e} in the output of ipcs: {line}"))
            };
            let pid = |i: usize| {
                i32::try_from(number(i)?).map_err(|e| format!("{e} in the output of ipcs: {line}"))
            };
            Ok(Segment {
                id: pid(id)?,
                owner: field(owner)?.to_owned(),
                attached: u64::try_from(number(attached)?)
                    .map_err(|e| format!("{e} in the output of ipcs: {line}"))?,
                creator: pid(creator)?,
                last: pid(last)?,
            })
        })
        .collect()
}

/// Nothing attached, and neither its creator nor the last process attached
/// running (0: none ever attached). A reused PID keeps it: the safe side.
fn unused(s: &Segment, running: impl Fn(i32) -> bool) -> bool {
    s.attached == 0 && !running(s.creator) && !running(s.last)
}

fn why(s: &Segment) -> String {
    if s.last == 0 {
        format!("never attached, creator {} gone", s.creator)
    } else {
        format!(
            "nothing attached, creator {} and last user {} gone",
            s.creator, s.last
        )
    }
}

fn running(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    // Not 0 or negative (a process group): checked above.
    let Some(pid) = Pid::from_raw(pid) else {
        return false;
    };
    // EPERM: it exists, under another user.
    matches!(test_kill_process(pid), Ok(()) | Err(Errno::PERM))
}

/// Removes a segment; `false` when it is another user's or already gone.
/// Removing one that a process attaches meanwhile only takes its key away:
/// the kernel frees it when the last process detaches.
fn remove(id: i32) -> Result<bool, Error> {
    match sysv_shm::remove(id) {
        Ok(()) => Ok(true),
        Err(e) => match Errno::from_io_error(&e) {
            Some(Errno::PERM | Errno::ACCESS | Errno::INVAL) => Ok(false),
            _ => Err(e),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // From this machine, two of PostgreSQL's and one of another user's.
    const IPCS: &str = "IPC status from <running system> as of Sat Oct 24 15:55:43 CEST 2026
T     ID     KEY        MODE       OWNER    GROUP NATTCH  CPID  LPID
Shared Memory:
m 50659328 0x028f7e89 --rw------- jdoe            staff      0  60950      0
m 35717121 0x028f7a25 --rw------- jdoe            staff      2  59554  59560
m  65539 0x00000000 --rw-rw-rw-    _nixbld1    nixbld      0  1201   1305
";

    fn segment(id: i32, owner: &str, attached: u64, creator: i32, last: i32) -> Segment {
        Segment {
            id,
            owner: owner.to_owned(),
            attached,
            creator,
            last,
        }
    }

    #[test]
    fn parses_the_rows_by_the_header() {
        assert_eq!(
            parse(IPCS).unwrap(),
            vec![
                segment(50_659_328, "jdoe", 0, 60950, 0),
                segment(35_717_121, "jdoe", 2, 59554, 59560),
                segment(65539, "_nixbld1", 0, 1201, 1305),
            ]
        );
    }

    #[test]
    fn an_empty_table_has_no_rows() {
        let empty = "IPC status from <running system>\nT     ID     KEY        MODE       OWNER    GROUP NATTCH  CPID  LPID\nShared Memory:\n";
        assert_eq!(parse(empty).unwrap(), vec![]);
    }

    #[test]
    fn output_without_its_columns_is_an_error() {
        assert!(parse("Shared Memory:\nm 1 0x0 --rw- a b 0\n").is_err());
        let short = "T ID KEY MODE OWNER GROUP NATTCH CPID LPID\nm 1 0x0 --rw- a b 0\n";
        assert!(parse(short).unwrap_err().contains("short row"));
    }

    #[test]
    fn unused_only_without_attachments_and_live_processes() {
        let none = |_| false;
        assert!(unused(&segment(1, "a", 0, 10, 0), none));
        assert!(!unused(&segment(1, "a", 1, 10, 11), none));
        assert!(!unused(&segment(1, "a", 0, 10, 0), |pid| pid == 10));
        assert!(!unused(&segment(1, "a", 0, 10, 11), |pid| pid == 11));
    }

    #[test]
    fn this_process_runs_and_no_pid_does_not() {
        assert!(running(i32::try_from(std::process::id()).unwrap()));
        assert!(!running(0));
    }
}
