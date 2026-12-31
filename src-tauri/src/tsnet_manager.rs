use crate::models::{ActionResult, PingResult, TailscalePeer};
use reqwest::Client;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::AppHandle;
use tauri::Manager;
use tauri_plugin_opener::OpenerExt;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

fn null_to_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct BuiltinTsnetStatus {
    pub sidecar_available: bool,
    pub started: bool,
    pub backend_state: String,
    pub auth_url: String,
    pub self_ip: String,
    pub host_name: String,
    pub dns_name: String,
    pub online: bool,
    #[serde(deserialize_with = "null_to_default")]
    pub peers: Vec<TailscalePeer>,
    pub tunnel_target: String,
    pub tunnel_ready: bool,
    #[serde(deserialize_with = "null_to_default")]
    pub tunnel_errors: Vec<String>,
    pub host_bridge_enabled: bool,
    pub ferry_bridge_enabled: bool,
    pub ferry_bridge_error: String,
    #[serde(deserialize_with = "null_to_default")]
    pub host_bridge_errors: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct TunnelOpenResult {
    pub ok: bool,
    pub local_ip: String,
    pub port_offset: u16,
    pub target_ip: String,
    #[serde(deserialize_with = "null_to_default")]
    pub errors: Vec<String>,
}

struct RunningSidecar {
    api_base: String,
    token: String,
    child: Child,
}

impl Drop for RunningSidecar {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

pub struct TsnetManager {
    inner: Mutex<Option<RunningSidecar>>,
    closing: AtomicBool,
    http: Client,
}

impl TsnetManager {
    pub fn new() -> Self {
        let http = Client::builder()
            .no_proxy() // Only authenticated loopback requests.
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            inner: Mutex::new(None),
            closing: AtomicBool::new(false),
            http,
        }
    }

    fn resolve_sidecar_path() -> Option<PathBuf> {
        let exe_name = if cfg!(target_os = "windows") {
            "tailstream-tsnet.exe"
        } else {
            "tailstream-tsnet"
        };

        // 1. Production bundle: Tauri places externalBin right beside the app executable
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let beside = dir.join(exe_name);
                if beside.is_file() {
                    return Some(beside);
                }
            }
        }

        // 2. Dev mode: check src-tauri/binaries/tailstream-tsnet-<target_triple>[.exe]
        let triple = current_target_triple();
        let suffixed = if cfg!(target_os = "windows") {
            format!("tailstream-tsnet-{}.exe", triple)
        } else {
            format!("tailstream-tsnet-{}", triple)
        };

        let dev_candidates = [
            PathBuf::from("binaries").join(&suffixed),
            PathBuf::from("src-tauri").join("binaries").join(&suffixed),
        ];
        for c in dev_candidates {
            if c.is_file() {
                return Some(c);
            }
        }
        None
    }

    async fn ensure_running(&self, app: &AppHandle) -> Result<(String, String), String> {
        let mut guard = self.inner.lock().await;
        if self.closing.load(Ordering::Acquire) {
            return Err("TailStream is shutting down".to_string());
        }
        if let Some(running) = guard.as_mut() {
            if matches!(running.child.try_wait(), Ok(None)) {
                return Ok((running.api_base.clone(), running.token.clone()));
            }
            *guard = None;
        }

        let bin = Self::resolve_sidecar_path().ok_or_else(|| {
            "Built-in tsnet sidecar binary not found (run Go build for tsnet-core)".to_string()
        })?;

        let state_dir = app
            .path()
            .app_data_dir()
            .map_err(|e| format!("Failed to resolve app data dir: {}", e))?
            .join("tsnet-state");
        let _ = std::fs::create_dir_all(&state_dir);

        let hostname = format!(
            "tailstream-{}",
            std::env::var("COMPUTERNAME")
                .or_else(|_| std::env::var("HOSTNAME"))
                .unwrap_or_else(|_| std::env::consts::OS.to_string())
        );

        let mut cmd = Command::new(&bin);
        cmd.kill_on_drop(true);
        cmd.env_remove("GODEBUG");
        cmd.arg("--state-dir")
            .arg(&state_dir)
            .arg("--hostname")
            .arg(&hostname)
            .arg("--api-addr")
            .arg("127.0.0.1:0")
            .arg("--watch-parent-stdin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        #[cfg(target_os = "windows")]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        // Propagate OS system proxy (macOS scutil / Windows Internet Settings) if env proxy isn't set,
        // so built-in tsnet can reach controlplane.tailscale.com seamlessly when launched as a GUI app.
        if std::env::var("HTTPS_PROXY").is_err() && std::env::var("https_proxy").is_err() {
            if let Some(proxy_url) = detect_system_http_proxy().await {
                cmd.env("HTTPS_PROXY", &proxy_url);
                cmd.env("HTTP_PROXY", &proxy_url);
                cmd.env("NO_PROXY", "127.0.0.1,localhost,::1");
            }
        }

        if self.closing.load(Ordering::Acquire) {
            return Err("TailStream is shutting down".to_string());
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn built-in tsnet sidecar: {}", e))?;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Sidecar stdout unavailable".to_string())?;
        let mut lines = BufReader::new(stdout).lines();

        let ready_line = tokio::time::timeout(Duration::from_secs(10), lines.next_line())
            .await
            .map_err(|_| "Timed out waiting for built-in tsnet sidecar startup".to_string())?
            .map_err(|e| format!("Failed reading sidecar startup line: {}", e))?
            .ok_or_else(|| "Built-in tsnet sidecar exited before READY".to_string())?;

        let parts: Vec<&str> = ready_line.split_whitespace().collect();
        if parts.len() < 3 || parts[0] != "READY" {
            let _ = child.start_kill();
            return Err(format!("Unexpected tsnet startup banner: {}", ready_line));
        }

        let api_base = format!("http://{}", parts[1]);
        let token = parts[2].to_string();

        *guard = Some(RunningSidecar {
            api_base: api_base.clone(),
            token: token.clone(),
            child,
        });

        Ok((api_base, token))
    }

    pub async fn status(&self, app: &AppHandle) -> BuiltinTsnetStatus {
        let (base, token) = match self.ensure_running(app).await {
            Ok(v) => v,
            Err(e) => {
                return BuiltinTsnetStatus {
                    sidecar_available: false,
                    backend_state: "Unavailable".to_string(),
                    error: Some(e),
                    ..Default::default()
                };
            }
        };

        let resp = self
            .http
            .get(format!("{}/status", base))
            .bearer_auth(&token)
            .send()
            .await;

        match resp {
            Ok(r) if r.status().is_success() => match r.json::<BuiltinTsnetStatus>().await {
                Ok(mut st) => {
                    st.sidecar_available = true;
                    st
                }
                Err(e) => BuiltinTsnetStatus {
                    sidecar_available: true,
                    backend_state: "Error".to_string(),
                    error: Some(format!("Invalid tsnet status JSON: {}", e)),
                    ..Default::default()
                },
            },
            Ok(r) => BuiltinTsnetStatus {
                sidecar_available: true,
                backend_state: "Error".to_string(),
                error: Some(format!("tsnet /status HTTP {}", r.status())),
                ..Default::default()
            },
            Err(e) => BuiltinTsnetStatus {
                sidecar_available: true,
                backend_state: "Error".to_string(),
                error: Some(format!("Failed contacting tsnet daemon: {}", e)),
                ..Default::default()
            },
        }
    }

    pub async fn start(
        &self,
        app: &AppHandle,
        auth_key: Option<String>,
        hostname: Option<String>,
    ) -> Result<BuiltinTsnetStatus, String> {
        let (base, token) = self.ensure_running(app).await?;
        let resp = self
            .http
            .post(format!("{}/start", base))
            .bearer_auth(&token)
            .json(&json!({
                "authKey": auth_key.unwrap_or_default(),
                "hostname": hostname.unwrap_or_default()
            }))
            .send()
            .await
            .map_err(|e| format!("Failed starting built-in tsnet: {}", e))?;

        if !resp.status().is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(format!("tsnet /start failed: {}", body));
        }
        let mut st: BuiltinTsnetStatus = resp
            .json()
            .await
            .map_err(|e| format!("Invalid /start response: {}", e))?;
        st.sidecar_available = true;
        Ok(st)
    }

    pub async fn start_and_open_login_window(&self, app: &AppHandle) -> Result<ActionResult, String> {
        let mut st = self.start(app, None, None).await?;
        // Poll up to 15s until AuthURL appears or already Running
        for _ in 0..30 {
            if st.backend_state == "Running" {
                return Ok(ActionResult {
                    ok: true,
                    message: format!("Built-in Tailscale already connected ({})", st.self_ip),
                    output: Some(st.self_ip),
                });
            }
            if st.auth_url.starts_with("https://") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            st = self.status(app).await;
        }

        if !st.auth_url.starts_with("https://") {
            return Err("Built-in Tailscale did not return a login URL yet; retry in 2 seconds.".to_string());
        }

        app.opener()
            .open_url(&st.auth_url, None::<&str>)
            .map_err(|e| format!("Failed opening default browser for Tailscale login: {}", e))?;

        Ok(ActionResult {
            ok: true,
            message: "Opened Tailscale sign-in in your default browser — finish clicking Connect to auto-join.".to_string(),
            output: Some(st.auth_url),
        })
    }

    pub async fn logout(&self, app: &AppHandle) -> Result<ActionResult, String> {
        let (base, token) = self.ensure_running(app).await?;
        let resp = self
            .http
            .post(format!("{}/logout", base))
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| format!("Failed logging out built-in tsnet: {}", e))?;
        if resp.status().is_success() {
            Ok(ActionResult {
                ok: true,
                message: "Signed out of built-in Tailscale node".to_string(),
                output: None,
            })
        } else {
            Err(format!("tsnet logout failed: HTTP {}", resp.status()))
        }
    }

    pub async fn ping(
        &self,
        app: &AppHandle,
        target: &str,
        count: u32,
    ) -> Result<PingResult, String> {
        let (base, token) = self.ensure_running(app).await?;
        let resp = self
            .http
            .post(format!("{}/ping", base))
            .bearer_auth(&token)
            .json(&json!({ "target": target, "count": count }))
            .send()
            .await
            .map_err(|e| format!("tsnet ping request failed: {}", e))?;
        resp.json::<PingResult>()
            .await
            .map_err(|e| format!("Invalid ping JSON: {}", e))
    }

    pub async fn open_tunnel(
        &self,
        app: &AppHandle,
        target_ip: &str,
    ) -> Result<TunnelOpenResult, String> {
        let (base, token) = self.ensure_running(app).await?;
        let resp = self
            .http
            .post(format!("{}/tunnel/open", base))
            .bearer_auth(&token)
            .json(&json!({ "targetIp": target_ip }))
            .send()
            .await
            .map_err(|e| format!("Failed opening tsnet tunnel: {}", e))?;
        if !resp.status().is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(format!("tsnet tunnel error: {}", body));
        }
        resp.json::<TunnelOpenResult>()
            .await
            .map_err(|e| format!("Invalid tunnel response: {}", e))
    }

    pub async fn close_tunnel(&self, app: &AppHandle) -> Result<(), String> {
        let (base, token) = self.ensure_running(app).await?;
        let _ = self
            .http
            .post(format!("{}/tunnel/close", base))
            .bearer_auth(&token)
            .send()
            .await;
        Ok(())
    }

    pub async fn set_host_bridge(
        &self,
        app: &AppHandle,
        enabled: bool,
    ) -> Result<ActionResult, String> {
        let (base, token) = self.ensure_running(app).await?;
        let resp = self
            .http
            .post(format!("{}/host-bridge", base))
            .bearer_auth(&token)
            .json(&json!({ "enabled": enabled }))
            .send()
            .await
            .map_err(|e| format!("Failed toggling host bridge: {}", e))?;

        let status = resp.status();
        let val: Value = resp.json().await.unwrap_or_else(|_| json!({}));
        if !status.is_success() {
            return Err(val
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Host bridge toggle failed")
                .to_string());
        }

        let self_ip = val.get("selfIp").and_then(|v| v.as_str()).unwrap_or("");
        Ok(ActionResult {
            ok: true,
            message: if enabled {
                format!(
                    "Host Mode Bridge active on built-in Tailscale ({})",
                    self_ip
                )
            } else {
                "Host Mode Bridge disabled".to_string()
            },
            output: Some(val.to_string()),
        })
    }

    pub async fn shutdown(&self) {
        self.closing.store(true, Ordering::Release);
        let mut guard = self.inner.lock().await;
        if let Some(mut running) = guard.take() {
            // Closing stdin signals the sidecar to release listeners and tsnet state.
            drop(running.child.stdin.take());
            if !matches!(tokio::time::timeout(Duration::from_secs(3), running.child.wait()).await, Ok(Ok(_))) {
                let _ = running.child.kill().await;
            }
        }
    }
}

async fn detect_system_http_proxy() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let out = crate::utils::run_cmd("scutil", &["--proxy"], 3).await.ok()?;
        let mut https_on = false;
        let mut http_on = false;
        let mut https_host = String::new();
        let mut https_port = String::new();
        let mut http_host = String::new();
        let mut http_port = String::new();
        for line in out.stdout.lines() {
            let Some((k, v)) = line.split_once(':') else { continue };
            let key = k.trim();
            let val = v.trim();
            match key {
                "HTTPSEnable" => https_on = val == "1",
                "HTTPEnable" => http_on = val == "1",
                "HTTPSProxy" => https_host = val.to_string(),
                "HTTPSPort" => https_port = val.to_string(),
                "HTTPProxy" => http_host = val.to_string(),
                "HTTPPort" => http_port = val.to_string(),
                _ => {}
            }
        }
        if https_on && !https_host.is_empty() && !https_port.is_empty() {
            return Some(format!("http://{}:{}", https_host, https_port));
        }
        if http_on && !http_host.is_empty() && !http_port.is_empty() {
            return Some(format!("http://{}:{}", http_host, http_port));
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        let out = crate::utils::run_cmd(
            "powershell",
            &[
                "-NoProfile",
                "-Command",
                "$p = Get-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings' -ErrorAction SilentlyContinue; if ($p.ProxyEnable -eq 1 -and $p.ProxyServer) { Write-Output $p.ProxyServer }",
            ],
            4,
        )
        .await
        .ok()?;
        let raw = out.stdout.trim();
        if raw.is_empty() {
            return None;
        }
        if raw.starts_with("http://") || raw.starts_with("https://") {
            Some(raw.to_string())
        } else {
            Some(format!("http://{}", raw))
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

fn current_target_triple() -> &'static str {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "aarch64-apple-darwin"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "x86_64-apple-darwin"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "x86_64-pc-windows-msvc"
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        "aarch64-pc-windows-msvc"
    }
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "aarch64")
    )))]
    {
        "unknown"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_go_tsnet_status_with_null_slices() {
        let raw = r#"{
            "started": true,
            "backendState": "NeedsLogin",
            "authUrl": "https://login.tailscale.com/a/abc123",
            "selfIp": "",
            "hostName": "tailstream-macos",
            "dnsName": "",
            "online": false,
            "peers": [],
            "tunnelTarget": "",
            "tunnelReady": false,
            "tunnelErrors": null,
            "hostBridgeEnabled": false,
            "hostBridgeErrors": null
        }"#;
        let parsed: BuiltinTsnetStatus = serde_json::from_str(raw).unwrap();
        assert!(parsed.started);
        assert_eq!(parsed.backend_state, "NeedsLogin");
        assert_eq!(parsed.auth_url, "https://login.tailscale.com/a/abc123");
        assert!(parsed.tunnel_errors.is_empty());
        assert!(parsed.host_bridge_errors.is_empty());
    }

    #[test]
    fn deserializes_tunnel_open_result_with_null_errors() {
        let raw = r#"{"ok":true,"localIp":"127.0.0.1","portOffset":10000,"targetIp":"100.64.42.9","errors":null}"#;
        let parsed: TunnelOpenResult = serde_json::from_str(raw).unwrap();
        assert!(parsed.ok);
        assert_eq!(parsed.local_ip, "127.0.0.1");
        assert_eq!(parsed.port_offset, 10000);
        assert!(parsed.errors.is_empty());
    }
}
