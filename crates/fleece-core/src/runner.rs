//! What the Run button does for a file, and running commands with their output captured.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

pub const WEB: &[&str] = &["html", "htm", "css", "js", "mjs", "svg"];

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// Run a command in the output panel.
    Command,
    /// Open the live preview; `page` is relative to the project.
    Preview,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    /// Shown in the Run menu.
    pub label: String,
    pub kind: Kind,
    pub command: String,
    pub cwd: String,
    pub page: String,
}

impl Action {
    pub fn command(label: impl Into<String>, command: impl Into<String>, cwd: &Path) -> Self {
        Self { label: label.into(), kind: Kind::Command, command: command.into(), cwd: cwd.to_string_lossy().into(), page: String::new() }
    }

    fn preview(page: String) -> Self {
        Self { label: "Live preview".into(), kind: Kind::Preview, command: String::new(), cwd: String::new(), page }
    }
}

/// Quotes a word for the system shell.
pub fn quote(s: &str) -> String {
    if cfg!(windows) {
        if s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./\\:".contains(c)) { s.to_string() } else { format!("\"{}\"", s.replace('"', "\"\"")) }
    } else if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

/// Whether a program is on the PATH.
pub fn which(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else { return false };
    let exts: Vec<String> = if cfg!(windows) { vec![".exe".into(), ".cmd".into(), ".bat".into()] } else { vec![String::new()] };
    std::env::split_paths(&path).any(|dir| exts.iter().any(|e| dir.join(format!("{name}{e}")).is_file()))
}

fn python() -> &'static str {
    if cfg!(windows) && !which("python3") { "python" } else { "python3" }
}

fn npm_scripts(folder: &Path) -> Vec<String> {
    let Ok(bytes) = std::fs::read(folder.join("package.json")) else { return vec![] };
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
    v.get("scripts").and_then(|s| s.as_object()).map(|o| o.keys().cloned().collect()).unwrap_or_default()
}

/// The nearest folder from `start` up to `root` that contains `name`.
fn find_up(start: &Path, root: &Path, name: &str) -> Option<PathBuf> {
    let mut folder = start.to_path_buf();
    loop {
        if !folder.starts_with(root) {
            return None;
        }
        if folder.join(name).exists() {
            return Some(folder);
        }
        if folder == root || !folder.pop() {
            return None;
        }
    }
}

fn rel(path: &Path, root: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).to_string_lossy().into()
}

/// The ways to run `path` (or the project when no file is open). The first is the default.
pub fn detect(project: &Path, path: Option<&Path>) -> Vec<Action> {
    let mut actions = Vec::new();
    let folder = path.and_then(Path::parent).unwrap_or(project).to_path_buf();
    let ext = path.and_then(Path::extension).map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let name = path.and_then(Path::file_name).map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let q = quote(&name);

    if WEB.contains(&ext.as_str()) {
        let page = if ext == "html" || ext == "htm" {
            path.map(Path::to_path_buf)
        } else {
            [folder.join("index.html"), project.join("index.html")].into_iter().find(|p| p.exists())
        };
        if let Some(page) = page {
            actions.push(Action::preview(rel(&page, project)));
        }
    }
    match ext.as_str() {
        "py" => actions.push(Action::command(format!("{} {name}", python()), format!("{} -u {q}", python()), &folder)),
        "js" | "mjs" | "cjs" if which("node") => actions.push(Action::command(format!("node {name}"), format!("node {q}"), &folder)),
        "ts" if which("npx") => actions.push(Action::command(format!("npx tsx {name}"), format!("npx tsx {q}"), &folder)),
        "sh" => actions.push(Action::command(format!("bash {name}"), format!("bash {q}"), &folder)),
        "ps1" if cfg!(windows) => actions.push(Action::command(format!("powershell {name}"), format!("powershell -ExecutionPolicy Bypass -File {q}"), &folder)),
        "rb" => actions.push(Action::command(format!("ruby {name}"), format!("ruby {q}"), &folder)),
        "php" => actions.push(Action::command(format!("php {name}"), format!("php {q}"), &folder)),
        "go" => actions.push(Action::command(format!("go run {name}"), format!("go run {q}"), &folder)),
        "c" | "cpp" | "cc" => {
            let compiler = if ext == "c" { "gcc" } else { "g++" };
            let stem = Path::new(&name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let (out, run) = if cfg!(windows) { (format!("{stem}.exe"), format!(".\\{stem}.exe")) } else { (stem.clone(), format!("./{}", quote(&stem))) };
            actions.push(Action::command(format!("Compile and run {name}"), format!("{compiler} {q} -o {} && {run}", quote(&out)), &folder));
        }
        _ => {}
    }

    let start = if path.is_some() { folder.clone() } else { project.to_path_buf() };
    if let Some(node) = find_up(&start, project, "package.json") {
        let mut scripts = npm_scripts(&node);
        scripts.sort_by_key(|s| (!["dev", "start", "test"].contains(&s.as_str()), s.clone()));
        for s in scripts {
            actions.push(Action::command(format!("npm run {s}"), format!("npm run {}", quote(&s)), &node));
        }
    }
    if let Some(cargo) = find_up(&start, project, "Cargo.toml") {
        actions.push(Action::command("cargo run", "cargo run", &cargo));
        actions.push(Action::command("cargo test", "cargo test", &cargo));
    }
    if let Some(make) = find_up(&start, project, "Makefile") {
        actions.push(Action::command("make", "make", &make));
    }
    if !WEB.contains(&ext.as_str()) && project.join("index.html").exists() && actions.is_empty() {
        actions.push(Action::preview("index.html".into()));
    }
    if ext == "py" && (find_up(&start, project, "pytest.ini").is_some() || find_up(&start, project, "conftest.py").is_some()) {
        actions.push(Action::command("pytest", format!("{} -m pytest", python()), project));
    }
    actions
}

// ---- running commands ----------------------------------------------------------------------

/// A command running in the output panel. Its output (stdout and stderr together) collects
/// in `output`; escape codes for colors are dropped.
pub struct Job {
    child: Child,
    pub output: Arc<Mutex<String>>,
    pub command: String,
    pub cwd: String,
    stdin: Option<std::process::ChildStdin>,
}

impl Job {
    pub fn start(command: &str, cwd: &str, env: &[(&str, &str)], output: Arc<Mutex<String>>) -> std::io::Result<Self> {
        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.arg("/C").arg(command);
            c
        } else {
            let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into());
            let mut c = Command::new(shell);
            c.arg("-c").arg(command);
            c
        };
        cmd.current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        cmd.env("PYTHONUNBUFFERED", "1").env("FORCE_COLOR", "0").env("NO_COLOR", "1");
        for (k, v) in env {
            cmd.env(k, v);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // no console window
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0); // so Stop ends the whole command, children too
        }
        let mut child = cmd.spawn()?;
        for pipe in [child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>), child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)].into_iter().flatten() {
            let out = output.clone();
            std::thread::spawn(move || pump(pipe, out));
        }
        let stdin = child.stdin.take();
        Ok(Self { child, output, command: command.into(), cwd: cwd.into(), stdin })
    }

    /// None while running, then the exit code (-1 when killed).
    pub fn poll(&mut self) -> Option<i32> {
        match self.child.try_wait() {
            Ok(Some(status)) => Some(status.code().unwrap_or(-1)),
            Ok(None) => None,
            Err(_) => Some(-1),
        }
    }

    /// Sends a line to the program, as if typed.
    pub fn send(&mut self, line: &str) {
        if let Some(stdin) = &mut self.stdin {
            let _ = writeln!(stdin, "{line}");
            let _ = stdin.flush();
        }
    }

    /// For commands nobody can type into: a program that waits for typing ends instead.
    pub fn close_input(&mut self) {
        self.stdin = None;
    }

    pub fn stop(&mut self) {
        #[cfg(unix)]
        {
            // The negative id signals the whole process group.
            let _ = Command::new("kill").arg("-TERM").arg(format!("-{}", self.child.id())).status();
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = Command::new("taskkill").args(["/T", "/F", "/PID", &self.child.id().to_string()]).creation_flags(0x0800_0000).status();
        }
        let _ = self.child.kill();
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if self.poll().is_none() {
            self.stop();
        }
    }
}

/// The most output the panel keeps (older text is dropped).
const KEEP: usize = 400_000;

fn pump(mut pipe: Box<dyn Read + Send>, out: Arc<Mutex<String>>) {
    let mut buf = [0u8; 8192];
    let mut pending: Vec<u8> = Vec::new();
    loop {
        let n = match pipe.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        pending.extend_from_slice(&buf[..n]);
        // Only whole UTF-8 characters.
        let cut = match std::str::from_utf8(&pending) {
            Ok(_) => pending.len(),
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            Err(_) => pending.len(),
        };
        let chunk: Vec<u8> = pending.drain(..cut).collect();
        let text = strip_ansi(&String::from_utf8_lossy(&chunk));
        let mut o = out.lock().unwrap();
        o.push_str(&text);
        if o.len() > KEEP {
            let mut at = o.len() - KEEP * 3 / 4;
            while !o.is_char_boundary(at) {
                at += 1;
            }
            o.replace_range(..at, "");
        }
    }
}

/// Drops terminal escape codes (colors, cursor moves) and carriage returns before newlines.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => {
                if chars.peek() == Some(&'[') {
                    chars.next();
                    while let Some(&n) = chars.peek() {
                        chars.next();
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                } else if chars.peek() == Some(&']') {
                    while let Some(n) = chars.next() {
                        if n == '\x07' {
                            break;
                        }
                    }
                } else {
                    chars.next();
                }
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("fleece-run-{}", crate::new_id()));
        std::fs::create_dir_all(d.join("src")).unwrap();
        d
    }

    #[test]
    fn detects() {
        let p = tmp();
        std::fs::write(p.join("src/main.py"), "print(1)").unwrap();
        std::fs::write(p.join("index.html"), "<p>hi").unwrap();
        std::fs::write(p.join("package.json"), r#"{"scripts": {"build": "x", "dev": "y"}}"#).unwrap();
        let a = detect(&p, Some(&p.join("src/main.py")));
        assert_eq!(a[0].label, format!("{} main.py", python()));
        assert_eq!(a[0].cwd, p.join("src").to_string_lossy());
        assert_eq!(a[1].label, "npm run dev");
        let css = detect(&p, Some(&p.join("src/style.css")));
        assert_eq!(css[0].kind, Kind::Preview);
        assert_eq!(css[0].page, "index.html");
        let _ = std::fs::remove_dir_all(p);
    }

    #[test]
    fn quoting_and_ansi() {
        if !cfg!(windows) {
            assert_eq!(quote("my file.py"), "'my file.py'");
            assert_eq!(quote("a.py"), "a.py");
        }
        assert_eq!(strip_ansi("\x1b[31mred\x1b[0m\r\n"), "red\n");
    }

    #[cfg(unix)]
    #[test]
    fn runs() {
        let out = Arc::new(Mutex::new(String::new()));
        let mut job = Job::start("echo hello; echo oops >&2", "/", &[], out.clone()).unwrap();
        let mut code = None;
        for _ in 0..50 {
            code = job.poll();
            if code.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(code, Some(0));
        let text = out.lock().unwrap().clone();
        assert!(text.contains("hello") && text.contains("oops"));
    }
}
