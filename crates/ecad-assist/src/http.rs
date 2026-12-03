//! A minimal HTTP/1.1 client for the local provider: one request per connection to an approved
//! loopback [`Endpoint`], no name resolution, no TLS, no proxies, no cookies, **no redirects**
//! (a 3xx is an error), bounded headers and body, a connection timeout, an idle timeout per read,
//! an overall deadline and cancellation that closes the socket. Bodies are streamed to the caller
//! as they arrive (chunked or sized), so a streaming answer can be shown and stopped.
//!
//! It is small on purpose: AI1 talks to one local service, and every byte that can leave the
//! process is decided here.

use crate::endpoint::Endpoint;
use crate::error::{AssistError, Result};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Bounds of one exchange.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub connect: Duration,
    /// The longest wait for the next bytes (a model may think before its first token).
    pub idle: Duration,
    pub max_header: usize,
    pub max_body: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            connect: Duration::from_secs(3),
            idle: Duration::from_secs(120),
            max_header: 16 << 10,
            max_body: 8 << 20,
        }
    }
}

/// Stops an exchange from another thread: sets the flag and shuts the socket down, which wakes a
/// blocked read at once.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<Inner>);

#[derive(Debug, Default)]
struct Inner {
    flag: AtomicBool,
    stream: Mutex<Option<TcpStream>>,
}

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }

    pub fn cancel(&self) {
        self.0.flag.store(true, Ordering::SeqCst);
        let mut slot = self.0.stream.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = slot.take() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.flag.load(Ordering::SeqCst)
    }

    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() { Err(AssistError::Cancelled) } else { Ok(()) }
    }

    fn attach(&self, s: &TcpStream) -> Result<()> {
        let clone = s.try_clone().map_err(|e| AssistError::Disconnected(e.to_string()))?;
        *self.0.stream.lock().unwrap_or_else(|e| e.into_inner()) = Some(clone);
        // Cancelled before the socket was registered: don't start.
        if self.is_cancelled() {
            let _ = s.shutdown(Shutdown::Both);
            return Err(AssistError::Cancelled);
        }
        Ok(())
    }

    fn detach(&self) {
        self.0.stream.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

struct Conn<'a> {
    stream: TcpStream,
    buf: Vec<u8>,
    pos: usize,
    deadline: Instant,
    idle: Duration,
    cancel: &'a Cancel,
    endpoint: String,
}

impl Conn<'_> {
    fn fill(&mut self) -> Result<bool> {
        self.cancel.check()?;
        let now = Instant::now();
        if now >= self.deadline {
            return Err(AssistError::Timeout("the answer took too long".into()));
        }
        let wait = self.idle.min(self.deadline - now).max(Duration::from_millis(1));
        self.stream.set_read_timeout(Some(wait)).map_err(|e| AssistError::Disconnected(e.to_string()))?;
        if self.pos > 0 {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
        let mut chunk = [0u8; 8192];
        match self.stream.read(&mut chunk) {
            Ok(0) => {
                self.cancel.check()?;
                Ok(false)
            }
            Ok(n) => {
                self.buf.extend_from_slice(&chunk[..n]);
                Ok(true)
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                self.cancel.check()?;
                Err(AssistError::Timeout(format!("{} sent nothing for {} s", self.endpoint, wait.as_secs())))
            }
            Err(e) => {
                self.cancel.check()?;
                Err(AssistError::Disconnected(e.to_string()))
            }
        }
    }

    fn available(&self) -> &[u8] {
        &self.buf[self.pos..]
    }

    /// One CRLF-terminated line (without it), at most `max` bytes.
    fn line(&mut self, max: usize) -> Result<String> {
        loop {
            if let Some(i) = self.available().windows(2).position(|w| w == b"\r\n") {
                let line = String::from_utf8_lossy(&self.available()[..i]).into_owned();
                self.pos += i + 2;
                return Ok(line);
            }
            if self.available().len() > max {
                return Err(AssistError::Limit("a response line is too long".into()));
            }
            if !self.fill()? {
                return Err(AssistError::Disconnected("the response ended early".into()));
            }
        }
    }

    /// Exactly `n` bytes, streamed to `sink`.
    fn exact(&mut self, mut n: usize, sink: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
        while n > 0 {
            if self.available().is_empty() && !self.fill()? {
                return Err(AssistError::Disconnected("the response ended early".into()));
            }
            let take = n.min(self.available().len());
            let start = self.pos;
            self.pos += take;
            n -= take;
            sink(&self.buf[start..start + take])?;
        }
        Ok(())
    }
}

/// Send one request and stream a successful (2xx) body to `sink`. Redirects and HTTP errors are
/// returned as errors (the error body's `error` field, if any, as the message).
#[allow(clippy::too_many_arguments)]
pub fn send(
    endpoint: &Endpoint,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    limits: &Limits,
    deadline: Instant,
    cancel: &Cancel,
    sink: &mut dyn FnMut(&[u8]) -> Result<()>,
) -> Result<u16> {
    cancel.check()?;
    let unavailable = |reason: String| AssistError::Unavailable { endpoint: endpoint.to_string(), reason };
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(AssistError::Timeout(format!("connecting to {endpoint}")));
    }
    let connect = limits.connect.min(remaining).max(Duration::from_millis(1));
    let stream = TcpStream::connect_timeout(&endpoint.addr(), connect).map_err(|e| match e.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => {
            AssistError::Timeout(format!("connecting to {endpoint}"))
        }
        _ => unavailable(e.to_string()),
    })?;
    cancel.attach(&stream)?;
    let result = exchange(stream, endpoint, method, path, body, limits, deadline, cancel, sink);
    cancel.detach();
    result
}

#[allow(clippy::too_many_arguments)]
fn exchange(
    mut stream: TcpStream,
    endpoint: &Endpoint,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    limits: &Limits,
    deadline: Instant,
    cancel: &Cancel,
    sink: &mut dyn FnMut(&[u8]) -> Result<()>,
) -> Result<u16> {
    let _ = stream.set_nodelay(true);
    let body = body.unwrap_or_default();
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\nUser-Agent: electric-studio-assistant\r\nAccept: application/json, application/x-ndjson\r\nAccept-Encoding: identity\r\nConnection: close\r\n",
        endpoint.host_header()
    );
    if !body.is_empty() || method == "POST" {
        head.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    for mut bytes in [head.as_bytes(), body] {
        while !bytes.is_empty() {
            cancel.check()?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(AssistError::Timeout(format!("sending request to {endpoint}")));
            }
            stream
                .set_write_timeout(Some(limits.idle.min(remaining)))
                .map_err(|e| AssistError::Disconnected(e.to_string()))?;
            match stream.write(bytes) {
                Ok(0) => return Err(AssistError::Disconnected(format!("writing to {endpoint}"))),
                Ok(n) => bytes = &bytes[n..],
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    cancel.check()?;
                    return Err(match e.kind() {
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => {
                            AssistError::Timeout(format!("sending request to {endpoint}"))
                        }
                        _ => AssistError::Disconnected(e.to_string()),
                    });
                }
            }
        }
    }
    let mut c =
        Conn { stream, buf: Vec::new(), pos: 0, deadline, idle: limits.idle, cancel, endpoint: endpoint.to_string() };

    // Status line and headers.
    let mut header_bytes = 0usize;
    let status_line = c.line(limits.max_header)?;
    header_bytes += status_line.len();
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or_default();
    let status: u16 = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| {
        AssistError::Malformed(format!("status line `{}`", status_line.chars().take(80).collect::<String>()))
    })?;
    if !version.starts_with("HTTP/1.") {
        return Err(AssistError::Malformed("not an HTTP/1 response".into()));
    }
    let mut chunked = false;
    let mut length: Option<usize> = None;
    loop {
        let line = c.line(limits.max_header)?;
        header_bytes += line.len() + 2;
        if header_bytes > limits.max_header {
            return Err(AssistError::Limit("response headers too large".into()));
        }
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
            if name == "transfer-encoding" {
                chunked = value.to_ascii_lowercase().contains("chunked");
            } else if name == "content-length" {
                length = Some(value.parse().map_err(|_| AssistError::Malformed("content-length".into()))?);
            }
        }
    }
    if (300..400).contains(&status) {
        return Err(AssistError::Redirect { status });
    }
    let ok = (200..300).contains(&status);
    // An error body is collected (small) for its message; a successful one streamed.
    let mut error_body = Vec::new();
    let mut total = 0usize;
    let max = if ok { limits.max_body } else { 64 << 10 };
    let mut forward = |bytes: &[u8]| -> Result<()> {
        total += bytes.len();
        if total > max {
            return Err(AssistError::Limit(format!("the response is larger than {} bytes", max)));
        }
        if ok {
            sink(bytes)
        } else {
            error_body.extend_from_slice(bytes);
            Ok(())
        }
    };
    if chunked {
        loop {
            let size_line = c.line(1024)?;
            let hex = size_line.split(';').next().unwrap_or_default().trim();
            let size = usize::from_str_radix(hex, 16).map_err(|_| AssistError::Malformed("chunk size".into()))?;
            if size == 0 {
                // Trailers, then the blank line (tolerate a close instead).
                while let Ok(t) = c.line(limits.max_header) {
                    if t.is_empty() {
                        break;
                    }
                }
                break;
            }
            if size > max {
                return Err(AssistError::Limit(format!("the response is larger than {max} bytes")));
            }
            c.exact(size, &mut forward)?;
            if !c.line(16)?.is_empty() {
                return Err(AssistError::Malformed("chunk terminator".into()));
            }
        }
    } else if let Some(n) = length {
        if n > max {
            return Err(AssistError::Limit(format!("the response is larger than {max} bytes")));
        }
        c.exact(n, &mut forward)?;
    } else {
        // Until the server closes the connection.
        loop {
            if !c.available().is_empty() {
                let start = c.pos;
                c.pos = c.buf.len();
                let bytes = c.buf[start..].to_vec();
                forward(&bytes)?;
            }
            if !c.fill()? {
                break;
            }
        }
    }
    if !ok {
        let message = serde_json::from_slice::<serde_json::Value>(&error_body)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_owned))
            .unwrap_or_else(|| String::from_utf8_lossy(&error_body).chars().take(300).collect());
        return Err(AssistError::Http { status, message });
    }
    Ok(status)
}

/// Splits a streamed body into lines (NDJSON), each at most `max` bytes.
#[derive(Debug, Default)]
pub struct Lines {
    pending: Vec<u8>,
    max: usize,
}

impl Lines {
    pub fn new(max: usize) -> Lines {
        Lines { pending: Vec::new(), max }
    }

    /// Feed bytes; complete lines are passed to `each`.
    pub fn feed(&mut self, bytes: &[u8], each: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
        self.pending.extend_from_slice(bytes);
        while let Some(i) = self.pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=i).collect();
            let line = line.strip_suffix(b"\n").unwrap_or(&line);
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if !line.is_empty() {
                each(line)?;
            }
        }
        if self.pending.len() > self.max {
            return Err(AssistError::Limit(format!("a streamed line is longer than {} bytes", self.max)));
        }
        Ok(())
    }

    /// The last line, if the stream ended without a newline.
    pub fn finish(&mut self, each: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
        let rest = std::mem::take(&mut self.pending);
        let rest = rest.trim_ascii();
        if !rest.is_empty() {
            each(rest)?;
        }
        Ok(())
    }
}
