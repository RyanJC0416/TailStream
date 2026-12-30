mod actions;
mod deployer;
mod diagnostics;
mod host_api;
mod models;
mod network;
mod storage;
mod stream_engine;
mod tsnet_manager;
mod utils;

use models::{
    ActionResult, AppConfig, AppRole, AutoPairResult, DeployRequest, DeploySummary,
    HostConsoleSnapshot, HostEngine, HostProfile, PingResult, PortProbeResult,
    StreamLaunchRequest, SystemSnapshot,
};
use stream_engine::{
    BuiltinAppEntry, BuiltinPairResult, BuiltinStreamSession, BuiltinStreamStartRequest,
    StreamEngine,
};
use tauri::{AppHandle, Manager, RunEvent, State};
use tsnet_manager::{BuiltinTsnetStatus, TsnetManager, TunnelOpenResult};

#[tauri::command]
async fn get_system_snapshot() -> SystemSnapshot {
    diagnostics::collect_snapshot().await
}

#[tauri::command]
async fn run_tailscale_ping(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    target: String,
    count: Option<u32>,
) -> Result<PingResult, String> {
    let c = count.unwrap_or(3);
    // Prefer built-in tsnet ping when running, fall back to system Tailscale CLI
    let st = tsnet.status(&app).await;
    if st.backend_state == "Running" {
        if let Ok(res) = tsnet.ping(&app, &target, c).await {
            return Ok(res);
        }
    }
    network::tailscale_ping(&target, c).await
}

#[tauri::command]
async fn probe_host_ports(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    target: String,
) -> Result<PortProbeResult, String> {
    // If built-in tsnet is active for a 100.x target, open tunnel first and probe via loopback
    if target.trim().starts_with("100.") {
        let st = tsnet.status(&app).await;
        if st.backend_state == "Running" {
            if let Ok(t) = tsnet.open_tunnel(&app, target.trim()).await {
                if t.ok {
                    let mut res = network::probe_streaming_ports(&t.local_ip).await?;
                    res.target = target;
                    return Ok(res);
                }
            }
        }
    }
    network::probe_streaming_ports(&target).await
}

// --- Built-in tsnet Mesh Commands (Zero External Tailscale Required) ---

#[tauri::command]
async fn tsnet_status(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
) -> Result<BuiltinTsnetStatus, String> {
    Ok(tsnet.status(&app).await)
}

#[tauri::command]
async fn tsnet_start(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    auth_key: Option<String>,
    hostname: Option<String>,
) -> Result<BuiltinTsnetStatus, String> {
    tsnet.start(&app, auth_key, hostname).await
}

#[tauri::command]
async fn tsnet_login_window(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
) -> Result<ActionResult, String> {
    tsnet.start_and_open_login_window(&app).await
}

#[tauri::command]
async fn tsnet_logout(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
) -> Result<ActionResult, String> {
    tsnet.logout(&app).await
}

#[tauri::command]
async fn tsnet_open_tunnel(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    target_ip: String,
) -> Result<TunnelOpenResult, String> {
    tsnet.open_tunnel(&app, &target_ip).await
}

#[tauri::command]
async fn tsnet_close_tunnel(app: AppHandle, tsnet: State<'_, TsnetManager>) -> Result<(), String> {
    tsnet.close_tunnel(&app).await
}

#[tauri::command]
async fn tsnet_set_host_bridge(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    enabled: bool,
) -> Result<ActionResult, String> {
    tsnet.set_host_bridge(&app, enabled).await
}

// --- Built-in Moonlight Streaming & Pairing Engine (Zero External Moonlight Required) ---

#[tauri::command]
fn builtin_is_paired(app: AppHandle, target_ip: String) -> bool {
    stream_engine::is_host_paired(&app, &target_ip)
}

#[tauri::command]
fn builtin_paired_hosts(app: AppHandle) -> Vec<String> {
    stream_engine::list_paired_host_keys(&app)
}

#[tauri::command]
fn builtin_unpair_local(app: AppHandle, target_ip: String) -> Result<ActionResult, String> {
    stream_engine::unpair_local_host(&app, &target_ip)
}

#[tauri::command]
async fn builtin_pair_host(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    target_ip: String,
    use_tsnet: bool,
    api_port: Option<u16>,
    api_username: Option<String>,
    api_password: Option<String>,
    client_name: Option<String>,
) -> Result<BuiltinPairResult, String> {
    let auto_creds = match (api_username, api_password) {
        (Some(u), Some(p)) if !u.trim().is_empty() && !p.is_empty() => Some((
            api_port.unwrap_or(47990),
            u,
            p,
            client_name.unwrap_or_else(|| "TailStream".to_string()),
        )),
        _ => None,
    };
    stream_engine::pair_host_builtin(app, &tsnet, target_ip, use_tsnet, auto_creds).await
}

#[tauri::command]
async fn builtin_list_apps(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    target_ip: String,
    use_tsnet: bool,
) -> Result<Vec<BuiltinAppEntry>, String> {
    stream_engine::list_apps_builtin(&app, &tsnet, &target_ip, use_tsnet).await
}

#[tauri::command]
async fn builtin_start_stream(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    engine: State<'_, StreamEngine>,
    request: BuiltinStreamStartRequest,
) -> Result<BuiltinStreamSession, String> {
    stream_engine::start_builtin_stream(app, &tsnet, &engine, request).await
}

#[tauri::command]
async fn builtin_stop_stream(engine: State<'_, StreamEngine>) -> Result<(), String> {
    engine.stop_active().await;
    Ok(())
}

// --- Host Deployment, Fallback & System Tuning ---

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

// --- In-App Native Apollo/Sunshine API (routes via built-in tsnet when remote) ---

#[tauri::command]
async fn inspect_host_console(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    target: String,
    port: u16,
    username: String,
    password: String,
) -> Result<HostConsoleSnapshot, String> {
    let mut connect = target.clone();
    if target.trim().starts_with("100.") {
        let st = tsnet.status(&app).await;
        if st.backend_state == "Running" {
            if let Ok(t) = tsnet.open_tunnel(&app, target.trim()).await {
                if t.ok {
                    connect = t.local_ip;
                }
            }
        }
    }
    let mut res = host_api::inspect_host_console(connect, port, username, password).await?;
    res.target = target;
    Ok(res)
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
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    target: String,
    port: u16,
    username: String,
    password: String,
    pin: String,
    client_name: String,
) -> Result<ActionResult, String> {
    let mut connect = target.clone();
    if target.trim().starts_with("100.") {
        let st = tsnet.status(&app).await;
        if st.backend_state == "Running" {
            if let Ok(t) = tsnet.open_tunnel(&app, target.trim()).await {
                if t.ok {
                    connect = t.local_ip;
                }
            }
        }
    }
    host_api::submit_host_pin(connect, port, username, password, pin, client_name).await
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
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    target: String,
    port: u16,
    username: String,
    password: String,
    uuid: String,
) -> Result<ActionResult, String> {
    let mut connect = target.clone();
    if target.trim().starts_with("100.") {
        let st = tsnet.status(&app).await;
        if st.backend_state == "Running" {
            if let Ok(t) = tsnet.open_tunnel(&app, target.trim()).await {
                if t.ok {
                    connect = t.local_ip;
                }
            }
        }
    }
    host_api::unpair_host_client(connect, port, username, password, uuid).await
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
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    target: String,
    port: u16,
    username: String,
    password: String,
) -> Result<ActionResult, String> {
    let mut connect = target.clone();
    if target.trim().starts_with("100.") {
        let st = tsnet.status(&app).await;
        if st.backend_state == "Running" {
            if let Ok(t) = tsnet.open_tunnel(&app, target.trim()).await {
                if t.ok {
                    connect = t.local_ip;
                }
            }
        }
    }
    host_api::restart_host_via_api(connect, port, username, password).await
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
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(TsnetManager::new())
        .manage(StreamEngine::new())
        .invoke_handler(tauri::generate_handler![
            get_system_snapshot,
            run_tailscale_ping,
            probe_host_ports,
            tsnet_status,
            tsnet_start,
            tsnet_login_window,
            tsnet_logout,
            tsnet_open_tunnel,
            tsnet_close_tunnel,
            tsnet_set_host_bridge,
            builtin_is_paired,
            builtin_paired_hosts,
            builtin_unpair_local,
            builtin_pair_host,
            builtin_list_apps,
            builtin_start_stream,
            builtin_stop_stream,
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
        .build(tauri::generate_context!())
        .expect("error while building TailStream application");

    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            let tsnet = handle.state::<TsnetManager>();
            let engine = handle.state::<StreamEngine>();
            tauri::async_runtime::block_on(async {
                engine.stop_active().await;
                tsnet.shutdown().await;
            });
        }
    });
}
