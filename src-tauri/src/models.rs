use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AppRole {
    Client,
    Host,
    Dual,
}

impl Default for AppRole {
    fn default() -> Self {
        #[cfg(target_os = "windows")]
        {
            AppRole::Host
        }
        #[cfg(not(target_os = "windows"))]
        {
            AppRole::Client
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HostEngine {
    Apollo,
    Sunshine,
}

impl Default for HostEngine {
    fn default() -> Self {
        #[cfg(target_os = "windows")]
        {
            HostEngine::Apollo
        }
        #[cfg(not(target_os = "windows"))]
        {
            HostEngine::Sunshine
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Ok,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SoftwareStatus {
    pub installed: bool,
    pub running: bool,
    pub version: Option<String>,
    pub path: Option<String>,
    pub pid: Option<u32>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TailscalePeer {
    pub id: String,
    pub host_name: String,
    pub dns_name: String,
    pub os: String,
    pub ip: String,
    pub online: bool,
    pub active: bool,
    pub cur_addr: String,
    pub relay: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleInfo {
    pub installed: bool,
    pub cli_path: Option<String>,
    pub version: Option<String>,
    pub backend_state: String,
    pub self_ip: Option<String>,
    pub self_host_name: Option<String>,
    pub self_dns_name: Option<String>,
    #[serde(default)]
    pub local_interface_ips: Vec<String>,
    pub online: bool,
    pub has_system_100_route: bool,
    pub ferry_detected: bool,
    pub ferry_tsnet_conflict: bool,
    pub proxy_tun_detected: bool,
    pub proxy_tun_detail: Option<String>,
    pub peers: Vec<TailscalePeer>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WindowsHostHealth {
    pub winget_installed: bool,
    pub sudovda_installed: bool,
    pub vdd_installed: bool,
    pub virtual_display_detail: Option<String>,
    pub firewall_ok: bool,
    pub firewall_detail: Option<String>,
    pub ac_sleep_disabled: bool,
    pub power_detail: Option<String>,
    pub host_service_name: Option<String>,
    pub host_service_running: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MacHostHealth {
    pub brew_installed: bool,
    pub brew_path: Option<String>,
    pub sunshine_service_running: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticItem {
    pub id: String,
    pub severity: Severity,
    pub title_zh: String,
    pub title_en: String,
    pub detail_zh: String,
    pub detail_en: String,
    pub fix_hint_zh: Option<String>,
    pub fix_hint_en: Option<String>,
    pub quick_action: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemSnapshot {
    pub os: String,
    pub arch: String,
    pub hostname: String,
    #[serde(default)]
    pub local_host_names: Vec<String>,
    pub timestamp: String,
    pub tailscale: TailscaleInfo,
    pub moonlight: SoftwareStatus,
    pub apollo: SoftwareStatus,
    pub sunshine: SoftwareStatus,
    pub windows_host: Option<WindowsHostHealth>,
    pub mac_host: Option<MacHostHealth>,
    pub diagnostics: Vec<DiagnosticItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PingHop {
    pub line: String,
    pub mode: String,
    pub via: String,
    pub latency_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PingResult {
    pub target: String,
    pub ok: bool,
    pub is_direct: bool,
    pub summary: String,
    pub avg_latency_ms: Option<f64>,
    pub hops: Vec<PingHop>,
    pub raw_output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortStatus {
    pub port: u16,
    pub label: String,
    pub open: bool,
    pub latency_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortProbeResult {
    pub target: String,
    pub ports: Vec<PortStatus>,
    pub reachable_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostProfile {
    pub id: String,
    pub name: String,
    pub ip: String,
    pub os: String,
    pub engine: HostEngine,
    pub app_name: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub video_codec: String,
    pub display_mode: String,
    #[serde(default = "default_api_port")]
    pub api_port: u16,
    #[serde(default)]
    pub api_username: String,
    pub favorite: bool,
    pub notes: String,
}

fn default_api_port() -> u16 {
    47990
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostAppItem {
    pub name: String,
    pub cmd: String,
    pub output_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedClientItem {
    pub uuid: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostConsoleSnapshot {
    pub target: String,
    pub port: u16,
    pub reachable: bool,
    pub authenticated: bool,
    pub needs_initial_setup: bool,
    pub host_name: Option<String>,
    pub origin_web_ui_allowed: Option<String>,
    pub apps: Vec<HostAppItem>,
    pub clients: Vec<PairedClientItem>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoPairResult {
    pub ok: bool,
    pub pin: String,
    pub message: String,
    pub moonlight_output: String,
    pub api_response: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub language: String,
    pub role: AppRole,
    pub preferred_engine: HostEngine,
    pub hosts: Vec<HostProfile>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            language: "zh".to_string(),
            role: AppRole::default(),
            preferred_engine: HostEngine::default(),
            hosts: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeployRequest {
    pub role: AppRole,
    pub host_engine: HostEngine,
    pub install_tailscale: bool,
    pub start_tailscale: bool,
    pub install_moonlight: bool,
    pub install_host: bool,
    pub install_vdd_for_sunshine: bool,
    pub configure_firewall: bool,
    pub disable_ac_sleep: bool,
    pub backup_existing_sunshine: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeployStepEvent {
    pub step_id: String,
    pub status: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeployLogEvent {
    pub level: String,
    pub line: String,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeploySummary {
    pub ok: bool,
    pub completed_steps: Vec<String>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionResult {
    pub ok: bool,
    pub message: String,
    pub output: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamLaunchRequest {
    pub ip: String,
    pub app_name: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub video_codec: String,
    pub display_mode: String,
}
