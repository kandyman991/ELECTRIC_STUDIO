//! The provider endpoint: plain http on a loopback address only (AI1). Parsed without any name
//! resolution, so no lookup or connection can leave this computer: `localhost` means 127.0.0.1,
//! every other host must be a loopback IP literal.

use crate::error::{AssistError, Result};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

/// Ollama's default address.
pub const DEFAULT: &str = "http://127.0.0.1:11434";

/// An approved local endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    addr: SocketAddr,
    /// As the person wrote it, normalised (`http://127.0.0.1:11434`).
    text: String,
}

impl Endpoint {
    /// Parse `http://host:port` where host is `localhost`, a loopback IPv4 literal or `[::1]`.
    /// Anything else — another scheme, a name, a remote or unspecified address, credentials, a
    /// path, a query — is refused.
    pub fn parse(input: &str) -> Result<Endpoint> {
        let refuse = || AssistError::Endpoint(input.chars().take(200).collect());
        let s = input.trim();
        let rest = s.strip_prefix("http://").ok_or_else(refuse)?;
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        if rest.is_empty() || rest.contains(['/', '?', '#', '@', '\\', ' ', '%']) {
            return Err(refuse());
        }
        let (host, port) = if let Some(v6) = rest.strip_prefix('[') {
            let (h, p) = v6.split_once(']').ok_or_else(refuse)?;
            (h, p.strip_prefix(':'))
        } else {
            match rest.rsplit_once(':') {
                Some((h, p)) => (h, Some(p)),
                None => (rest, None),
            }
        };
        let port: u16 = match port {
            None => 11434,
            Some(p) => p.parse().ok().filter(|p| *p != 0).ok_or_else(refuse)?,
        };
        let ip: IpAddr = if host.eq_ignore_ascii_case("localhost") {
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        } else {
            host.parse().map_err(|_| refuse())?
        };
        if !ip.is_loopback() {
            return Err(refuse());
        }
        let shown = match ip {
            IpAddr::V4(v4) => format!("http://{v4}:{port}"),
            IpAddr::V6(v6) => format!("http://[{v6}]:{port}"),
        };
        Ok(Endpoint { addr: SocketAddr::new(ip, port), text: shown })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The `Host` header value.
    pub fn host_header(&self) -> String {
        match self.addr.ip() {
            IpAddr::V4(v4) => format!("{v4}:{}", self.addr.port()),
            IpAddr::V6(v6) => format!("[{v6}]:{}", self.addr.port()),
        }
    }
}

impl std::fmt::Display for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_http_on_loopback_is_accepted() {
        for ok in [
            "http://127.0.0.1:11434",
            "http://localhost:11434/",
            "http://[::1]:8080",
            "http://127.0.0.2:1",
            "http://LOCALHOST",
        ] {
            assert!(Endpoint::parse(ok).is_ok(), "{ok}");
        }
        assert_eq!(Endpoint::parse("http://localhost").unwrap().to_string(), "http://127.0.0.1:11434");
        for bad in [
            "https://127.0.0.1:11434",
            "http://10.0.0.5:11434",
            "http://0.0.0.0:11434",
            "http://example.com:11434",
            "http://ollama.local:11434",
            "http://user@127.0.0.1:11434",
            "http://127.0.0.1:11434/api",
            "http://127.0.0.1:11434?x=1",
            "http://127.0.0.1:0",
            "http://127.0.0.1:99999",
            "http://[2001:db8::1]:11434",
            "file:///etc/passwd",
            "ftp://127.0.0.1",
            "http://127.0.0.1%2f@evil.com",
            "",
        ] {
            assert!(matches!(Endpoint::parse(bad), Err(AssistError::Endpoint(_))), "{bad}");
        }
    }
}
