use crate::models::{
    ActionResult, AutoPairResult, HostAppItem, HostConsoleSnapshot, PairedClientItem,
};
use crate::utils::{
    build_tokio_cmd, find_apollo_bin, find_moonlight_bin, find_sunshine_bin, find_tailscale_bin,
    run_cmd, validate_host_target,
};
use reqwest::Client;
use serde_json::{json, Value};
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

fn build_host_http_client() -> Result<Client, String> {
    // Apollo/Sunshine host management APIs run on localhost or Tailscale IPs with self-signed TLS certs.
    Client::builder()
        .danger_accept_invalid_certs(true)
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| format!("Failed to initialize HTTPS client: {}", e))
}

fn host_base_url(target: &str, port: u16) -> Result<String, String> {
    let clean = validate_host_target(target)?;
    let p = if port == 0 { 47990 } else { port };
    if clean.contains(':') && !clean.starts_with('[') {
        Ok(format!("https://[{}]:{}", clean, p))
    } else {
        Ok(format!("https://{}:{}", clean, p))
    }
}

pub fn parse_apps_json(val: &Value) -> Vec<HostAppItem> {
    let arr = val
        .get("apps")
        .and_then(|v| v.as_array())
        .or_else(|| val.as_array());
    let Some(list) = arr else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|item| {
            let name = item.get("name")?.as_str()?.trim().to_string();
            if name.is_empty() {
                return None;
            }
            let cmd = item
                .get("cmd")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let output_name = item
                .get("output_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            Some(HostAppItem {
                name,
                cmd,
                output_name,
            })
        })
        .collect()
}

pub fn parse_clients_json(val: &Value) -> Vec<PairedClientItem> {
    let arr = val
        .get("named_certs")
        .and_then(|v| v.as_array())
        .or_else(|| val.get("clients").and_then(|v| v.as_array()))
        .or_else(|| val.as_array());
    let Some(list) = arr else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|item| {
            let uuid = item
                .get("uuid")
                .or_else(|| item.get("id"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Moonlight Client")
                .trim()
                .to_string();
            if uuid.is_empty() && name.is_empty() {
                return None;
            }
            Some(PairedClientItem { uuid, name })
        })
        .collect()
}

pub fn parse_moonlight_list_output(raw: &str) -> Vec<String> {
    raw.lines()
        .map(|l| l.trim())
        .filter(|l| {
            !l.is_empty()
                && !l.starts_with("Redirecting log output")
                && !l.starts_with("Searching for")
                && !l.starts_with("Connect to")
                && !l.to_ascii_lowercase().starts_with("error")
        })
        .map(|l| l.to_string())
        .collect()
}

fn generate_4_digit_pin() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() ^ (d.as_secs() as u32))
        .unwrap_or(4829);
    let pin = 1000 + (nanos % 9000);
    format!("{:04}", pin)
}

pub async fn inspect_host_console(
    target: String,
    port: u16,
    username: String,
    password: String,
) -> Result<HostConsoleSnapshot, String> {
    let base = host_base_url(&target, port)?;
    let client = build_host_http_client()?;

    let cfg_req = client
        .get(format!("{}/api/config", base))
        .basic_auth(&username, Some(&password));

    let resp = match cfg_req.send().await {
        Ok(r) => r,
        Err(e) => {
            return Ok(HostConsoleSnapshot {
                target,
                port,
                reachable: false,
                authenticated: false,
                needs_initial_setup: false,
                host_name: None,
                origin_web_ui_allowed: None,
                apps: Vec::new(),
                clients: Vec::new(),
                message: format!(
                    "Cannot reach Apollo/Sunshine API ({}): {}. Check if host service is running and port {} is open.",
                    base, e, port
                ),
            });
        }
    };

    let status = resp.status();
    if status.as_u16() == 401 {
        let body = resp.text().await.unwrap_or_default();
        let needs_setup = body.to_ascii_lowercase().contains("welcome")
            || body.to_ascii_lowercase().contains("create");
        return Ok(HostConsoleSnapshot {
            target,
            port,
            reachable: true,
            authenticated: false,
            needs_initial_setup: needs_setup,
            host_name: None,
            origin_web_ui_allowed: None,
            apps: Vec::new(),
            clients: Vec::new(),
            message: if needs_setup {
                "Host reached — initial admin account has not been created yet.".to_string()
            } else {
                "Host reached — authentication required (invalid username or password).".to_string()
            },
        });
    }

    if status.as_u16() == 403 {
        return Ok(HostConsoleSnapshot {
            target,
            port,
            reachable: true,
            authenticated: false,
            needs_initial_setup: false,
            host_name: None,
            origin_web_ui_allowed: Some("pc".to_string()),
            apps: Vec::new(),
            clients: Vec::new(),
            message: "403 Forbidden: Host API is currently restricted to localhost only (`origin_web_ui_allowed`). Enable Tailscale/Remote API access from TailStream on the host machine.".to_string(),
        });
    }

    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Ok(HostConsoleSnapshot {
            target,
            port,
            reachable: true,
            authenticated: false,
            needs_initial_setup: false,
            host_name: None,
            origin_web_ui_allowed: None,
            apps: Vec::new(),
            clients: Vec::new(),
            message: format!("Host returned HTTP {}: {}", status, body),
        });
    }

    let cfg_json: Value = resp.json().await.unwrap_or_else(|_| json!({}));
    let host_name = cfg_json
        .get("sunshine_name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let origin_web_ui_allowed = cfg_json
        .get("origin_web_ui_allowed")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    // Fetch /api/apps and /api/clients/list in parallel
    let apps_fut = client
        .get(format!("{}/api/apps", base))
        .basic_auth(&username, Some(&password))
        .send();
    let clients_fut = client
        .get(format!("{}/api/clients/list", base))
        .basic_auth(&username, Some(&password))
        .send();

    let (apps_res, clients_res) = tokio::join!(apps_fut, clients_fut);

    let apps = match apps_res {
        Ok(r) if r.status().is_success() => r
            .json::<Value>()
            .await
            .map(|v| parse_apps_json(&v))
            .unwrap_or_default(),
        _ => Vec::new(),
    };

    let clients = match clients_res {
        Ok(r) if r.status().is_success() => r
            .json::<Value>()
            .await
            .map(|v| parse_clients_json(&v))
            .unwrap_or_default(),
        _ => Vec::new(),
    };

    Ok(HostConsoleSnapshot {
        target,
        port,
        reachable: true,
        authenticated: true,
        needs_initial_setup: false,
        host_name,
        origin_web_ui_allowed,
        apps,
        clients,
        message: "Connected to Apollo/Sunshine API natively in-app.".to_string(),
    })
}

pub async fn init_or_update_host_credentials(
    target: String,
    port: u16,
    current_username: String,
    current_password: String,
    new_username: String,
    new_password: String,
) -> Result<ActionResult, String> {
    if new_username.trim().is_empty() || new_password.is_empty() {
        return Err("New username and password cannot be empty".to_string());
    }
    let base = host_base_url(&target, port)?;
    let client = build_host_http_client()?;

    let payload = json!({
        "currentUsername": current_username,
        "currentPassword": current_password,
        "newUsername": new_username.trim(),
        "newPassword": new_password,
        "confirmNewPassword": new_password,
    });

    let mut req = client
        .post(format!("{}/api/password", base))
        .json(&payload);
    if !current_username.trim().is_empty() {
        req = req.basic_auth(current_username.trim(), Some(&current_password));
    }

    match req.send().await {
        Ok(resp) if resp.status().is_success() => {
            let text = resp.text().await.unwrap_or_default();
            return Ok(ActionResult {
                ok: true,
                message: format!(
                    "Host credentials updated in-app for user '{}'",
                    new_username.trim()
                ),
                output: Some(text),
            });
        }
        Ok(resp) => {
            let code = resp.status();
            let body = resp.text().await.unwrap_or_default();
            // If localhost, fallback to local `--creds` CLI for first-time initialization or password reset!
            let is_local = matches!(target.trim(), "127.0.0.1" | "localhost" | "::1");
            if is_local {
                if let Some(host_bin) = find_apollo_bin().or_else(find_sunshine_bin) {
                    let cli = run_cmd(
                        &host_bin,
                        &["--creds", new_username.trim(), &new_password],
                        15,
                    )
                    .await;
                    if let Ok(out) = cli {
                        if out.success() {
                            return Ok(ActionResult {
                                ok: true,
                                message: format!(
                                    "Initialized local host credentials via CLI for '{}'",
                                    new_username.trim()
                                ),
                                output: Some(out.combined()),
                            });
                        }
                    }
                }
            }
            return Err(format!(
                "Host API /api/password returned HTTP {}: {}",
                code, body
            ));
        }
        Err(e) => Err(format!("Failed to call /api/password: {}", e)),
    }
}

const APOLLO_PERM_LAUNCH: u32 = 0x0400_0000;
pub const APOLLO_PERM_ALL: u32 = 0x071F_1F00;

fn build_apollo_client_update_payload(item: &Value, perm: u32) -> Option<Value> {
    let uuid = item.get("uuid")?.as_str()?.trim();
    if uuid.is_empty() {
        return None;
    }
    let name = item
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("TailStream Client");
    let display_mode = item
        .get("display_mode")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let enable_legacy_ordering = item
        .get("enable_legacy_ordering")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let allow_client_commands = item
        .get("allow_client_commands")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let always_use_virtual_display = item
        .get("always_use_virtual_display")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let do_cmds = item
        .get("do")
        .filter(|v| v.is_array())
        .cloned()
        .unwrap_or_else(|| json!([]));
    let undo_cmds = item
        .get("undo")
        .filter(|v| v.is_array())
        .cloned()
        .unwrap_or_else(|| json!([]));

    Some(json!({
        "uuid": uuid,
        "name": name,
        "display_mode": display_mode,
        "enable_legacy_ordering": enable_legacy_ordering,
        "allow_client_commands": allow_client_commands,
        "always_use_virtual_display": always_use_virtual_display,
        "do": do_cmds,
        "undo": undo_cmds,
        "perm": perm,
    }))
}

/// Grants full remote-control permissions (`APOLLO_PERM_ALL`: launch + view + list + mouse/kbd/gamepad)
/// to paired client(s) on an Apollo host via `/api/clients/list` + `/api/clients/update`.
/// Silently succeeds as a no-op on standard Sunshine hosts that have no per-client `perm` field.
pub async fn grant_apollo_client_permissions(
    target: String,
    port: u16,
    username: String,
    password: String,
    client_name_filter: Option<String>,
) -> Result<ActionResult, String> {
    let base = host_base_url(&target, port)?;
    let client = build_host_http_client()?;

    let resp = client
        .get(format!("{}/api/clients/list", base))
        .basic_auth(&username, Some(&password))
        .send()
        .await
        .map_err(|e| format!("无法连接主机管理接口 ({}): {}", base, e))?;

    let status = resp.status();
    if status.as_u16() == 401 {
        return Err("主机管理账号或密码错误 (HTTP 401)".to_string());
    }
    if status.as_u16() == 403 {
        return Err(
            "主机 Apollo 管理端口 (47990) 仅允许本机访问。请在 Windows 本机打开 Apollo 后台 → PIN → 设备管理 → 编辑该设备 → 勾选「Launch Apps / 鼠标 / 键盘」权限后保存。"
                .to_string(),
        );
    }
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("读取主机客户端列表失败 (HTTP {}): {}", status, body));
    }

    let val: Value = resp
        .json()
        .await
        .map_err(|e| format!("解析客户端列表 JSON 失败: {}", e))?;
    let list = val
        .get("named_certs")
        .and_then(|v| v.as_array())
        .or_else(|| val.get("clients").and_then(|v| v.as_array()))
        .cloned()
        .unwrap_or_default();

    let is_apollo = list.iter().any(|item| item.get("perm").is_some());
    if !is_apollo {
        return Ok(ActionResult {
            ok: true,
            message: "主机为标准 Sunshine，无需额外授予客户端权限".to_string(),
            output: None,
        });
    }

    let filter_norm = client_name_filter
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let needs_upgrade = |item: &Value| -> bool {
        let perm = item.get("perm").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        (perm & APOLLO_PERM_ALL) != APOLLO_PERM_ALL
    };

    let mut targets: Vec<&Value> = if let Some(ref fname) = filter_norm {
        let exact: Vec<&Value> = list
            .iter()
            .filter(|item| {
                needs_upgrade(item)
                    && item
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(|n| n.trim().to_ascii_lowercase() == *fname)
                        .unwrap_or(false)
            })
            .collect();
        if !exact.is_empty() {
            exact
        } else {
            list.iter()
                .filter(|item| {
                    let perm = item.get("perm").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    (perm & APOLLO_PERM_LAUNCH) == 0
                })
                .collect()
        }
    } else {
        list.iter().filter(|item| needs_upgrade(item)).collect()
    };

    if targets.is_empty() {
        return Ok(ActionResult {
            ok: true,
            message: "Apollo 客户端已拥有完整启动与键鼠权限".to_string(),
            output: None,
        });
    }

    let mut updated_names = Vec::new();
    for item in targets.drain(..) {
        let Some(payload) = build_apollo_client_update_payload(item, APOLLO_PERM_ALL) else {
            continue;
        };
        let cname = payload
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Client")
            .to_string();
        let uresp = client
            .post(format!("{}/api/clients/update", base))
            .basic_auth(&username, Some(&password))
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("更新 Apollo 客户端权限失败: {}", e))?;
        if !uresp.status().is_success() {
            let code = uresp.status();
            let body = uresp.text().await.unwrap_or_default();
            return Err(format!(
                "Apollo /api/clients/update 返回 HTTP {}: {}",
                code, body
            ));
        }
        updated_names.push(cname);
    }

    Ok(ActionResult {
        ok: true,
        message: format!(
            "已自动授予 Apollo 完整启动与键鼠控制权限（{}）",
            updated_names.join(", ")
        ),
        output: None,
    })
}

pub async fn submit_host_pin(
    target: String,
    port: u16,
    username: String,
    password: String,
    pin: String,
    client_name: String,
) -> Result<ActionResult, String> {
    let clean_pin = pin.trim();
    if clean_pin.len() != 4 || !clean_pin.chars().all(|c| c.is_ascii_digit()) {
        return Err("PIN must be exactly 4 digits".to_string());
    }
    let base = host_base_url(&target, port)?;
    let client = build_host_http_client()?;
    let name = if client_name.trim().is_empty() {
        "TailStream Client"
    } else {
        client_name.trim()
    };

    let resp = client
        .post(format!("{}/api/pin", base))
        .basic_auth(&username, Some(&password))
        .json(&json!({ "pin": clean_pin, "name": name }))
        .send()
        .await
        .map_err(|e| format!("Failed to reach {}/api/pin: {}", base, e))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    let json_ok = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v.get("status").and_then(|s| s.as_bool()))
        .unwrap_or(status.is_success());

    if status.is_success() && json_ok {
        // Apollo assigns view|list only to newly paired clients by default; best-effort
        // auto-upgrade to full control permissions once the TLS pairing handshake persists.
        let g_target = target.clone();
        let g_user = username.clone();
        let g_pass = password.clone();
        let g_name = name.to_string();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1000)).await;
            let _ = grant_apollo_client_permissions(
                g_target.clone(),
                port,
                g_user.clone(),
                g_pass.clone(),
                Some(g_name.clone()),
            )
            .await;
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let _ = grant_apollo_client_permissions(g_target, port, g_user, g_pass, Some(g_name))
                .await;
        });

        Ok(ActionResult {
            ok: true,
            message: format!(
                "PIN {} accepted by host {} (Apollo full permissions auto-grant queued)",
                clean_pin, target
            ),
            output: Some(text),
        })
    } else {
        Err(format!("Host rejected PIN (HTTP {}): {}", status, text))
    }
}

/// Zero-browser One-Click Auto-Pair:
/// Spawns `Moonlight --pin <PIN> pair <target>` locally AND submits `<PIN>` to Apollo/Sunshine `/api/pin`!
pub async fn auto_pair_in_app(
    target: String,
    port: u16,
    username: String,
    password: String,
    client_name: String,
) -> Result<AutoPairResult, String> {
    let target = validate_host_target(&target)?;
    let moonlight = find_moonlight_bin()
        .ok_or_else(|| "Moonlight client is not installed on this device".to_string())?;
    let pin = generate_4_digit_pin();

    // 1. Spawn `Moonlight --pin <PIN> pair <target>`
    let mut cmd = build_tokio_cmd(&moonlight, &["--pin", &pin, "pair", &target]);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start Moonlight pairing: {}", e))?;

    // Give Moonlight a moment to open the HTTPS pairing handshake against host :47984/:47989
    tokio::time::sleep(Duration::from_millis(1200)).await;

    // 2. Submit PIN directly to Apollo/Sunshine REST API (retry once if handshake still initializing)
    let mut api_res = submit_host_pin(
        target.clone(),
        port,
        username.clone(),
        password.clone(),
        pin.clone(),
        client_name.clone(),
    )
    .await;

    if api_res.is_err() {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        api_res = submit_host_pin(
            target.clone(),
            port,
            username.clone(),
            password.clone(),
            pin.clone(),
            client_name.clone(),
        )
        .await;
    }

    // 3. Wait for Moonlight pair process to complete
    let ml_out = tokio::time::timeout(Duration::from_secs(18), child.wait_with_output()).await;
    let (ml_ok, ml_text) = match ml_out {
        Ok(Ok(o)) => {
            let combined = format!(
                "{}\n{}",
                String::from_utf8_lossy(&o.stdout).trim(),
                String::from_utf8_lossy(&o.stderr).trim()
            )
            .trim()
            .to_string();
            (o.status.success(), combined)
        }
        Ok(Err(e)) => (false, format!("Moonlight pair wait error: {}", e)),
        Err(_) => (false, "Moonlight pair timed out after 18s".to_string()),
    };

    match api_res {
        Ok(api) => Ok(AutoPairResult {
            ok: ml_ok && api.ok,
            pin,
            message: if ml_ok {
                format!("Auto-paired cleanly with {} inside TailStream!", target)
            } else {
                format!(
                    "Host accepted PIN, but Moonlight returned non-zero: {}",
                    ml_text
                )
            },
            moonlight_output: ml_text,
            api_response: api.output.unwrap_or(api.message),
        }),
        Err(api_err) => Ok(AutoPairResult {
            ok: false,
            pin,
            message: format!(
                "Could not submit PIN to host API automatically: {}",
                api_err
            ),
            moonlight_output: ml_text,
            api_response: api_err,
        }),
    }
}

pub async fn unpair_host_client(
    target: String,
    port: u16,
    username: String,
    password: String,
    uuid: String,
) -> Result<ActionResult, String> {
    let base = host_base_url(&target, port)?;
    let client = build_host_http_client()?;
    let resp = client
        .post(format!("{}/api/clients/unpair", base))
        .basic_auth(&username, Some(&password))
        .json(&json!({ "uuid": uuid }))
        .send()
        .await
        .map_err(|e| format!("Failed to unpair client: {}", e))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if status.is_success() {
        Ok(ActionResult {
            ok: true,
            message: "Unpaired client successfully".to_string(),
            output: Some(text),
        })
    } else {
        Err(format!("Unpair failed (HTTP {}): {}", status, text))
    }
}

pub async fn set_host_remote_api_access(
    target: String,
    port: u16,
    username: String,
    password: String,
    allow_tailscale: bool,
) -> Result<ActionResult, String> {
    let base = host_base_url(&target, port)?;
    let client = build_host_http_client()?;

    let current: Value = client
        .get(format!("{}/api/config", base))
        .basic_auth(&username, Some(&password))
        .send()
        .await
        .map_err(|e| format!("Failed to read host config: {}", e))?
        .json()
        .await
        .map_err(|e| format!("Invalid config JSON: {}", e))?;

    let mut map = current
        .as_object()
        .cloned()
        .ok_or_else(|| "Unexpected host config JSON format".to_string())?;
    let mode = if allow_tailscale { "wan" } else { "pc" };
    map.insert("origin_web_ui_allowed".to_string(), Value::String(mode.to_string()));

    let resp = client
        .post(format!("{}/api/config", base))
        .basic_auth(&username, Some(&password))
        .json(&Value::Object(map))
        .send()
        .await
        .map_err(|e| format!("Failed to save host config: {}", e))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if status.is_success() {
        Ok(ActionResult {
            ok: true,
            message: format!(
                "Updated `origin_web_ui_allowed` to '{}' (restart host service to take effect)",
                mode
            ),
            output: Some(text),
        })
    } else {
        Err(format!("Config update failed (HTTP {}): {}", status, text))
    }
}

pub async fn restart_host_via_api(
    target: String,
    port: u16,
    username: String,
    password: String,
) -> Result<ActionResult, String> {
    let base = host_base_url(&target, port)?;
    let client = build_host_http_client()?;
    let resp = client
        .post(format!("{}/api/restart", base))
        .basic_auth(&username, Some(&password))
        .send()
        .await
        .map_err(|e| format!("Failed to trigger restart via API: {}", e))?;

    if resp.status().is_success() {
        Ok(ActionResult {
            ok: true,
            message: format!("Triggered Apollo/Sunshine restart on {}", target),
            output: None,
        })
    } else {
        let code = resp.status();
        let body = resp.text().await.unwrap_or_default();
        Err(format!("Restart API returned HTTP {}: {}", code, body))
    }
}

pub async fn fetch_moonlight_apps(target: String) -> Result<Vec<String>, String> {
    let target = validate_host_target(&target)?;
    let bin = find_moonlight_bin()
        .ok_or_else(|| "Moonlight client is not installed on this device".to_string())?;
    let out = run_cmd(&bin, &["list", &target], 12).await?;
    if !out.success() {
        return Err(format!(
            "Moonlight list failed (is this host paired?): {}",
            out.combined()
        ));
    }
    Ok(parse_moonlight_list_output(&out.stdout))
}

pub async fn tailscale_login_with_authkey(auth_key: String) -> Result<ActionResult, String> {
    let key = auth_key.trim();
    if !key.starts_with("tskey-") {
        return Err("Tailscale AuthKey should start with 'tskey-'".to_string());
    }
    let bin = find_tailscale_bin()
        .ok_or_else(|| "Official Tailscale CLI not found on this machine".to_string())?;

    #[cfg(target_os = "macos")]
    {
        let _ = run_cmd("open", &["-a", "Tailscale"], 5).await;
    }

    let arg = format!("--authkey={}", key);
    let out = run_cmd(&bin, &["up", &arg], 30).await?;
    if out.success() {
        Ok(ActionResult {
            ok: true,
            message: "Logged in and connected Tailscale silently via AuthKey".to_string(),
            output: None,
        })
    } else {
        Err(format!("Tailscale AuthKey login failed: {}", out.combined()))
    }
}

/// Opens Tailscale login directly inside an embedded TailStream WebView window (no external browser).
pub async fn open_tailscale_in_app_login(app: AppHandle) -> Result<ActionResult, String> {
    let mut auth_url = "https://login.tailscale.com/".to_string();

    if let Some(bin) = find_tailscale_bin() {
        #[cfg(target_os = "macos")]
        {
            let _ = run_cmd("open", &["-a", "Tailscale"], 4).await;
        }
        if let Ok(status) = run_cmd(&bin, &["status", "--json"], 6).await {
            if let Ok(val) = serde_json::from_str::<Value>(&status.stdout) {
                if let Some(url) = val.get("AuthURL").and_then(|v| v.as_str()) {
                    if url.starts_with("https://") {
                        auth_url = url.to_string();
                    }
                }
            }
        }
    }

    let parsed = auth_url
        .parse()
        .map_err(|e| format!("Invalid Tailscale AuthURL: {}", e))?;

    if let Some(existing) = app.get_webview_window("tailscale-login") {
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(ActionResult {
            ok: true,
            message: "Focused existing in-app Tailscale login window".to_string(),
            output: Some(auth_url),
        });
    }

    WebviewWindowBuilder::new(&app, "tailscale-login", WebviewUrl::External(parsed))
        .title("TailStream — Tailscale Login")
        .inner_size(520.0, 720.0)
        .center()
        .build()
        .map_err(|e| format!("Failed to open in-app Tailscale login window: {}", e))?;

    Ok(ActionResult {
        ok: true,
        message: "Opened Tailscale login directly inside TailStream".to_string(),
        output: Some(auth_url),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_apollo_sunshine_apps_and_clients() {
        let apps_val = json!({
            "apps": [
                { "name": "Desktop", "cmd": "", "output_name": "" },
                { "name": "Virtual Display", "cmd": "", "output_name": "SudoVDA" }
            ]
        });
        let apps = parse_apps_json(&apps_val);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[1].name, "Virtual Display");

        let clients_val = json!({
            "named_certs": [
                { "uuid": "abc-123", "name": "Ryan MacBook Pro" }
            ]
        });
        let clients = parse_clients_json(&clients_val);
        assert_eq!(clients.len(), 1);
        assert_eq!(clients[0].uuid, "abc-123");
    }

    #[test]
    fn parses_moonlight_list_stdout() {
        let raw = "Redirecting log output to /tmp/Moonlight-1.log\nDesktop\nVirtual Display\nSteam\n";
        let apps = parse_moonlight_list_output(raw);
        assert_eq!(apps, vec!["Desktop", "Virtual Display", "Steam"]);
    }

    #[test]
    fn builds_apollo_permission_update_payload_preserving_fields() {
        let item = json!({
            "uuid": "client-uuid-1",
            "name": "TailStream Mac",
            "display_mode": "2560x1600x60",
            "perm": 0x0300_0000_u32,
            "enable_legacy_ordering": true,
            "allow_client_commands": true,
            "always_use_virtual_display": true
        });
        let payload = build_apollo_client_update_payload(&item, APOLLO_PERM_ALL).unwrap();
        assert_eq!(payload["uuid"], "client-uuid-1");
        assert_eq!(payload["name"], "TailStream Mac");
        assert_eq!(payload["always_use_virtual_display"], true);
        assert_eq!(payload["perm"], 0x071F_1F00_u32);
        assert_ne!(APOLLO_PERM_ALL & APOLLO_PERM_LAUNCH, 0);
        assert_eq!(payload["do"], json!([]));
        assert_eq!(payload["undo"], json!([]));
    }
}
