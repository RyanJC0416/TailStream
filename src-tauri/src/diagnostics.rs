use crate::models::{
    DiagnosticItem, MacHostHealth, Severity, SoftwareStatus, SystemSnapshot, TailscaleInfo,
    TailscalePeer, WindowsHostHealth,
};
use crate::utils::{
    find_moonlight_bin, find_sunshine_bin, find_tailscale_bin, run_cmd,
};
#[cfg(target_os = "macos")]
use crate::utils::{file_exists, find_brew_bin};
#[cfg(target_os = "windows")]
use crate::utils::{find_apollo_bin, find_in_path};
use chrono::Local;
use serde_json::Value;

pub fn parse_tailscale_status_json(raw: &str, info: &mut TailscaleInfo) {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return;
    };

    if let Some(v) = val.get("Version").and_then(|v| v.as_str()) {
        if info.version.is_none() {
            info.version = Some(v.split('-').next().unwrap_or(v).to_string());
        }
    }
    if let Some(state) = val.get("BackendState").and_then(|v| v.as_str()) {
        info.backend_state = state.to_string();
    }
    if let Some(ips) = val.get("TailscaleIPs").and_then(|v| v.as_array()) {
        if let Some(ipv4) = ips
            .iter()
            .filter_map(|x| x.as_str())
            .find(|ip| ip.contains('.'))
        {
            info.self_ip = Some(ipv4.to_string());
        }
    }

    if let Some(self_obj) = val.get("Self") {
        info.self_host_name = self_obj
            .get("HostName")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        info.self_dns_name = self_obj
            .get("DNSName")
            .and_then(|v| v.as_str())
            .map(|s| s.trim_end_matches('.').to_string());
        info.online = self_obj
            .get("Online")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if info.self_ip.is_none() {
            if let Some(ips) = self_obj.get("TailscaleIPs").and_then(|v| v.as_array()) {
                info.self_ip = ips
                    .iter()
                    .filter_map(|x| x.as_str())
                    .find(|ip| ip.contains('.'))
                    .map(|s| s.to_string());
            }
        }
    }

    if let Some(peers_map) = val.get("Peer").and_then(|v| v.as_object()) {
        let mut peers = Vec::new();
        for (key, p) in peers_map {
            let ip = p
                .get("TailscaleIPs")
                .and_then(|v| v.as_array())
                .and_then(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str())
                        .find(|ip| ip.contains('.'))
                })
                .unwrap_or_default()
                .to_string();
            if ip.is_empty() {
                continue;
            }
            let id = p
                .get("ID")
                .and_then(|v| v.as_str())
                .unwrap_or(key)
                .to_string();
            let host_name = p
                .get("HostName")
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown")
                .to_string();
            let dns_name = p
                .get("DNSName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim_end_matches('.')
                .to_string();
            let os = p
                .get("OS")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string();
            let online = p.get("Online").and_then(|v| v.as_bool()).unwrap_or(false);
            let active = p.get("Active").and_then(|v| v.as_bool()).unwrap_or(false);
            let cur_addr = p
                .get("CurAddr")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let relay = p
                .get("Relay")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            peers.push(TailscalePeer {
                id,
                host_name,
                dns_name,
                os,
                ip,
                online,
                active,
                cur_addr,
                relay,
            });
        }
        peers.sort_by(|a, b| {
            b.online
                .cmp(&a.online)
                .then_with(|| a.host_name.to_lowercase().cmp(&b.host_name.to_lowercase()))
        });
        info.peers = peers;
    }
}

pub fn analyze_network_tables(
    ifconfig_or_ip: &str,
    routes: &str,
) -> (bool, bool, Option<String>) {
    let has_100_iface = ifconfig_or_ip.contains("inet 100.")
        || ifconfig_or_ip.contains("100.64.")
        || ifconfig_or_ip
            .lines()
            .any(|l| l.contains("100.") && (l.contains("IPv4") || l.contains("inet ")));

    let has_100_route = routes.lines().any(|line| {
        let t = line.trim();
        t.starts_with("100.64")
            || t.starts_with("100.")
            || t.contains("100.64.0.0")
    });

    let has_system_100 = has_100_iface || has_100_route;

    let mut proxy_hits = Vec::new();
    if ifconfig_or_ip.contains("198.18.0.") || routes.contains("198.18.0.") {
        proxy_hits.push("Fake-IP TUN (198.18.0.x)");
    }
    if routes.lines().any(|l| {
        let t = l.trim();
        t.starts_with("64/2") && l.contains("utun")
    }) {
        proxy_hits.push("Route 64/2 via proxy utun (overlaps 100.64.0.0/10)");
    }

    let proxy_detected = !proxy_hits.is_empty();
    let proxy_detail = if proxy_detected {
        Some(proxy_hits.join("; "))
    } else {
        None
    };

    (has_system_100, proxy_detected, proxy_detail)
}

async fn get_hostname() -> String {
    if let Ok(out) = run_cmd("hostname", &[], 5).await {
        let h = out.stdout.trim();
        if !h.is_empty() {
            return h.to_string();
        }
    }
    "unknown-host".to_string()
}

async fn get_local_host_names() -> Vec<String> {
    let mut names = Vec::new();
    #[cfg(target_os = "macos")]
    {
        let (computer, local) = tokio::join!(
            run_cmd("/usr/sbin/scutil", &["--get", "ComputerName"], 3),
            run_cmd("/usr/sbin/scutil", &["--get", "LocalHostName"], 3)
        );
        for res in [computer, local].into_iter().flatten() {
            let name = res.stdout.trim();
            if res.success() && !name.is_empty() && !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        }
    }
    #[cfg(target_os = "windows")]
    if let Ok(name) = std::env::var("COMPUTERNAME") {
        if !name.trim().is_empty() { names.push(name); }
    }
    names
}

fn local_ipv4_addresses(raw: &str) -> Vec<String> {
    let mut addresses: Vec<String> = raw.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            if line.trim_start().starts_with("inet ") {
                parts.next();
                parts.next()
            } else {
                // Windows Get-NetIPAddress table has InterfaceAlias followed by IPAddress.
                parts.last()
            }
        })
        .filter_map(|s| s.parse::<std::net::Ipv4Addr>().ok())
        .map(|ip| ip.to_string()).collect();
    addresses.sort();
    addresses.dedup();
    addresses
}

async fn inspect_tailscale() -> TailscaleInfo {
    let mut info = TailscaleInfo {
        backend_state: "NotInstalled".to_string(),
        ..Default::default()
    };

    if let Some(bin) = find_tailscale_bin() {
        info.installed = true;
        info.cli_path = Some(bin.clone());

        if let Ok(ver) = run_cmd(&bin, &["version"], 5).await {
            if let Some(first) = ver.stdout.lines().next() {
                let trimmed = first.trim();
                if !trimmed.is_empty() {
                    info.version = Some(trimmed.to_string());
                }
            }
        }

        if let Ok(status) = run_cmd(&bin, &["status", "--json"], 8).await {
            if !status.stdout.trim().is_empty() {
                parse_tailscale_status_json(&status.stdout, &mut info);
            } else if status.stderr.contains("stopped") {
                info.backend_state = "Stopped".to_string();
            }
        }
    }

    // Check system interfaces, routes, proxy TUN, and macOS Ferry built-in tsnet
    #[cfg(target_os = "macos")]
    {
        let ifcfg = run_cmd("ifconfig", &[], 5)
            .await
            .map(|o| o.stdout)
            .unwrap_or_default();
        let routes = run_cmd("netstat", &["-rn", "-f", "inet"], 5)
            .await
            .map(|o| o.stdout)
            .unwrap_or_default();

        info.local_interface_ips = local_ipv4_addresses(&ifcfg);
        let (has_100, proxy_detected, proxy_detail) = analyze_network_tables(&ifcfg, &routes);
        info.has_system_100_route = has_100;
        info.proxy_tun_detected = proxy_detected;
        info.proxy_tun_detail = proxy_detail;

        if let Ok(ps) = run_cmd("pgrep", &["-fl", "Ferry"], 4).await {
            if ps.success() && !ps.stdout.trim().is_empty() {
                info.ferry_detected = true;
                if !info.has_system_100_route || info.backend_state != "Running" {
                    info.ferry_tsnet_conflict = true;
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let ipcfg = run_cmd(
            "powershell",
            &[
                "-NoProfile",
                "-Command",
                "Get-NetIPAddress -AddressFamily IPv4 | Select-Object InterfaceAlias,IPAddress | Format-Table -AutoSize | Out-String",
            ],
            8,
        )
        .await
        .map(|o| o.stdout)
        .unwrap_or_default();
        let routes = run_cmd("route", &["print", "-4"], 8)
            .await
            .map(|o| o.stdout)
            .unwrap_or_default();

        info.local_interface_ips = local_ipv4_addresses(&ipcfg);
        let (has_100, proxy_detected, proxy_detail) = analyze_network_tables(&ipcfg, &routes);
        info.has_system_100_route = has_100;
        info.proxy_tun_detected = proxy_detected;
        info.proxy_tun_detail = proxy_detail;
    }

    info
}

async fn inspect_moonlight() -> SoftwareStatus {
    let mut st = SoftwareStatus::default();
    if let Some(bin) = find_moonlight_bin() {
        st.installed = true;
        st.path = Some(bin.clone());

        #[cfg(target_os = "macos")]
        {
            if let Ok(ver) = run_cmd(
                "defaults",
                &[
                    "read",
                    "/Applications/Moonlight.app/Contents/Info",
                    "CFBundleShortVersionString",
                ],
                4,
            )
            .await
            {
                if ver.success() && !ver.stdout.trim().is_empty() {
                    st.version = Some(ver.stdout.trim().to_string());
                }
            }
            if let Ok(pg) = run_cmd("pgrep", &["-x", "Moonlight"], 4).await {
                if pg.success() {
                    if let Some(pid_str) = pg.stdout.lines().next() {
                        st.running = true;
                        st.pid = pid_str.trim().parse::<u32>().ok();
                    }
                }
            }
        }

        #[cfg(target_os = "windows")]
        {
            if let Ok(ver) = run_cmd(
                "powershell",
                &[
                    "-NoProfile",
                    "-Command",
                    &format!(
                        "(Get-Item '{}').VersionInfo.ProductVersion",
                        bin.replace('\'', "''")
                    ),
                ],
                5,
            )
            .await
            {
                let v = ver.stdout.trim();
                if !v.is_empty() {
                    st.version = Some(v.to_string());
                }
            }
            if let Ok(ps) = run_cmd(
                "powershell",
                &[
                    "-NoProfile",
                    "-Command",
                    "Get-Process Moonlight -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Id",
                ],
                5,
            )
            .await
            {
                if let Ok(pid) = ps.stdout.trim().parse::<u32>() {
                    st.running = true;
                    st.pid = Some(pid);
                }
            }
        }
    }
    st
}

async fn inspect_apollo() -> SoftwareStatus {
    let mut st = SoftwareStatus::default();
    #[cfg(target_os = "windows")]
    {
        if let Some(bin) = find_apollo_bin() {
            st.installed = true;
            st.path = Some(bin.clone());
            if let Ok(ver) = run_cmd(
                "powershell",
                &[
                    "-NoProfile",
                    "-Command",
                    &format!(
                        "(Get-Item '{}').VersionInfo.ProductVersion",
                        bin.replace('\'', "''")
                    ),
                ],
                5,
            )
            .await
            {
                let v = ver.stdout.trim();
                if !v.is_empty() {
                    st.version = Some(v.to_string());
                }
            }
            if let Ok(ps) = run_cmd(
                "powershell",
                &[
                    "-NoProfile",
                    "-Command",
                    r#"$svc = Get-CimInstance Win32_Service -Filter "Name='ApolloService'" -ErrorAction SilentlyContinue; if ($svc -and $svc.State -eq 'Running' -and $svc.ProcessId -gt 0) { $svc.ProcessId } else { Get-Process apollo,sunshine -ErrorAction SilentlyContinue | Where-Object { $_.Path -like '*\\Apollo\\*' } | Select-Object -First 1 -ExpandProperty Id }"#,
                ],
                5,
            )
            .await
            {
                if let Ok(pid) = ps.stdout.trim().parse::<u32>() {
                    st.running = true;
                    st.pid = Some(pid);
                }
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        st.detail = Some("Apollo SudoVDA host is Windows-only; use Sunshine on macOS".to_string());
    }
    st
}

async fn inspect_sunshine() -> SoftwareStatus {
    let mut st = SoftwareStatus::default();
    if let Some(bin) = find_sunshine_bin() {
        st.installed = true;
        st.path = Some(bin.clone());
        // The official macOS app rotates its active host log even on --version.
        // Read the bundle version instead when available.
        #[cfg(target_os = "macos")]
        if bin.contains("/Sunshine.app/Contents/MacOS/") {
            if let Ok(ver) = run_cmd("/usr/libexec/PlistBuddy", &["-c", "Print :CFBundleShortVersionString", "/Applications/Sunshine.app/Contents/Info.plist"], 3).await {
                if ver.success() { st.version = Some(ver.stdout.trim().to_string()); }
            }
        }
        if st.version.is_none() {
        if let Ok(ver) = run_cmd(&bin, &["--version"], 5).await {
            let line = ver.combined().lines().next().unwrap_or("").trim().to_string();
            if !line.is_empty() {
                st.version = Some(line);
            }
        }
        }
        #[cfg(target_os = "macos")]
        {
            if let Ok(pg) = run_cmd("pgrep", &["-ix", "sunshine"], 4).await {
                if pg.success() {
                    st.running = true;
                    st.pid = pg.stdout.lines().next().and_then(|s| s.trim().parse().ok());
                }
            }
        }
        #[cfg(target_os = "windows")]
        {
            if let Ok(ps) = run_cmd(
                "powershell",
                &[
                    "-NoProfile",
                    "-Command",
                    r#"$svc = Get-CimInstance Win32_Service -ErrorAction SilentlyContinue | Where-Object { $_.Name -in @('SunshineService','sunshinesvc','sunshine') -and $_.State -eq 'Running' -and $_.PathName -notlike '*\\Apollo\\*' -and $_.ProcessId -gt 0 } | Select-Object -First 1; if ($svc) { $svc.ProcessId } else { Get-Process sunshine -ErrorAction SilentlyContinue | Where-Object { $_.Path -like '*\\Sunshine\\*' -and $_.Path -notlike '*\\Apollo\\*' } | Select-Object -First 1 -ExpandProperty Id }"#,
                ],
                5,
            )
            .await
            {
                if let Ok(pid) = ps.stdout.trim().parse::<u32>() {
                    st.running = true;
                    st.pid = Some(pid);
                }
            }
        }
    }
    st
}

#[cfg(any(target_os = "windows", test))]
fn parse_powercfg_ac_sleep_index(output: &str) -> Option<u32> {
    let values: Vec<u32> = output.lines().filter_map(|line| {
        let word = line.split_whitespace().last()?;
        let hex = word.strip_prefix("0x").or_else(|| word.strip_prefix("0X"))?;
        (hex.len() == 8).then(|| u32::from_str_radix(hex, 16).ok()).flatten()
    }).collect();
    // Min/max/increment and current AC/DC values. Reject truncated or unrelated output.
    if values.len() >= 5 { values.get(values.len() - 2).copied() } else { None }
}

#[cfg(target_os = "windows")]
async fn inspect_windows_host_health() -> Option<WindowsHostHealth> {
    let mut wh = WindowsHostHealth::default();
    wh.winget_installed = find_in_path("winget.exe").is_some();

    // Virtual display drivers (SudoVDA or Virtual-Display-Driver / IDD)
    if let Ok(pnp) = run_cmd(
        "powershell",
        &[
            "-NoProfile",
            "-Command",
            "Get-PnpDevice -Class Display -ErrorAction SilentlyContinue | Select-Object FriendlyName,Status | Format-Table -HideTableHeaders | Out-String",
        ],
        8,
    )
    .await
    {
        let out = pnp.stdout.trim();
        let lower = out.to_ascii_lowercase();
        if lower.contains("sudomaker") || lower.contains("sudovda") {
            wh.sudovda_installed = true;
        }
        if lower.contains("virtual display") || lower.contains("iddsample") || lower.contains("mtt") {
            wh.vdd_installed = true;
        }
        if !out.is_empty() {
            let names: Vec<&str> = out.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
            wh.virtual_display_detail = Some(names.join(" | "));
        }
    }

    // Host Windows Service (ApolloService / SunshineService / sunshinesvc)
    if let Ok(svc) = run_cmd(
        "powershell",
        &[
            "-NoProfile",
            "-Command",
            "Get-Service -Name ApolloService,SunshineService,sunshinesvc,sunshine -ErrorAction SilentlyContinue | Select-Object -First 1 | ForEach-Object { \"$($_.Name)|$($_.Status)\" }",
        ],
        6,
    )
    .await
    {
        let s = svc.stdout.trim();
        if let Some((name, status)) = s.split_once('|') {
            wh.host_service_name = Some(name.to_string());
            wh.host_service_running = status.eq_ignore_ascii_case("Running");
        }
    }

    // Firewall check for 47989 / Apollo / Sunshine
    if let Ok(fw) = run_cmd(
        "powershell",
        &[
            "-NoProfile",
            "-Command",
            "(Get-NetFirewallRule -Enabled True -Direction Inbound -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -match 'TailStream|Apollo|Sunshine' } | Measure-Object).Count",
        ],
        8,
    )
    .await
    {
        let count = fw.stdout.trim().parse::<u32>().unwrap_or(0);
        wh.firewall_ok = count > 0;
        wh.firewall_detail = Some(format!("{} matching inbound firewall rule(s)", count));
    }

    // Power AC Sleep timeout check (0x00000000 means Never)
    if let Ok(pwr) = run_cmd(
        "powercfg",
        &["/query", "SCHEME_CURRENT", "SUB_SLEEP", "STANDBYIDLE"],
        6,
    )
    .await
    {
        if pwr.success() {
            if let Some(seconds) = parse_powercfg_ac_sleep_index(&pwr.stdout) {
                wh.ac_sleep_disabled = seconds == 0;
                wh.power_detail = Some(format!("AC standby timeout: {} s", seconds));
            }
        }
    }

    Some(wh)
}

#[cfg(not(target_os = "windows"))]
async fn inspect_windows_host_health() -> Option<WindowsHostHealth> {
    None
}

#[cfg(target_os = "macos")]
async fn inspect_mac_host_health(sunshine: &SoftwareStatus) -> Option<MacHostHealth> {
    let brew = find_brew_bin();
    Some(MacHostHealth {
        brew_installed: brew.is_some(),
        brew_path: brew,
        sunshine_service_running: sunshine.running,
    })
}

#[cfg(not(target_os = "macos"))]
async fn inspect_mac_host_health(_sunshine: &SoftwareStatus) -> Option<MacHostHealth> {
    None
}

pub fn build_diagnostics(
    os: &str,
    tailscale: &TailscaleInfo,
    moonlight: &SoftwareStatus,
    apollo: &SoftwareStatus,
    sunshine: &SoftwareStatus,
    windows_host: &Option<WindowsHostHealth>,
) -> Vec<DiagnosticItem> {
    let mut items = Vec::new();

    // 1. External system Tailscale status (optional in v2 since built-in tsnet works standalone)
    if !tailscale.installed {
        items.push(DiagnosticItem {
            id: "tailscale_missing".into(),
            severity: Severity::Info,
            title_zh: "未安装外部系统版 Tailscale（非必需）".into(),
            title_en: "External system Tailscale not installed (optional)".into(),
            detail_zh: "TailStream v2 已内置独立 tsnet 组网引擎，无需安装外部 Tailscale 即可直连远程设备。".into(),
            detail_en: "TailStream v2 includes a built-in tsnet engine; external Tailscale is optional.".into(),
            fix_hint_zh: None,
            fix_hint_en: None,
            quick_action: None,
        });
    } else if tailscale.backend_state != "Running" {
        items.push(DiagnosticItem {
            id: "tailscale_stopped".into(),
            severity: Severity::Info,
            title_zh: format!("外部系统版 Tailscale 已停止（{} · 不影响内置组网）", tailscale.backend_state),
            title_en: format!("External Tailscale stopped ({} · built-in tsnet works standalone)", tailscale.backend_state),
            detail_zh: "TailStream 内置 tsnet 独立运行，无需开启外部系统版 Tailscale 也能直连配对和串流。".into(),
            detail_en: "TailStream's built-in tsnet operates independently without external Tailscale.".into(),
            fix_hint_zh: None,
            fix_hint_en: None,
            quick_action: None,
        });
    } else {
        items.push(DiagnosticItem {
            id: "tailscale_ok".into(),
            severity: Severity::Ok,
            title_zh: format!(
                "官方 Tailscale 运行正常（{}）",
                tailscale.self_ip.as_deref().unwrap_or("在线")
            ),
            title_en: format!(
                "Official Tailscale is running ({})",
                tailscale.self_ip.as_deref().unwrap_or("online")
            ),
            detail_zh: format!(
                "已发现 {} 台同网段设备，系统级 100.x 路由{}。",
                tailscale.peers.len(),
                if tailscale.has_system_100_route {
                    "正常"
                } else {
                    "待确认"
                }
            ),
            detail_en: format!(
                "{} tailnet peer(s) discovered; system 100.x route {}.",
                tailscale.peers.len(),
                if tailscale.has_system_100_route {
                    "active"
                } else {
                    "pending"
                }
            ),
            fix_hint_zh: None,
            fix_hint_en: None,
            quick_action: None,
        });
    }

    // 2. Ferry coexistence check (macOS): TailStream v2 uses isolated built-in tsnet,
    // so Ferry controlling this Mac coexists cleanly with zero port or routing conflict!
    if tailscale.ferry_detected {
        items.push(DiagnosticItem {
            id: "ferry_coexist_ok".into(),
            severity: Severity::Ok,
            title_zh: "Ferry 远程操控本机完全兼容（运行中）".into(),
            title_en: "Ferry remote control of this Mac is fully compatible (running)".into(),
            detail_zh: "FerryHelper 正常运行；TailStream v2 使用独立内置 tsnet 与 Moonlight 协议栈，不占用 5900/22 端口，不改动系统路由，与 Ferry 双向完全共存。".into(),
            detail_en: "FerryHelper is active. TailStream v2 runs an isolated built-in tsnet & Moonlight stack without touching ports 5900/22 or OS routes.".into(),
            fix_hint_zh: None,
            fix_hint_en: None,
            quick_action: None,
        });
    }

    // 3. Proxy TUN hijack detection
    if tailscale.proxy_tun_detected {
        items.push(DiagnosticItem {
            id: "proxy_tun_hijack".into(),
            severity: Severity::Warn,
            title_zh: "检测到代理 TUN 虚拟网卡（198.18.x / 64/2），可能劫持 Tailscale 直连".into(),
            title_en: "Proxy TUN adapter (198.18.x) detected — may hijack Tailscale direct P2P".into(),
            detail_zh: format!(
                "检测到 {}。若代理未放行 100.64.0.0/10 及 UDP 打洞，会导致串流不通或被迫走 DERP 高延迟中继。",
                tailscale.proxy_tun_detail.as_deref().unwrap_or("代理 TUN")
            ),
            detail_en: format!(
                "Detected {}. Without bypassing 100.64.0.0/10 and UDP hole-punching, streaming may fail or fall back to high-latency DERP relay.",
                tailscale.proxy_tun_detail.as_deref().unwrap_or("Proxy TUN")
            ),
            fix_hint_zh: Some("关闭代理 TUN 模式，或在「全链路排障」中一键复制 Clash/Surge 放行规则。".into()),
            fix_hint_en: Some("Disable proxy TUN mode or copy the Clash/Surge bypass rules in Doctor.".into()),
            quick_action: Some("copy_proxy_rules".into()),
        });
    }

    // 4. Built-in Moonlight player (always available in TailStream v2; external Moonlight is optional)
    items.push(DiagnosticItem {
        id: "moonlight_builtin_ok".into(),
        severity: Severity::Ok,
        title_zh: if moonlight.installed {
            format!(
                "内置 Moonlight 播放器已就绪（另检测到外部 Moonlight {}）",
                moonlight.version.as_deref().unwrap_or("")
            )
        } else {
            "内置 Moonlight 协议与 WebCodecs 播放器已就绪（无需外部 Moonlight）".into()
        },
        title_en: if moonlight.installed {
            format!(
                "Built-in Moonlight player ready (external Moonlight {} also present)",
                moonlight.version.as_deref().unwrap_or("")
            )
        } else {
            "Built-in Moonlight protocol & WebCodecs player ready (no external Moonlight needed)".into()
        },
        detail_zh: "直接在 TailStream 窗口内完成配对、读取主机应用与硬解远程桌面控制。".into(),
        detail_en: "Handles pairing, app listing, and hardware-decoded remote control directly inside TailStream.".into(),
        fix_hint_zh: None,
        fix_hint_en: None,
        quick_action: None,
    });

    // 5. Host engine & headless readiness
    if os == "windows" {
        if apollo.installed && sunshine.installed {
            items.push(DiagnosticItem {
                id: "dual_host_conflict".into(),
                severity: Severity::Warn,
                title_zh: "同时检测到 Apollo 与 Sunshine，存在 47989/47990 端口冲突风险".into(),
                title_en: "Both Apollo and Sunshine installed — port 47989/47990 conflict risk".into(),
                detail_zh: "Apollo 与原版 Sunshine 共用默认串流端口，同时运行会导致服务无法监听或配对失败。".into(),
                detail_en: "Apollo and Sunshine share default ports; running both simultaneously breaks binding and pairing.".into(),
                fix_hint_zh: Some("建议保留 Apollo，并在「一键部署」中自动备份并卸载原版 Sunshine。".into()),
                fix_hint_en: Some("Keep Apollo and let One-Click Deploy back up and remove legacy Sunshine.".into()),
                quick_action: Some("go_deploy".into()),
            });
        }

        if let Some(wh) = windows_host {
            if apollo.installed || sunshine.installed {
                if !wh.sudovda_installed && !wh.vdd_installed {
                    items.push(DiagnosticItem {
                        id: "win_no_virtual_display".into(),
                        severity: Severity::Warn,
                        title_zh: "未检测到虚拟显示器驱动（关实体显示器会卡死 Moonlight）".into(),
                        title_en: "No virtual display driver detected (turning off monitor will freeze Moonlight)".into(),
                        detail_zh: "关闭 DP/HDMI 显示器后 Windows 变为 0 屏幕，DXGI 抓屏会立刻定格。".into(),
                        detail_en: "Powering off a DP/HDMI monitor leaves Windows with 0 active displays and freezes DXGI capture.".into(),
                        fix_hint_zh: Some("推荐通过「一键部署」迁移至 Apollo（自带 SudoVDA）或为 Sunshine 加装 VDD 虚拟屏。".into()),
                        fix_hint_en: Some("Deploy Apollo (bundles SudoVDA) or install Virtual Display Driver (VDD) for Sunshine.".into()),
                        quick_action: Some("go_deploy".into()),
                    });
                } else {
                    items.push(DiagnosticItem {
                        id: "win_vdd_ok".into(),
                        severity: Severity::Ok,
                        title_zh: if wh.sudovda_installed {
                            "虚拟显示器驱动正常（Apollo SudoVDA）".into()
                        } else {
                            "虚拟显示器驱动正常（VDD）".into()
                        },
                        title_en: if wh.sudovda_installed {
                            "Virtual display ready (Apollo SudoVDA)".into()
                        } else {
                            "Virtual display ready (VDD)".into()
                        },
                        detail_zh: "支持关闭实体显示器稳定串流，不卡顿不黑屏。".into(),
                        detail_en: "Headless streaming supported even when physical monitor is powered off.".into(),
                        fix_hint_zh: None,
                        fix_hint_en: None,
                        quick_action: None,
                    });
                }

                if !wh.firewall_ok {
                    items.push(DiagnosticItem {
                        id: "win_firewall_missing".into(),
                        severity: Severity::Warn,
                        title_zh: "未检测到 Apollo/Sunshine 入站防火墙放行规则".into(),
                        title_en: "No inbound Windows Firewall rule found for Apollo/Sunshine".into(),
                        detail_zh: "Tailscale 网卡常被 Windows 归类为公用网络，缺少放行规则会导致连接超时。".into(),
                        detail_en: "Windows often marks Tailscale as Public network, blocking streaming ports without explicit rules.".into(),
                        fix_hint_zh: Some("点击右侧按钮一键放行 TCP 47984/47989/48010 与 UDP 47998-48010。".into()),
                        fix_hint_en: Some("Click Quick Fix to add Private+Public inbound firewall rules.".into()),
                        quick_action: Some("fix_firewall".into()),
                    });
                }

                if wh.power_detail.is_some() && !wh.ac_sleep_disabled {
                    items.push(DiagnosticItem {
                        id: "win_ac_sleep_enabled".into(),
                        severity: Severity::Warn,
                        title_zh: "Windows 接通电源时仍允许自动睡眠".into(),
                        title_en: "Windows AC automatic sleep is still enabled".into(),
                        detail_zh: "关屏后若主机进入睡眠，Tailscale 与 Apollo 将一起掉线，远程无法唤醒。".into(),
                        detail_en: "If the host enters sleep after monitor-off, Tailscale and Apollo will go offline.".into(),
                        fix_hint_zh: Some("点击右侧按钮将 AC 睡眠与休眠设为从不（0）。".into()),
                        fix_hint_en: Some("Click Quick Fix to set AC standby and hibernate timeouts to Never (0).".into()),
                        quick_action: Some("disable_sleep".into()),
                    });
                }
            }
        }
    } else if os == "macos" && sunshine.installed {
        items.push(DiagnosticItem {
            id: "mac_sunshine_ok".into(),
            severity: Severity::Ok,
            title_zh: "macOS 主机端 Sunshine 已安装".into(),
            title_en: "macOS Host Sunshine installed".into(),
            detail_zh: "请确认已在「系统设置 → 隐私与安全性」中授予 Sunshine 屏幕录制与辅助功能权限。".into(),
            detail_en: "Ensure Screen Recording and Accessibility permissions are granted to Sunshine in System Settings.".into(),
            fix_hint_zh: Some("如需合盖/关屏串流，建议配合 BetterDisplay 或 HDMI 显卡欺骗器。".into()),
            fix_hint_en: Some("For clamshell/screen-off hosting on macOS, pair with BetterDisplay or an HDMI dummy plug.".into()),
            quick_action: Some("open_mac_privacy".into()),
        });
    }

    // Check if /Applications/Ferry.app exists even when not currently running
    #[cfg(target_os = "macos")]
    if file_exists("/Applications/Ferry.app") && !tailscale.ferry_detected {
        items.push(DiagnosticItem {
            id: "ferry_installed_note".into(),
            severity: Severity::Info,
            title_zh: "本机已安装 Ferry（当前未运行，随时可与 TailStream 共存）".into(),
            title_en: "Ferry installed (idle — fully compatible with TailStream)".into(),
            detail_zh: "其他设备通过 Ferry 操控本机时，与 TailStream 控制远程 Windows 互不干扰。".into(),
            detail_en: "Other devices controlling this Mac via Ferry coexist cleanly with TailStream.".into(),
            fix_hint_zh: None,
            fix_hint_en: None,
            quick_action: None,
        });
    }

    items
}

pub async fn collect_snapshot() -> SystemSnapshot {
    let os = std::env::consts::OS.to_string();
    let arch = std::env::consts::ARCH.to_string();

    let (hostname, local_host_names, tailscale, moonlight, apollo, sunshine, windows_host) = tokio::join!(
        get_hostname(),
        get_local_host_names(),
        inspect_tailscale(),
        inspect_moonlight(),
        inspect_apollo(),
        inspect_sunshine(),
        inspect_windows_host_health()
    );

    let mac_host = inspect_mac_host_health(&sunshine).await;
    let diagnostics = build_diagnostics(&os, &tailscale, &moonlight, &apollo, &sunshine, &windows_host);

    SystemSnapshot {
        os,
        arch,
        hostname,
        local_host_names,
        timestamp: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        tailscale,
        moonlight,
        apollo,
        sunshine,
        windows_host,
        mac_host,
        diagnostics,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_powercfg_indices_independent_of_language() {
        let zh = "最小可能的设置: 0x00000000\n最大可能的设置: 0xffffffff\n可能的设置增量: 0x00000001\n当前交流电源设置索引: 0x00000000\n当前直流电源设置索引: 0x00000258";
        let en = "Minimum Possible Setting: 0x00000000\nMaximum Possible Setting: 0xffffffff\nPossible Settings increment: 0x00000001\nCurrent AC Power Setting Index: 0x0000012c\nCurrent DC Power Setting Index: 0x00000000";
        assert_eq!(parse_powercfg_ac_sleep_index(zh), Some(0));
        assert_eq!(parse_powercfg_ac_sleep_index(en), Some(300));
        assert_eq!(parse_powercfg_ac_sleep_index("0x00000000"), None);
    }
    #[test]
    fn extracts_ipv4_interfaces_without_netmask_or_gateway() {
        assert_eq!(local_ipv4_addresses("en0: flags
  inet 192.168.1.5 netmask 0xffffff00 broadcast 192.168.1.255
  inet6 ::1
  inet 100.64.0.2 netmask 0xffffffff
"), vec!["100.64.0.2", "192.168.1.5"]);
        assert_eq!(local_ipv4_addresses("InterfaceAlias IPAddress
Wi-Fi 192.168.1.5
Tailscale 100.64.0.2"), vec!["100.64.0.2", "192.168.1.5"]);
    }

    #[test]
    fn parses_tailscale_json_and_peers() {
        let sample = r#"{
          "Version": "1.106.4-t88274021a",
          "BackendState": "Running",
          "TailscaleIPs": ["100.98.252.103", "fd7a:115c::1"],
          "Self": {
            "HostName": "RyanMBP",
            "DNSName": "ryanmbp.tailb43826.ts.net.",
            "Online": true
          },
          "Peer": {
            "nodekey:abc": {
              "ID": "peer1",
              "HostName": "WorkPC-Win",
              "DNSName": "workpc-win.tailb43826.ts.net.",
              "OS": "windows",
              "TailscaleIPs": ["100.100.10.20"],
              "Online": true,
              "Active": true,
              "CurAddr": "192.168.20.88:41641",
              "Relay": "hkg"
            }
          }
        }"#;

        let mut info = TailscaleInfo::default();
        parse_tailscale_status_json(sample, &mut info);
        assert_eq!(info.backend_state, "Running");
        assert_eq!(info.self_ip.as_deref(), Some("100.98.252.103"));
        assert_eq!(info.peers.len(), 1);
        assert_eq!(info.peers[0].host_name, "WorkPC-Win");
        assert_eq!(info.peers[0].ip, "100.100.10.20");
    }

    #[test]
    fn detects_proxy_tun_and_100_route() {
        let ifcfg = "utun1024: flags=8051\n\tinet 198.18.0.1 --> 198.18.0.1\n";
        let routes = "64/2               198.18.0.1         UGSc             utun1024\n";
        let (has_100, proxy, detail) = analyze_network_tables(ifcfg, routes);
        assert!(!has_100);
        assert!(proxy);
        assert!(detail.unwrap().contains("198.18.0.x"));

        let ifcfg_ok = "utun4: flags=8051\n\tinet 100.98.252.103 --> 100.98.252.103\n";
        let routes_ok = "100.64/10          link#20            UCS              utun4\n";
        let (has_100_ok, proxy_ok, _) = analyze_network_tables(ifcfg_ok, routes_ok);
        assert!(has_100_ok);
        assert!(!proxy_ok);
    }
}
