//! Wall-clock limit and bounded output for external verification tools.
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::File,
    io::{Read, Seek},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

const OUTPUT_LIMIT: u64 = 64 * 1024 * 1024;

fn stop(child: &mut Child) {
    // The child has not yet been reaped, so its process group ID is still reserved.
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process_group};
        let _ = kill_process_group(Pid::from_child(child), Signal::KILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn read(mut file: File) -> Result<Vec<u8>> {
    file.rewind()?;
    let mut data = Vec::new();
    file.take(OUTPUT_LIMIT + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= OUTPUT_LIMIT,
        "tool output limit exceeded"
    );
    Ok(data)
}

/// Preserves caller-provided stdin. Temporary files avoid a pipe deadlock while
/// waiting and prevent a grandchild holding an inherited pipe from stalling EOF.
pub fn run(cmd: &mut Command, timeout_ms: u64) -> Result<Output> {
    ensure!(timeout_ms > 0, "timeout must be positive");
    let start = Instant::now();
    let limit = Duration::from_millis(timeout_ms);
    let stdout = tempfile::tempfile()?;
    let stderr = tempfile::tempfile()?;
    cmd.stdout(Stdio::from(stdout.try_clone()?))
        .stderr(Stdio::from(stderr.try_clone()?));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd
        .spawn()
        .with_context(|| format!("cannot run {:?}", cmd.get_program()))?;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Err(err) => {
                stop(&mut child);
                return Err(err.into());
            }
            Ok(None) => {}
        }
        let left = limit.saturating_sub(start.elapsed());
        if left.is_zero() {
            stop(&mut child);
            bail!("{:?} timed out after {timeout_ms} ms", cmd.get_program());
        }
        let oversized = |file: &File| file.metadata().is_ok_and(|m| m.len() > OUTPUT_LIMIT);
        if oversized(&stdout) || oversized(&stderr) {
            stop(&mut child);
            bail!("{:?} exceeded tool output limit", cmd.get_program());
        }
        thread::sleep(Duration::from_millis(3).min(left));
    };
    Ok(Output {
        status,
        stdout: read(stdout)?,
        stderr: read(stderr)?,
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn preserves_input_and_collects_both_streams_without_deadlock() {
        let mut input = tempfile::tempfile().unwrap();
        input.write_all(b"from stdin").unwrap();
        input.rewind().unwrap();
        let out = run(
            Command::new("sh")
                .args(["-c", "cat; head -c 131072 /dev/zero >&2; exit 7"])
                .stdin(input),
            5_000,
        )
        .unwrap();
        assert_eq!(out.status.code(), Some(7));
        assert_eq!(out.stdout, b"from stdin");
        assert_eq!(out.stderr.len(), 131072);
    }

    #[test]
    fn kills_the_tool_when_it_exceeds_the_limit() {
        let error = run(Command::new("sh").args(["-c", "sleep 30 & wait"]), 20).unwrap_err();
        assert!(error.to_string().contains("timed out"));
        assert!(run(&mut Command::new("true"), 0).is_err());
        assert!(run(&mut Command::new("/nonexistent/provably-test-tool"), 500).is_err());
    }
}
