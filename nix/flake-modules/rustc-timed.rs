//! rustc, timed: crate2nixWorkspace's `timeRustc` (crate2nix-workspace.nix)
//! puts it in place of a toolchain's `bin/rustc`. After a compile (a call
//! with `--crate-name`) it prints one line to stderr:
//!
//! `@tb-rustc {"crate":…,"type":…,"wall":…,"user":…,"system":…,"maxrss_kb":…,"blocks_in":…,"blocks_out":…}`
//!
//! rustc's output and exit code stay as they are (128 + the signal when a
//! signal ends it). Other calls (`rustc -vV`, `--print`) become rustc
//! itself. std only: built with plain rustc, `TB_RUSTC_TOOLCHAIN` the
//! toolchain whose rustc it runs.
//!
//! buildRustCrate maps its `rust` to `/rustc` in the outputs
//! (`--remap-path-prefix=${rust}=/rustc`), which names the timed toolchain;
//! the real one gets the same mapping here, so the outputs stay the bytes
//! they were without the timing.
//!
//! The figures are `getrusage(RUSAGE_CHILDREN)`: rustc and what it runs, so
//! user and system time include linking (cc, ld), and `maxrss_kb` is the
//! largest of rustc and the linker.

#![expect(unsafe_code, reason = "getrusage, through FFI")]

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Write as _;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

const TOOLCHAIN: &str = env!("TB_RUSTC_TOOLCHAIN");

#[repr(C)]
#[derive(Default)]
struct Timeval {
    sec: i64,
    // suseconds_t: int32 on macOS (padded to 16 bytes), long on Linux.
    #[cfg(target_os = "macos")]
    usec: i32,
    #[cfg(not(target_os = "macos"))]
    usec: i64,
}

/// `struct rusage`, the same on Linux and macOS (64 bit): two timevals,
/// then 14 longs.
#[repr(C)]
#[derive(Default)]
struct Rusage {
    utime: Timeval,
    stime: Timeval,
    maxrss: i64,
    ixrss: i64,
    idrss: i64,
    isrss: i64,
    minflt: i64,
    majflt: i64,
    nswap: i64,
    inblock: i64,
    oublock: i64,
    msgsnd: i64,
    msgrcv: i64,
    nsignals: i64,
    nvcsw: i64,
    nivcsw: i64,
}

const RUSAGE_CHILDREN: i32 = -1;

unsafe extern "C" {
    fn getrusage(who: i32, usage: *mut Rusage) -> i32;
}

fn seconds(t: &Timeval) -> f64 {
    let secs = Duration::from_secs(u64::try_from(t.sec).unwrap_or(0));
    let micros = Duration::from_micros(u64::try_from(t.usec).unwrap_or(0));
    (secs + micros).as_secs_f64()
}

/// The value of `--<name> <value>` or `--<name>=<value>`; for
/// `--crate-type` all of them, joined by commas.
fn option(args: &[OsString], name: &str) -> Option<String> {
    let flag = format!("--{name}");
    let prefix = format!("--{name}=");
    let mut values = Vec::new();
    let mut args = args.iter().map(|a| a.to_string_lossy());
    while let Some(arg) = args.next() {
        if arg == flag {
            values.extend(args.next().map(std::borrow::Cow::into_owned));
        } else if let Some(value) = arg.strip_prefix(&prefix) {
            values.push(value.to_owned());
        }
    }
    (!values.is_empty()).then(|| values.join(","))
}

/// A JSON string, quoted.
fn json(s: &str) -> String {
    let mut out = String::from('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn main() -> ExitCode {
    let rustc = format!("{TOOLCHAIN}/bin/rustc");
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let Some(krate) = option(&args, "crate-name") else {
        let err = Command::new(&rustc).args(&args).exec();
        eprintln!("rustc-timed: {rustc}: {err}");
        return ExitCode::from(127);
    };
    let kind = if args.iter().any(|a| a == "--test") {
        "test".to_owned()
    } else if krate == "build_script_build" {
        "build-script".to_owned()
    } else {
        // Without --crate-type, rustc builds a binary.
        option(&args, "crate-type").unwrap_or_else(|| "bin".to_owned())
    };

    let start = Instant::now();
    let status = Command::new(&rustc)
        .args(&args)
        .arg(format!("--remap-path-prefix={TOOLCHAIN}=/rustc"))
        .status();
    let wall = start.elapsed().as_secs_f64();
    let status = match status {
        Ok(status) => status,
        Err(err) => {
            eprintln!("rustc-timed: {rustc}: {err}");
            return ExitCode::from(127);
        }
    };

    let mut usage = Rusage::default();
    // SAFETY: `usage` is a `struct rusage` that getrusage fills.
    if unsafe { getrusage(RUSAGE_CHILDREN, &raw mut usage) } == 0 {
        // ru_maxrss is in bytes on macOS, KiB on Linux.
        let maxrss_kb = if cfg!(target_os = "macos") {
            usage.maxrss / 1024
        } else {
            usage.maxrss
        };
        // Ignore a closed stderr: the line is not worth failing the build.
        let _ = writeln!(
            std::io::stderr(),
            "@tb-rustc {{\"crate\":{},\"type\":{},\"wall\":{wall:.3},\"user\":{:.3},\"system\":{:.3},\"maxrss_kb\":{maxrss_kb},\"blocks_in\":{},\"blocks_out\":{}}}",
            json(&krate),
            json(&kind),
            seconds(&usage.utime),
            seconds(&usage.stime),
            usage.inblock,
            usage.oublock,
        );
    }

    match (status.code(), status.signal()) {
        (Some(code), _) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        (None, Some(signal)) => ExitCode::from(u8::try_from(128 + signal).unwrap_or(1)),
        (None, None) => ExitCode::FAILURE,
    }
}
