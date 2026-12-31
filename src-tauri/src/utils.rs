use crate::models::{DeployLogEvent, DeployStepEvent};
use chrono::Local;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone)]
pub struct CmdOutput {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl CmdOutput {
    pub fn success(&self) -> bool {
        self.code == 0
    }

    pub fn combined(&self) -> String {
        match (self.stdout.trim().is_empty(), self.stderr.trim().is_empty()) {
            (false, false) => format!("{}\n{}", self.stdout.trim(), self.stderr.trim()),
            (false, true) => self.stdout.trim().to_string(),
            (true, false) => self.stderr.trim().to_string(),
            (true, true) => String::new(),
        }
    }
}

/// Ensure GUI-launched bundles (especially macOS .app) can resolve Homebrew and standard CLI paths.
pub fn enriched_path() -> String {
    let base = std::env::var("PATH").unwrap_or_default();
    #[cfg(target_os = "macos")]
    {
        let extras = [
            "/opt/homebrew/bin",
            "/opt/homebrew/sbin",
            "/usr/local/bin",
            "/Applications/Tailscale.app/Contents/MacOS",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
        ];
        let mut parts: Vec<String> = extras.iter().map(|s| s.to_string()).collect();
        if !base.is_empty() {
            parts.push(base);
        }
        parts.join(":")
    }
    #[cfg(target_os = "windows")]
    {
        let mut parts = vec![
            r"C:\Program Files\Tailscale".to_string(),
            r"C:\Program Files\Moonlight Game Streaming".to_string(),
            r"C:\Program Files\Apollo".to_string(),
            r"C:\Program Files\Sunshine".to_string(),
        ];
        if !base.is_empty() {
            parts.push(base);
        }
        parts.join(";")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        base
    }
}

pub fn build_tokio_cmd(program: &str, args: &[&str]) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args);
    cmd.env("PATH", enriched_path());
    cmd.stdin(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub async fn run_cmd(program: &str, args: &[&str], timeout_secs: u64) -> Result<CmdOutput, String> {
    let mut cmd = build_tokio_cmd(program, args);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn '{}': {}", program, e))?;

    let output = tokio::time::timeout(Duration::from_secs(timeout_secs), child.wait_with_output())
        .await
        .map_err(|_| format!("Command '{}' timed out after {}s", program, timeout_secs))?
        .map_err(|e| format!("Command '{}' failed: {}", program, e))?;

    Ok(CmdOutput {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
    })
}

pub fn emit_log(app: &AppHandle, level: &str, line: impl Into<String>) {
    let payload = DeployLogEvent {
        level: level.to_string(),
        line: line.into(),
        timestamp: Local::now().format("%H:%M:%S").to_string(),
    };
    let _ = app.emit("deploy-log", payload);
}

pub fn emit_step(app: &AppHandle, step_id: &str, status: &str, message: impl Into<String>) {
    let payload = DeployStepEvent {
        step_id: step_id.to_string(),
        status: status.to_string(),
        message: message.into(),
    };
    let _ = app.emit("deploy-step", payload);
}

pub async fn run_cmd_streaming(
    app: &AppHandle,
    program: &str,
    args: &[&str],
    timeout_secs: u64,
) -> Result<CmdOutput, String> {
    emit_log(app, "cmd", format!("$ {} {}", program, args.join(" ")));
    let mut cmd = build_tokio_cmd(program, args);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn '{}': {}", program, e))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let app_out = app.clone();
    let out_task = tokio::spawn(async move {
        let mut buf = String::new();
        if let Some(out) = stdout {
            let mut reader = BufReader::new(out).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                emit_log(&app_out, "info", &line);
                buf.push_str(&line);
                buf.push('\n');
            }
        }
        buf
    });

    let app_err = app.clone();
    let err_task = tokio::spawn(async move {
        let mut buf = String::new();
        if let Some(err) = stderr {
            let mut reader = BufReader::new(err).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                emit_log(&app_err, "stderr", &line);
                buf.push_str(&line);
                buf.push('\n');
            }
        }
        buf
    });

    let status = tokio::time::timeout(Duration::from_secs(timeout_secs), child.wait())
        .await
        .map_err(|_| {
            let _ = child.start_kill();
            format!("Command '{}' timed out after {}s", program, timeout_secs)
        })?
        .map_err(|e| format!("Failed waiting for '{}': {}", program, e))?;

    let stdout_str = out_task.await.unwrap_or_default();
    let stderr_str = err_task.await.unwrap_or_default();

    Ok(CmdOutput {
        code: status.code().unwrap_or(-1),
        stdout: stdout_str,
        stderr: stderr_str,
    })
}

#[allow(dead_code)]
pub fn file_exists(path: &str) -> bool {
    Path::new(path).exists()
}

#[allow(dead_code)]
pub fn home_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("USERPROFILE").map(PathBuf::from)
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

pub fn find_in_path(bin: &str) -> Option<String> {
    let sep = if cfg!(target_os = "windows") { ';' } else { ':' };
    for dir in enriched_path().split(sep) {
        if dir.is_empty() {
            continue;
        }
        let candidate = Path::new(dir).join(bin);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().to_string());
        }
        #[cfg(target_os = "windows")]
        {
            if !bin.to_ascii_lowercase().ends_with(".exe") {
                let exe = Path::new(dir).join(format!("{}.exe", bin));
                if exe.is_file() {
                    return Some(exe.to_string_lossy().to_string());
                }
            }
        }
    }
    None
}

pub fn find_brew_bin() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        for candidate in ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"] {
            if Path::new(candidate).is_file() {
                return Some(candidate.to_string());
            }
        }
        find_in_path("brew")
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

pub fn find_tailscale_bin() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let candidates = [
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
            "/opt/homebrew/bin/tailscale",
            "/usr/local/bin/tailscale",
        ];
        for c in candidates {
            if Path::new(c).is_file() {
                return Some(c.to_string());
            }
        }
        find_in_path("tailscale")
    }
    #[cfg(target_os = "windows")]
    {
        let candidates = [
            r"C:\Program Files\Tailscale\tailscale.exe",
            r"C:\Program Files (x86)\Tailscale\tailscale.exe",
        ];
        for c in candidates {
            if Path::new(c).is_file() {
                return Some(c.to_string());
            }
        }
        find_in_path("tailscale.exe")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        find_in_path("tailscale")
    }
}

pub fn find_moonlight_bin() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        if Path::new("/Applications/Moonlight.app/Contents/MacOS/Moonlight").is_file() {
            return Some("/Applications/Moonlight.app/Contents/MacOS/Moonlight".to_string());
        }
        if let Some(home) = home_dir() {
            let user_app = home.join("Applications/Moonlight.app/Contents/MacOS/Moonlight");
            if user_app.is_file() {
                return Some(user_app.to_string_lossy().to_string());
            }
        }
        find_in_path("moonlight")
    }
    #[cfg(target_os = "windows")]
    {
        let mut candidates = vec![
            r"C:\Program Files\Moonlight Game Streaming\Moonlight.exe".to_string(),
            r"C:\Program Files (x86)\Moonlight Game Streaming\Moonlight.exe".to_string(),
        ];
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            candidates.push(format!(
                r"{}\Programs\Moonlight Game Streaming\Moonlight.exe",
                local_app_data
            ));
        }
        for c in candidates {
            if Path::new(&c).is_file() {
                return Some(c);
            }
        }
        find_in_path("Moonlight.exe")
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        find_in_path("moonlight")
    }
}

pub fn find_apollo_bin() -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        let candidates = [
            r"C:\Program Files\Apollo\apollo.exe",
            r"C:\Program Files\Apollo\sunshine.exe",
        ];
        for c in candidates {
            if Path::new(c).is_file() {
                return Some(c.to_string());
            }
        }
        None
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

// Apollo ships a binary named sunshine.exe. Never classify that binary as legacy Sunshine.
#[cfg(any(target_os = "windows", test))]
fn is_distinct_windows_sunshine(candidate: &str, apollo: Option<&str>) -> bool {
    let normalized = candidate.replace('\\', "/").to_ascii_lowercase();
    if normalized.split('/').any(|part| part == "apollo") { return false; }
    !apollo.map(|p| p.replace('\\', "/").eq_ignore_ascii_case(&normalized)).unwrap_or(false)
}

pub fn find_sunshine_bin() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let candidates = [
            "/Applications/Sunshine.app/Contents/MacOS/Sunshine",
            "/Applications/Sunshine.app/Contents/MacOS/sunshine",
            "/opt/homebrew/bin/sunshine",
            "/usr/local/bin/sunshine",
        ];
        for c in candidates {
            if Path::new(c).is_file() {
                return Some(c.to_string());
            }
        }
        find_in_path("sunshine")
    }
    #[cfg(target_os = "windows")]
    {
        let candidates = [
            r"C:\Program Files\Sunshine\sunshine.exe",
            r"C:\Program Files (x86)\Sunshine\sunshine.exe",
        ];
        for c in candidates {
            if Path::new(c).is_file() {
                return Some(c.to_string());
            }
        }
        let apollo = find_apollo_bin();
        for dir in enriched_path().split(';').filter(|d| !d.is_empty()) {
            let candidate = Path::new(dir).join("sunshine.exe");
            if !candidate.is_file() { continue; }
            let resolved = candidate.canonicalize().unwrap_or_else(|_| candidate.clone());
            let candidate_str = candidate.to_string_lossy();
            let resolved_str = resolved.to_string_lossy();
            if is_distinct_windows_sunshine(&candidate_str, apollo.as_deref())
                && is_distinct_windows_sunshine(&resolved_str, apollo.as_deref()) {
                return Some(candidate_str.into_owned());
            }
        }
        None
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        find_in_path("sunshine")
    }
}

/// Validate IP or hostname to prevent shell/arg injection when passing targets to external commands.
/// Tailscale IPv4 uses 100.64.0.0/10, not every 100.x.x.x address.
pub fn is_tailnet_ipv4(raw: &str) -> bool {
    raw.trim().parse::<std::net::Ipv4Addr>().map(|ip| {
        let [a, b, _, _] = ip.octets();
        a == 100 && (64..=127).contains(&b)
    }).unwrap_or(false)
}

pub fn validate_host_target(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 253 {
        return Err("Host IP or hostname is empty or too long".to_string());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
    {
        return Err(format!("Invalid characters in host target: '{}'", trimmed));
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_apollo_from_sunshine_executable() {
        assert!(!is_distinct_windows_sunshine(r"C:\Program Files\Apollo\sunshine.exe", None));
        assert!(!is_distinct_windows_sunshine(r"D:\Custom\sunshine.exe", Some(r"d:\custom\SUNSHINE.EXE")));
        assert!(is_distinct_windows_sunshine(r"C:\Program Files\Sunshine\sunshine.exe", Some(r"C:\Program Files\Apollo\sunshine.exe")));
    }
    #[test]
    fn tailnet_ipv4_range_boundaries() {
        for ip in ["100.64.0.0", "100.127.255.255"] { assert!(is_tailnet_ipv4(ip)); }
        for ip in ["100.63.255.255", "100.128.0.0", "100.1.1.1", "invalid"] {
            assert!(!is_tailnet_ipv4(ip));
        }
    }

    #[test]
    fn validates_safe_host_targets() {
        assert_eq!(validate_host_target("100.98.252.103").unwrap(), "100.98.252.103");
        assert_eq!(
            validate_host_target("  win-pc.tailb43826.ts.net  ").unwrap(),
            "win-pc.tailb43826.ts.net"
        );
        assert!(validate_host_target("100.1.1.1; rm -rf /").is_err());
        assert!(validate_host_target("").is_err());
    }
}
