use crate::models::{ActionResult, HostEngine, StreamLaunchRequest};
use crate::utils::{
    build_tokio_cmd, find_moonlight_bin, find_tailscale_bin, run_cmd, validate_host_target,
};
#[cfg(target_os = "macos")]
use crate::utils::find_brew_bin;
use std::process::Stdio;
use tauri::AppHandle;

pub fn build_moonlight_stream_args(req: &StreamLaunchRequest) -> Result<Vec<String>, String> {
    let ip = validate_host_target(&req.ip)?;
    let app_name = req.app_name.trim();
    if app_name.is_empty() {
        return Err("App name cannot be empty (e.g., Desktop or Virtual Display)".to_string());
    }

    let mut args = Vec::new();
    if req.width >= 640 && req.height >= 480 {
        args.push("--resolution".to_string());
        args.push(format!("{}x{}", req.width, req.height));
    }
    if req.fps >= 30 && req.fps <= 240 {
        args.push("--fps".to_string());
        args.push(req.fps.to_string());
    }
    if req.bitrate_kbps >= 1000 && req.bitrate_kbps <= 500_000 {
        args.push("--bitrate".to_string());
        args.push(req.bitrate_kbps.to_string());
    }
    let mode = req.display_mode.trim();
    if matches!(mode, "fullscreen" | "windowed" | "borderless") {
        args.push("--display-mode".to_string());
        args.push(mode.to_string());
    }
    let codec = req.video_codec.trim();
    if matches!(codec, "AV1" | "H.264" | "HEVC" | "auto") {
        args.push("--video-codec".to_string());
        args.push(codec.to_string());
    }

    args.push("stream".to_string());
    args.push(ip);
    args.push(app_name.to_string());
    Ok(args)
}

pub async fn launch_moonlight_stream(req: StreamLaunchRequest) -> Result<ActionResult, String> {
    let bin = find_moonlight_bin()
        .ok_or_else(|| "Moonlight client is not installed on this device".to_string())?;
    let args = build_moonlight_stream_args(&req)?;
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();

    let mut cmd = build_tokio_cmd(&bin, &arg_refs);
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    cmd.spawn()
        .map_err(|e| format!("Failed to launch Moonlight stream: {}", e))?;

    Ok(ActionResult {
        ok: true,
        message: format!(
            "Launched Moonlight streaming '{}' on {} ({}x{} @ {}fps)",
            req.app_name, req.ip, req.width, req.height, req.fps
        ),
        output: Some(format!("{} {}", bin, args.join(" "))),
    })
}

pub async fn launch_moonlight_pair(ip: &str, pin: Option<String>) -> Result<ActionResult, String> {
    let ip = validate_host_target(ip)?;
    let bin = find_moonlight_bin()
        .ok_or_else(|| "Moonlight client is not installed on this device".to_string())?;

    let mut args = Vec::new();
    if let Some(p) = pin {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            if trimmed.len() != 4 || !trimmed.chars().all(|c| c.is_ascii_digit()) {
                return Err("Pairing PIN must be exactly 4 digits".to_string());
            }
            args.push("--pin".to_string());
            args.push(trimmed.to_string());
        }
    }
    args.push("pair".to_string());
    args.push(ip.clone());

    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let mut cmd = build_tokio_cmd(&bin, &arg_refs);
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    cmd.spawn()
        .map_err(|e| format!("Failed to start Moonlight pairing: {}", e))?;

    Ok(ActionResult {
        ok: true,
        message: format!("Started Moonlight pairing with {}", ip),
        output: Some(format!("{} {}", bin, args.join(" "))),
    })
}

pub async fn open_moonlight_app() -> Result<ActionResult, String> {
    #[cfg(target_os = "macos")]
    {
        let out = run_cmd("open", &["-a", "Moonlight"], 8).await?;
        if out.success() {
            return Ok(ActionResult {
                ok: true,
                message: "Opened Moonlight.app".to_string(),
                output: None,
            });
        }
        Err(format!("Failed to open Moonlight.app: {}", out.combined()))
    }
    #[cfg(target_os = "windows")]
    {
        let bin = find_moonlight_bin().ok_or("Moonlight.exe not found")?;
        let mut cmd = build_tokio_cmd(&bin, &[]);
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
        cmd.spawn()
            .map_err(|e| format!("Failed to open Moonlight.exe: {}", e))?;
        Ok(ActionResult {
            ok: true,
            message: format!("Opened {}", bin),
            output: None,
        })
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err("Unsupported OS".to_string())
    }
}

pub async fn force_kill_moonlight() -> Result<ActionResult, String> {
    #[cfg(target_os = "macos")]
    {
        let _ = run_cmd("killall", &["-9", "Moonlight"], 6).await;
        let check = run_cmd("pgrep", &["-x", "Moonlight"], 4).await;
        let still_running = check.map(|o| o.success()).unwrap_or(false);
        Ok(ActionResult {
            ok: !still_running,
            message: if still_running {
                "Moonlight process is still alive".to_string()
            } else {
                "Force-killed Moonlight cleanly".to_string()
            },
            output: None,
        })
    }
    #[cfg(target_os = "windows")]
    {
        let out = run_cmd("taskkill", &["/F", "/IM", "Moonlight.exe"], 8).await?;
        let combined = out.combined();
        let ok = out.success() || combined.to_ascii_lowercase().contains("not found");
        Ok(ActionResult {
            ok,
            message: if ok {
                "Force-killed Moonlight.exe".to_string()
            } else {
                format!("taskkill failed: {}", combined)
            },
            output: Some(combined),
        })
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err("Unsupported OS".to_string())
    }
}

pub async fn tailscale_set_state(up: bool) -> Result<ActionResult, String> {
    let bin = find_tailscale_bin()
        .ok_or_else(|| "Official Tailscale CLI not found".to_string())?;
    if up {
        #[cfg(target_os = "macos")]
        {
            let _ = run_cmd("open", &["-a", "Tailscale"], 5).await;
        }
    }
    let sub = if up { "up" } else { "down" };
    let out = run_cmd(&bin, &[sub], 25).await?;
    let combined = out.combined();
    Ok(ActionResult {
        ok: out.success(),
        message: if out.success() {
            format!("Tailscale {} succeeded", sub)
        } else {
            format!("Tailscale {} failed: {}", sub, combined)
        },
        output: Some(combined),
    })
}

pub async fn restart_host_service(engine: HostEngine) -> Result<ActionResult, String> {
    #[cfg(target_os = "windows")]
    {
        let svc_candidates = match engine {
            HostEngine::Apollo => "ApolloService,SunshineService,sunshinesvc",
            HostEngine::Sunshine => "SunshineService,sunshinesvc,ApolloService",
        };
        let cmd = format!(
            "Start-Process powershell -Verb RunAs -Wait -ArgumentList '-NoProfile -Command \"Get-Service -Name {} -ErrorAction SilentlyContinue | Restart-Service -Force\"'",
            svc_candidates
        );
        let out = run_cmd(
            "powershell",
            &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &cmd],
            45,
        )
        .await?;
        Ok(ActionResult {
            ok: out.success(),
            message: if out.success() {
                format!("Restarted {:?} host service", engine)
            } else {
                format!("Service restart failed: {}", out.combined())
            },
            output: Some(out.combined()),
        })
    }
    #[cfg(target_os = "macos")]
    {
        let _ = engine;
        // Bundle-installed Sunshine must be launched through LaunchServices so
        // macOS grants its GUI capture session the expected TCC identity.
        let bundle = "/Applications/Sunshine.app";
        let executable = "/Applications/Sunshine.app/Contents/MacOS/Sunshine";
        if std::path::Path::new(executable).is_file() {
            let pattern = r"^/Applications/Sunshine[.]app/Contents/MacOS/Sunshine($| )";
            let stop = run_cmd("/usr/bin/pkill", &["-TERM", "-f", pattern], 5).await?;
            if stop.code != 0 && stop.code != 1 {
                return Err(format!("Failed stopping Sunshine bundle: {}", stop.combined()));
            }
            for _ in 0..20 {
                let running = run_cmd("/usr/bin/pgrep", &["-f", pattern], 3).await?;
                if running.code == 1 {
                    let out = run_cmd("/usr/bin/open", &["-a", bundle], 10).await?;
                    return Ok(ActionResult {
                        ok: out.success(),
                        message: if out.success() {
                            "Requested restart of macOS Sunshine application".to_string()
                        } else {
                            format!("Failed launching Sunshine application: {}", out.combined())
                        },
                        output: Some(out.combined()),
                    });
                }
                if !running.success() {
                    return Err(format!("Failed checking Sunshine process: {}", running.combined()));
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            return Err("Sunshine did not exit after restart request".into());
        }
        let brew = find_brew_bin().ok_or("Homebrew not found on macOS")?;
        let out = run_cmd(&brew, &["services", "restart", "sunshine"], 20).await?;
        Ok(ActionResult {
            ok: out.success(),
            message: if out.success() {
                "Restarted macOS Sunshine service via Homebrew".to_string()
            } else {
                format!("Failed to restart Sunshine: {}", out.combined())
            },
            output: Some(out.combined()),
        })
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = engine;
        Err("Unsupported OS".to_string())
    }
}

pub async fn apply_quick_fix(app: &AppHandle, action_id: &str) -> Result<ActionResult, String> {
    match action_id {
        "tailscale_up" => tailscale_set_state(true).await,
        "kill_moonlight" => force_kill_moonlight().await,
        "open_mac_privacy" => {
            #[cfg(target_os = "macos")]
            {
                let _ = run_cmd(
                    "open",
                    &["x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"],
                    5,
                )
                .await;
                Ok(ActionResult {
                    ok: true,
                    message: "Opened macOS Screen Recording privacy settings".to_string(),
                    output: None,
                })
            }
            #[cfg(not(target_os = "macos"))]
            {
                Err("Only applicable on macOS".to_string())
            }
        }
        "fix_firewall" => {
            #[cfg(target_os = "windows")]
            {
                let msg = crate::deployer::configure_windows_firewall(app).await?;
                Ok(ActionResult {
                    ok: true,
                    message: msg,
                    output: None,
                })
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = app;
                Err("Windows Firewall fix is only applicable on Windows".to_string())
            }
        }
        "disable_sleep" => {
            #[cfg(target_os = "windows")]
            {
                let msg = crate::deployer::disable_windows_ac_sleep(app).await?;
                Ok(ActionResult {
                    ok: true,
                    message: msg,
                    output: None,
                })
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = app;
                Err("Windows AC sleep config is only applicable on Windows".to_string())
            }
        }
        other => Err(format!("Unknown quick fix action: {}", other)),
    }
}

pub fn get_proxy_bypass_rules() -> String {
    r#"# Clash / Mihomo / Clash Verge Rev — Tailscale TUN 共存放行规则
# 1) tun.route-exclude-address 中添加：
tun:
  route-exclude-address:
    - 100.64.0.0/10
    - fd7a:115c:a1e0::/48

# 2) rules 顶部添加：
rules:
  - IP-CIDR,100.64.0.0/10,DIRECT,no-resolve
  - IP-CIDR6,fd7a:115c:a1e0::/48,DIRECT,no-resolve
  - DOMAIN-SUFFIX,ts.net,DIRECT
  - DOMAIN-SUFFIX,tailscale.com,DIRECT
  - DOMAIN-SUFFIX,tailscale.io,DIRECT
  - PROCESS-NAME,Tailscale,DIRECT
  - PROCESS-NAME,tailscaled,DIRECT
  - PROCESS-NAME,tailscaled.exe,DIRECT

# Surge — [General] 中添加：
skip-proxy = 127.0.0.1, 192.168.0.0/16, 10.0.0.0/8, 172.16.0.0/12, 100.64.0.0/10, localhost, *.local, *.ts.net
tun-excluded-routes = 100.64.0.0/10
"#
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_moonlight_6_cli_args() {
        let req = StreamLaunchRequest {
            ip: "100.98.12.34".to_string(),
            app_name: "Virtual Display".to_string(),
            width: 2560,
            height: 1600,
            fps: 120,
            bitrate_kbps: 45000,
            video_codec: "HEVC".to_string(),
            display_mode: "fullscreen".to_string(),
        };
        let args = build_moonlight_stream_args(&req).unwrap();
        assert_eq!(
            args,
            vec![
                "--resolution",
                "2560x1600",
                "--fps",
                "120",
                "--bitrate",
                "45000",
                "--display-mode",
                "fullscreen",
                "--video-codec",
                "HEVC",
                "stream",
                "100.98.12.34",
                "Virtual Display"
            ]
        );
    }

    #[test]
    fn rejects_unsafe_host_in_stream_args() {
        let req = StreamLaunchRequest {
            ip: "100.1.1.1 && calc".to_string(),
            app_name: "Desktop".to_string(),
            width: 1920,
            height: 1080,
            fps: 60,
            bitrate_kbps: 20000,
            video_codec: "auto".to_string(),
            display_mode: "windowed".to_string(),
        };
        assert!(build_moonlight_stream_args(&req).is_err());
    }
}
