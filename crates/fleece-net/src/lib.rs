//! Fleece's one way online. Everything that reaches the internet asks [`check`] first, so
//! Offline mode covers all of it. Ollama on this computer isn't the internet.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static OFFLINE: AtomicBool = AtomicBool::new(false);

pub const NOTE: &str = "Offline mode is on. Turn it off to do this.";

pub fn set_offline(on: bool) {
    OFFLINE.store(on, Ordering::SeqCst);
}

pub fn offline() -> bool {
    OFFLINE.load(Ordering::SeqCst)
}

/// Fails while Offline mode is on.
pub fn check() -> Result<(), String> {
    if offline() { Err(NOTE.into()) } else { Ok(()) }
}

/// Is this address on this computer?
pub fn is_here(host: &str) -> bool {
    let host = host.split("://").last().unwrap_or("");
    let host = host.split('/').next().unwrap_or("").to_lowercase();
    if host.contains('@') {
        return false;
    }
    let name = if host.starts_with('[') { host.split(']').next().unwrap_or("").trim_start_matches('[') } else { host.split(':').next().unwrap_or("") };
    name == "localhost" || name.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

/// An agent for secure connections, or why there is none. `limit` is the longest a whole
/// request may take; without one, only silence ends it.
pub fn agent(limit: Option<Duration>) -> Result<ureq::Agent, String> {
    check()?;
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    Ok(ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_global(limit)
        .http_status_as_error(false)
        .user_agent("Fleece")
        .build()
        .new_agent())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_closes_the_door() {
        set_offline(true);
        assert!(agent(None).is_err());
        set_offline(false);
        assert!(agent(None).is_ok());
    }

    #[test]
    fn knows_this_computer() {
        for h in ["http://127.0.0.1:11434", "localhost:11434", "http://[::1]:11434", "0.0.0.0", "http://LOCALHOST/"] {
            assert!(is_here(h), "{h}");
        }
        for h in ["http://192.168.1.5:11434", "https://ollama.com", "http://localhost.example.com", "http://127.0.0.1.example.com", "http://127.0.0.1@example.com", ""] {
            assert!(!is_here(h), "{h}");
        }
    }
}
