//! Runs a helper program for its output, with a limit on the time and on the output, so a
//! damaged file cannot make the indexer wait or fill its memory.

use std::{
    io::Read,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// How often a running helper is checked.
const POLL: Duration = Duration::from_millis(20);

/// The standard output of `command`, at most `max_bytes` of it, or `None` when it fails or
/// runs longer than `limit` (it is stopped then).
pub fn output_within(mut command: Command, limit: Duration, max_bytes: u64) -> Option<Vec<u8>> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.take(max_bytes).read_to_end(&mut bytes);
        bytes
    });
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            _ => break None,
        }
    };
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let bytes = reader.join().ok()?;
    status.filter(|status| status.success()).map(|_| bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_is_kept_and_a_slow_helper_is_stopped() {
        let mut echo = Command::new("printf");
        echo.arg("hello");
        assert_eq!(
            output_within(echo, Duration::from_secs(5), 3).as_deref(),
            Some(&b"hel"[..])
        );
        let mut sleep = Command::new("sleep");
        sleep.arg("10");
        let started = Instant::now();
        assert_eq!(output_within(sleep, Duration::from_millis(100), 10), None);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
