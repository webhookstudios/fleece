//! Updates Ollama, always with its makers' own installer from ollama.com.
//!
//! Linux: the official install script, run as administrator after the system asks for the
//! password. Windows and Mac: the official installer is downloaded first, then opened, so a lost
//! connection can't leave the computer without Ollama.

use std::sync::atomic::AtomicBool;

pub const PAGE: &str = "https://ollama.com/download";

/// How Ollama can be updated here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Fleece runs the official script (Linux).
    Script,
    /// Fleece downloads the official installer and opens it (Windows, Mac).
    Installer,
    /// It was installed some other way (a package, a container): only the web page can help.
    Page,
}

pub fn way() -> Way {
    if cfg!(any(windows, target_os = "macos")) {
        return Way::Installer;
    }
    // The official script writes this file; packages and snaps keep theirs elsewhere.
    let official = std::path::Path::new("/etc/systemd/system/ollama.service").exists();
    if official && on_path("pkexec") { Way::Script } else { Way::Page }
}

pub(crate) fn on_path(tool: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(tool).is_file()))
}

/// The newest released version, such as "0.40.25".
pub fn latest() -> Result<String, String> {
    let v = crate::hub::get("https://api.github.com/repos/ollama/ollama/releases/latest", &[], "GitHub")?;
    v.get("tag_name").and_then(|t| t.as_str()).map(|t| t.trim_start_matches('v').to_string()).ok_or_else(|| "Couldn't find the newest version of Ollama.".into())
}

/// Is version `a` older than `b`? Anything after a "-" (a preview's name) is ignored.
pub fn older(a: &str, b: &str) -> bool {
    let parts = |s: &str| -> Vec<u64> { s.trim_start_matches('v').split('-').next().unwrap_or("").split('.').map(|p| p.parse().unwrap_or(0)).collect() };
    parts(a) < parts(b)
}

/// The version a refused download asked for, from Ollama's message.
pub fn needed(error: &str) -> Option<String> {
    let rest = error.to_lowercase();
    let rest = rest.split("requires ollama version ").nth(1)?;
    Some(rest.split_whitespace().next()?.trim_start_matches('v').to_string())
}

/// Updates Ollama. `on_status` gets a short line whenever something changes. Ok means the
/// installer finished (Linux) or was opened (Windows, Mac).
pub fn update(cancel: &AtomicBool, on_status: impl FnMut(&str)) -> Result<(), String> {
    fleece_net::check()?;
    match way() {
        #[cfg(target_os = "linux")]
        Way::Script => script::run(on_status),
        #[cfg(any(windows, target_os = "macos"))]
        Way::Installer => installer::run(cancel, on_status),
        _ => {
            let _ = (cancel, on_status);
            Err(format!("Update Ollama from {PAGE}."))
        }
    }
}

#[cfg(target_os = "linux")]
mod script {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    pub fn run(mut on_status: impl FnMut(&str)) -> Result<(), String> {
        for tool in ["curl", "zstd"] {
            if !super::on_path(tool) {
                return Err(format!("Ollama's installer needs {tool}. Install {tool} from your software center, then try again."));
            }
        }
        on_status("Getting the installer…");
        let text = crate::hub::get_text("https://ollama.com/install.sh", &[], "ollama.com")?;
        if !text.starts_with("#!/bin/sh") || !text.contains("Ollama") || !text.trim_end().ends_with("main") {
            return Err("ollama.com sent something that isn't the installer. Try again later.".into());
        }
        on_status("Waiting for your password…");
        // The script goes in through a pipe: no file another program could change on the way.
        let mut child = Command::new("pkexec")
            .args(["/bin/sh", "-s"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| "Couldn't ask for administrator rights.".to_string())?;
        let mut input = child.stdin.take().unwrap();
        // Fails when the password window is closed; the exit code says so below.
        let writer = std::thread::spawn(move || {
            let _ = input.write_all(text.as_bytes());
        });
        let mut last = String::new();
        // curl redraws its progress on one line with \r.
        for line in BufReader::new(child.stderr.take().unwrap()).split(b'\r').map_while(Result::ok) {
            for line in line.lines().map_while(Result::ok) {
                let line = line.trim();
                if let Some(s) = line.strip_prefix(">>> ") {
                    on_status(friendly(s));
                } else if let Some(p) = percent(line) {
                    on_status(&format!("Downloading… {p}%"));
                } else if !line.is_empty() {
                    last = line.to_string();
                }
            }
        }
        let _ = writer.join();
        let code = child.wait().map_err(|e| e.to_string())?.code();
        match code {
            Some(0) => Ok(()),
            Some(126) | Some(127) => Err("Ollama wasn't updated: the password window was closed.".into()),
            _ if last.is_empty() => Err("Ollama's installer stopped before it finished. Try again.".into()),
            _ => Err(format!("Ollama's installer stopped before it finished: {last}")),
        }
    }

    fn friendly(s: &str) -> &str {
        if s.starts_with("Downloading") {
            "Downloading…"
        } else if s.contains("systemd service") || s.contains("ollama service") {
            "Starting Ollama…"
        } else {
            "Installing…"
        }
    }

    /// curl's bar: "#####      12.3%".
    fn percent(line: &str) -> Option<u32> {
        let n = line.strip_suffix('%')?.rsplit([' ', '#']).next()?;
        n.parse::<f32>().ok().map(|n| n as u32)
    }

    #[test]
    fn bars() {
        assert_eq!(percent("######                 12.3%"), Some(12));
        assert_eq!(percent("######100.0%"), Some(100));
        assert_eq!(percent("curl: (6) no host"), None);
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod installer {
    use std::io::{Read, Write};
    use std::path::Path;
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering};

    pub fn run(cancel: &AtomicBool, mut on_status: impl FnMut(&str)) -> Result<(), String> {
        let name = if cfg!(windows) { "OllamaSetup.exe" } else { "Ollama.dmg" };
        let dir = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("Fleece");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let (part, file) = (dir.join(format!("{name}.part")), dir.join(name));
        on_status("Downloading…");
        let result = download(&format!("https://ollama.com/download/{name}"), &part, cancel, &mut on_status);
        if let Err(e) = result {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        let _ = std::fs::remove_file(&file);
        std::fs::rename(&part, &file).map_err(|e| e.to_string())?;
        on_status("Opening the installer…");
        open(&file)
    }

    fn download(url: &str, to: &Path, cancel: &AtomicBool, on_status: &mut impl FnMut(&str)) -> Result<(), String> {
        let lost = |_| "The connection to ollama.com was lost.".to_string();
        let resp = fleece_net::agent(None)?.get(url).call().map_err(|_| "Can't reach ollama.com. Check your internet connection.".to_string())?;
        if resp.status().as_u16() >= 400 {
            return Err(format!("ollama.com answered with an error ({}).", resp.status().as_u16()));
        }
        let total: Option<u64> = resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
        let mut from = resp.into_body().into_reader();
        let mut out = std::fs::File::create(to).map_err(|e| e.to_string())?;
        let (mut buf, mut done, mut shown) = (vec![0u8; 1 << 18], 0u64, u64::MAX);
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("The update was cancelled.".into());
            }
            fleece_net::check()?;
            let n = from.read(&mut buf).map_err(lost)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            done += n as u64;
            if let Some(percent) = total.filter(|t| *t > 0).map(|t| done * 100 / t)
                && percent != shown
            {
                shown = percent;
                on_status(&format!("Downloading… {percent}%"));
            }
        }
        if total.is_some_and(|t| t != done) {
            return Err("The connection to ollama.com was lost.".into());
        }
        Ok(())
    }

    /// Windows: only an installer signed by Ollama is opened.
    #[cfg(windows)]
    fn open(file: &Path) -> Result<(), String> {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let out = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", "$s = Get-AuthenticodeSignature -LiteralPath $env:FLEECE_FILE; \"$($s.Status)|$($s.SignerCertificate.Subject)\""])
            .env("FLEECE_FILE", file)
            .creation_flags(NO_WINDOW)
            .output()
            .map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        if !text.trim().starts_with("Valid|") || !text.contains("Ollama") {
            let _ = std::fs::remove_file(file);
            return Err("The downloaded installer isn't signed by Ollama, so Fleece didn't open it.".into());
        }
        Command::new(file).spawn().map(|_| ()).map_err(|e| e.to_string())
    }

    /// Mac: the system checks the app itself when it is first opened.
    #[cfg(target_os = "macos")]
    fn open(file: &Path) -> Result<(), String> {
        Command::new("open").arg(file).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(older("0.40.15", "0.40.21"));
        assert!(older("0.9.0", "0.40.1"));
        assert!(!older("0.40.25", "v0.40.25"));
        assert!(!older("0.41.0-rc1", "0.40.25"));
        assert_eq!(needed("model requires ollama version v0.40.21 or newer (current version is v0.40.15)").as_deref(), Some("0.40.21"));
        assert_eq!(needed("file does not exist"), None);
    }
}
