mod actions;
mod deployer;
mod diagnostics;
mod host_api;
mod models;
mod network;
mod storage;
mod utils;

use models::{
    ActionResult, AppConfig, AppRole, AutoPairResult, DeployRequest, DeploySummary,
    HostConsoleSnapshot, HostEngine, HostProfile, PingResult, PortProbeResult,
    StreamLaunchRequest, SystemSnapshot,
};
use tauri::AppHandle;

#[tauri::command]
async fn get_system_snapshot() -> SystemSnapshot {
    diagnostics::collect_snapshot().await
}

#[tauri::command]
async fn run_tailscale_ping(target: String, count: Option<u32>) -> Result<PingResult, String> {
    network::tailscale_ping(&target, count.unwrap_or(3)).await
}

#[tauri::command]
async fn probe_host_ports(target: String) -> Result<PortProbeResult, String> {
    network::probe_streaming_ports(&target).await
}

#[tauri::command]
async fn run_one_click_deploy(app: AppHandle, request: DeployRequest) -> DeploySummary {
    deployer::run_deploy_pipeline(app, request).await
}

#[tauri::command]
async fn launch_stream(request: StreamLaunchRequest) -> Result<ActionResult, String> {
    actions::launch_moonlight_stream(request).await
}

#[tauri::command]
async fn pair_host(ip: String, pin: Option<String>) -> Result<ActionResult, String> {
    actions::launch_moonlight_pair(&ip, pin).await
}

#[tauri::command]
async fn open_moonlight() -> Result<ActionResult, String> {
    actions::open_moonlight_app().await
}

#[tauri::command]
async fn kill_moonlight() -> Result<ActionResult, String> {
    actions::force_kill_moonlight().await
}

#[tauri::command]
async fn set_tailscale_state(up: bool) -> Result<ActionResult, String> {
    actions::tailscale_set_state(up).await
}

#[tauri::command]
async fn restart_host(engine: HostEngine) -> Result<ActionResult, String> {
    actions::restart_host_service(engine).await
}

#[tauri::command]
async fn run_quick_fix(app: AppHandle, action_id: String) -> Result<ActionResult, String> {
    actions::apply_quick_fix(&app, &action_id).await
}

#[tauri::command]
fn get_proxy_bypass_rules() -> String {
    actions::get_proxy_bypass_rules()
}

// --- In-App Native Apollo/Sunshine & Tailscale Auth Integration (Zero External Browser) ---

#[tauri::command]
async fn inspect_host_console(
    target: String,
    port: u16,
    username: String,
    password: String,
) -> Result<HostConsoleSnapshot, String> {
    host_api::inspect_host_console(target, port, username, password).await
}

#[tauri::command]
async fn init_or_update_host_credentials(
    target: String,
    port: u16,
    current_username: String,
    current_password: String,
    new_username: String,
    new_password: String,
) -> Result<ActionResult, String> {
    host_api::init_or_update_host_credentials(
        target,
        port,
        current_username,
        current_password,
        new_username,
        new_password,
    )
    .await
}

#[tauri::command]
async fn submit_host_pin(
    target: String,
    port: u16,
    username: String,
    password: String,
    pin: String,
    client_name: String,
) -> Result<ActionResult, String> {
    host_api::submit_host_pin(target, port, username, password, pin, client_name).await
}

#[tauri::command]
async fn auto_pair_in_app(
    target: String,
    port: u16,
    username: String,
    password: String,
    client_name: String,
) -> Result<AutoPairResult, String> {
    host_api::auto_pair_in_app(target, port, username, password, client_name).await
}

#[tauri::command]
async fn unpair_host_client(
    target: String,
    port: u16,
    username: String,
    password: String,
    uuid: String,
) -> Result<ActionResult, String> {
    host_api::unpair_host_client(target, port, username, password, uuid).await
}

#[tauri::command]
async fn set_host_remote_api_access(
    target: String,
    port: u16,
    username: String,
    password: String,
    allow_tailscale: bool,
) -> Result<ActionResult, String> {
    host_api::set_host_remote_api_access(target, port, username, password, allow_tailscale).await
}

#[tauri::command]
async fn restart_host_via_api(
    target: String,
    port: u16,
    username: String,
    password: String,
) -> Result<ActionResult, String> {
    host_api::restart_host_via_api(target, port, username, password).await
}

#[tauri::command]
async fn fetch_moonlight_apps(target: String) -> Result<Vec<String>, String> {
    host_api::fetch_moonlight_apps(target).await
}

#[tauri::command]
async fn tailscale_login_with_authkey(auth_key: String) -> Result<ActionResult, String> {
    host_api::tailscale_login_with_authkey(auth_key).await
}

#[tauri::command]
async fn open_tailscale_in_app_login(app: AppHandle) -> Result<ActionResult, String> {
    host_api::open_tailscale_in_app_login(app).await
}

// --- Persistent Config & Host Profiles ---

#[tauri::command]
fn get_app_config(app: AppHandle) -> Result<AppConfig, String> {
    storage::load_config(&app)
}

#[tauri::command]
fn update_app_preferences(
    app: AppHandle,
    language: Option<String>,
    role: Option<AppRole>,
    preferred_engine: Option<HostEngine>,
) -> Result<AppConfig, String> {
    storage::update_preferences(&app, language, role, preferred_engine)
}

#[tauri::command]
fn upsert_host_profile(app: AppHandle, profile: HostProfile) -> Result<AppConfig, String> {
    storage::upsert_host(&app, profile)
}

#[tauri::command]
fn delete_host_profile(app: AppHandle, host_id: String) -> Result<AppConfig, String> {
    storage::delete_host(&app, &host_id)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            get_system_snapshot,
            run_tailscale_ping,
            probe_host_ports,
            run_one_click_deploy,
            launch_stream,
            pair_host,
            open_moonlight,
            kill_moonlight,
            set_tailscale_state,
            restart_host,
            run_quick_fix,
            get_proxy_bypass_rules,
            inspect_host_console,
            init_or_update_host_credentials,
            submit_host_pin,
            auto_pair_in_app,
            unpair_host_client,
            set_host_remote_api_access,
            restart_host_via_api,
            fetch_moonlight_apps,
            tailscale_login_with_authkey,
            open_tailscale_in_app_login,
            get_app_config,
            update_app_preferences,
            upsert_host_profile,
            delete_host_profile
        ])
        .run(tauri::generate_context!())
        .expect("error while running TailStream application");
}
