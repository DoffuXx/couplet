//! Runs other programs without waiting for them forever.

use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, getpgrp, kill_process_group, test_kill_process};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

/// Time between two looks at a program that should end soon.
const POLL: Duration = Duration::from_millis(10);

/// How long the last words of a program that ended may take.
const GRACE: Duration = Duration::from_secs(1);

/// Turns every signal that asks this program to end into a flag, so that it can tidy up.
pub fn end_signals() -> io::Result<Arc<AtomicBool>> {
    let is_ending = Arc::new(AtomicBool::new(false));
    for signal in [SIGTERM, SIGHUP, SIGINT] {
        signal_hook::flag::register(signal, Arc::clone(&is_ending))?;
    }
    Ok(is_ending)
}

/// Like [`end_signals`], for a program that owns the screen.
///
/// There Ctrl+C is a key. It only becomes a signal while an editor or a session has the
/// terminal, and then it is meant for them.
pub fn end_signals_on_screen() -> io::Result<Arc<AtomicBool>> {
    let is_ending = Arc::new(AtomicBool::new(false));
    for signal in [SIGTERM, SIGHUP] {
        signal_hook::flag::register(signal, Arc::clone(&is_ending))?;
    }
    signal_hook::flag::register(SIGINT, Arc::default())?;
    Ok(is_ending)
}

/// Stops this program until the shell goes on with it, together with the demo that may have
/// started it. Without a shell, as in a tmux popup, the system ignores it.
pub fn suspend() -> crate::error::Result<()> {
    Ok(kill_process_group(getpgrp(), Signal::TSTP).map_err(io::Error::from)?)
}

/// Finds a program on `PATH`.
pub fn find_program(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

/// Like [`Command::output`], but stops the program after a while.
pub fn output_within(command: &mut Command, limit: Duration) -> io::Result<Output> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()?;
    // Both pipes are emptied while the program runs, or a long answer would block it.
    let stdout = child.stdout.take().map(read_all);
    let stderr = child.stderr.take().map(read_all);
    let Some(status) = wait_until(&mut child, Instant::now() + limit)? else {
        stop(&mut child);
        let name = command.get_program().to_string_lossy();
        let text = format!("`{name}` did not answer within {} seconds", limit.as_secs());
        return Err(io::Error::new(io::ErrorKind::TimedOut, text));
    };
    // A program it started may still hold the pipe, so this wait has an end too.
    let finish = |bytes: Option<Receiver<Vec<u8>>>| {
        bytes.and_then(|bytes| bytes.recv_timeout(GRACE).ok()).unwrap_or_default()
    };
    Ok(Output { status, stdout: finish(stdout), stderr: finish(stderr) })
}

/// Waits for a program to end by itself. Says `None` when it does not.
pub fn wait_until(
    child: &mut Child,
    deadline: Instant,
) -> io::Result<Option<std::process::ExitStatus>> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        thread::sleep(POLL);
    }
}

/// Ends a program and everything it started, and collects it, so no zombie stays behind.
///
/// It needs a process group of its own, see [`CommandExt::process_group`].
pub fn stop(child: &mut Child) {
    let _ = kill_process_group(Pid::from_child(child), Signal::KILL);
    let _ = child.wait();
}

fn read_all(mut pipe: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        let _ = sender.send(bytes);
    });
    receiver
}

/// Whether a process is alive.
pub fn is_running(pid: u32) -> bool {
    i32::try_from(pid)
        .ok()
        .and_then(Pid::from_raw)
        .is_some_and(|pid| test_kill_process(pid).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_hangs_is_stopped() {
        let started = Instant::now();
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 30; true"]);
        let result = output_within(&mut command, Duration::from_millis(50));
        assert_eq!(result.map_err(|error| error.kind()).err(), Some(io::ErrorKind::TimedOut));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_long_answer_arrives_whole() {
        let mut command = Command::new("sh");
        command.args(["-c", "head -c 300000 /dev/zero"]);
        let output = output_within(&mut command, Duration::from_secs(10)).expect("output");
        assert_eq!(output.stdout.len(), 300_000);
    }

    #[test]
    fn a_running_process_is_seen() {
        assert!(is_running(std::process::id()));
        assert!(!is_running(0));
        assert!(!is_running(u32::MAX));
    }
}
