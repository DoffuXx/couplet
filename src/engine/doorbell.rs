//! A doorbell for other apps: a local address that starts a check when somebody calls it.
//!
//! The call carries no data that is used, so only its first line is read. What happened
//! is read through the connector afterwards. A forged call can at most start a check a
//! little early.

use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::config::WebhookConfig;
use crate::error::{Error, Result};

/// How long a caller may take. `ClickUp` gives up after seven seconds.
const PATIENCE: Duration = Duration::from_secs(3);

/// Callers that are served at once. More are turned away.
const MAX_CALLERS: usize = 16;

/// The start of a request that is read. The first line has to fit.
const MAX_BYTES: usize = 8 * 1024;

/// An open address. Dropping it closes the address, so the next one can take it.
#[derive(Debug)]
pub(super) struct Doorbell {
    rings: Receiver<()>,
    address: SocketAddr,
    is_closed: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}

impl Doorbell {
    /// Whether somebody rang since the last look.
    pub fn has_rung(&self) -> bool {
        self.rings.try_iter().count() > 0
    }
}

impl Drop for Doorbell {
    fn drop(&mut self) {
        self.is_closed.store(true, Ordering::Relaxed);
        // The listener waits for a caller, so this is one. Without it, the thread stays, and
        // waiting for it would take forever.
        if TcpStream::connect_timeout(&self.address, PATIENCE).is_ok()
            && let Some(listener) = self.listener.take()
        {
            let _ = listener.join();
        }
    }
}

/// Opens the address.
pub(super) fn open(config: &WebhookConfig) -> Result<Doorbell> {
    let listener = TcpListener::bind(&config.listen)
        .map_err(|error| Error::other(format!("webhook.listen {}: {error}", config.listen)))?;
    let address = listener.local_addr()?;
    let secret: Arc<str> = config.secret.as_str().into();
    let (sender, rings) = mpsc::channel();
    let is_closed = Arc::new(AtomicBool::new(false));
    let should_stop = Arc::clone(&is_closed);
    let listener = thread::spawn(move || {
        for caller in listener.incoming().flatten() {
            if should_stop.load(Ordering::Relaxed) {
                return;
            }
            // Every thread holds one copy of the secret, so the copies count the callers.
            if Arc::strong_count(&secret) > MAX_CALLERS {
                continue;
            }
            let (secret, sender) = (Arc::clone(&secret), sender.clone());
            thread::spawn(move || answer(caller, &secret, &sender));
        }
    });
    Ok(Doorbell { rings, address, is_closed, listener: Some(listener) })
}

fn answer(mut caller: TcpStream, secret: &str, rings: &Sender<()>) -> io::Result<()> {
    caller.set_read_timeout(Some(PATIENCE))?;
    caller.set_write_timeout(Some(PATIENCE))?;
    let mut buffer = [0; MAX_BYTES];
    let mut length = 0;
    let deadline = Instant::now() + PATIENCE;
    while length < buffer.len() && !buffer[..length].contains(&b'\n') {
        // The limit is for the whole line, or a slow caller could stay forever.
        if Instant::now() > deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match caller.read(&mut buffer[length..])? {
            0 => break,
            count => length += count,
        }
    }
    let line = buffer[..length].split(|byte| *byte == b'\n').next().unwrap_or_default();
    let status = if is_ring(line, secret) {
        let _ = rings.send(());
        "202 Accepted"
    } else {
        "404 Not Found"
    };
    write!(caller, "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
    caller.shutdown(Shutdown::Write)?;
    // Closing with unread data would cut the answer off, so a little more is taken in.
    let _ = caller.read(&mut buffer);
    Ok(())
}

/// Whether a first line is `POST /<secret>`, with anything after a `?`.
fn is_ring(line: &[u8], secret: &str) -> bool {
    let mut words = line.split(|byte| *byte == b' ');
    let (method, target) = (words.next(), words.next().unwrap_or_default());
    let path = target.split(|byte| *byte == b'?').next().unwrap_or_default();
    method == Some(b"POST") && path.strip_prefix(b"/").is_some_and(|path| is_same(path, secret))
}

/// Compares without stopping at the first difference, so timing gives nothing away.
fn is_same(path: &[u8], secret: &str) -> bool {
    path.len() == secret.len()
        && path.iter().zip(secret.bytes()).fold(0, |differences, (a, b)| differences | (a ^ b)) == 0
}

#[cfg(test)]
mod tests {
    use jiff::SignedDuration;

    use super::*;

    const SECRET: &str = "s3cret";

    fn config() -> WebhookConfig {
        let free = TcpListener::bind("127.0.0.1:0").and_then(|it| it.local_addr()).expect("port");
        let listen = free.to_string();
        let min_gap = SignedDuration::ZERO;
        WebhookConfig { listen, secret: SECRET.into(), min_gap }
    }

    fn start() -> (String, Doorbell) {
        let config = config();
        let doorbell = open(&config).expect("open");
        (config.listen, doorbell)
    }

    fn call(address: &str, line: &str, length: u64) -> String {
        let mut stream = TcpStream::connect(address).expect("connect");
        write!(stream, "{line} HTTP/1.1\r\nHost: x\r\nContent-Length: {length}\r\n\r\n{{}}")
            .expect("write");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("read");
        answer.lines().next().unwrap_or_default().to_owned()
    }

    #[test]
    fn only_the_secret_rings() {
        let (address, bell) = start();
        assert!(call(&address, "POST /wrong1", 2).contains("404"));
        assert!(call(&address, "GET /s3cret", 2).contains("404"));
        assert!(bell.rings.recv_timeout(Duration::from_millis(50)).is_err());
        assert!(call(&address, "POST /s3cret?challenge=1", 2).contains("202"));
        assert!(bell.rings.recv_timeout(Duration::from_secs(2)).is_ok());
    }

    #[test]
    fn new_settings_take_over_the_address() {
        let config = config();
        for _ in 0..3 {
            let bell = open(&config).expect("the address is free again");
            assert!(call(&config.listen, "POST /s3cret", 2).contains("202"));
            assert!(bell.rings.recv_timeout(Duration::from_secs(2)).is_ok());
        }
    }

    #[test]
    fn a_strange_caller_does_not_stop_the_others() {
        let (address, bell) = start();
        let _silent = TcpStream::connect(&address).expect("connect");
        assert!(call(&address, "POST /x", 99_999_999_999).contains("404"));
        assert!(call(&address, "POST /s3cret", 2).contains("202"));
        assert!(bell.rings.recv_timeout(Duration::from_secs(2)).is_ok());
    }
}
