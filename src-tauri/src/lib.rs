mod actions;
mod deployer;
mod diagnostics;
mod host_api;
mod models;
mod network;
mod storage;
mod stream_engine;
mod tsnet_manager;
mod telemetry;
mod utils;

use models::{
    ActionResult, AppConfig, AppRole, AutoPairResult, DeployRequest, DeploySummary,
    HostConsoleSnapshot, HostEngine, HostProfile, PingResult, PortProbeResult,
    StreamLaunchRequest, SystemSnapshot,
};
use stream_engine::{
    ActiveStreamWindowInfo, BuiltinAppEntry, BuiltinPairResult, BuiltinStreamSession,
    BuiltinStreamStartRequest, MacInputPermissions, MouseLockResult, StreamEngine,
};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder};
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
    engine: State<'_, StreamEngine>,
    target: String,
) -> Result<PortProbeResult, String> {
    let _operation = engine.try_host_operation()?;
    let (connect, _, offset) = stream_engine::resolve_connect_address(&app, &tsnet, &target, true).await?;
    let mut res = network::probe_streaming_ports_offset(&connect, offset).await?;
    res.target = target;
    Ok(res)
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
    engine: State<'_, StreamEngine>,
    auth_key: Option<String>,
    hostname: Option<String>,
) -> Result<BuiltinTsnetStatus, String> {
    let _operation = engine.try_host_operation()?;
    tsnet.start(&app, auth_key, hostname).await
}

#[tauri::command]
async fn tsnet_login_window(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    engine: State<'_, StreamEngine>,
) -> Result<ActionResult, String> {
    let _operation = engine.try_host_operation()?;
    tsnet.start_and_open_login_window(&app).await
}

#[tauri::command]
async fn tsnet_logout(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    engine: State<'_, StreamEngine>,
) -> Result<ActionResult, String> {
    let _operation = engine.try_host_operation()?;
    tsnet.logout(&app).await
}

#[tauri::command]
async fn tsnet_open_tunnel(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    engine: State<'_, StreamEngine>,
    target_ip: String,
) -> Result<TunnelOpenResult, String> {
    let _operation = engine.try_host_operation()?;
    tsnet.open_tunnel(&app, &target_ip).await
}

#[tauri::command]
async fn tsnet_close_tunnel(app: AppHandle, tsnet: State<'_, TsnetManager>, engine: State<'_, StreamEngine>) -> Result<(), String> {
    let _operation = engine.try_host_operation()?;
    tsnet.close_tunnel(&app).await
}

#[tauri::command]
async fn tsnet_set_host_bridge(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    engine: State<'_, StreamEngine>,
    enabled: bool,
) -> Result<ActionResult, String> {
    let _operation = engine.try_host_operation()?;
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
    engine: State<'_, StreamEngine>,
    target_ip: String,
    use_tsnet: bool,
    api_port: Option<u16>,
    api_username: Option<String>,
    api_password: Option<String>,
    client_name: Option<String>,
) -> Result<BuiltinPairResult, String> {
    let _operation = engine.try_host_operation()?;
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
    engine: State<'_, StreamEngine>,
    target_ip: String,
    use_tsnet: bool,
    include_covers: Option<bool>,
) -> Result<Vec<BuiltinAppEntry>, String> {
    let _operation = engine.try_host_operation()?;
    stream_engine::list_apps_builtin(&app, &tsnet, &target_ip, use_tsnet, include_covers.unwrap_or(true)).await
}

#[tauri::command]
async fn grant_apollo_permissions(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    engine: State<'_, StreamEngine>,
    target_ip: String,
    use_tsnet: bool,
    api_port: Option<u16>,
    api_username: String,
    api_password: String,
) -> Result<ActionResult, String> {
    let _operation = engine.try_host_operation()?;
    stream_engine::grant_apollo_permissions_builtin(
        &app,
        &tsnet,
        &target_ip,
        use_tsnet,
        api_port.unwrap_or(47990),
        api_username,
        api_password,
    )
    .await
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

// WebKit may still have display-link callbacks queued while a media view closes.
// Keep one stream WebView for the lifetime of the app; unmount its player and
// hide the window instead of destroying a native WebView mid-render.
struct WindowLifecycle {
    transition: tokio::sync::Mutex<()>,
    exiting: AtomicBool,
    exit_ready: AtomicBool,
}

impl WindowLifecycle {
    fn new() -> Self {
        Self {
            transition: tokio::sync::Mutex::new(()),
            exiting: AtomicBool::new(false),
            exit_ready: AtomicBool::new(false),
        }
    }
}

fn reset_stream_window(app: &AppHandle, show_main: bool) {
    if let Some(win) = app.get_webview_window("stream") {
        let _ = win.emit("stream-window-meta", Option::<ActiveStreamWindowInfo>::None);
        if win.is_fullscreen().unwrap_or(false) {
            let _ = win.set_fullscreen(false);
        }
        let _ = win.hide();
        telemetry::record("stream_window_hidden", serde_json::json!({}));
    }
    if show_main {
        if let Some(main) = app.get_webview_window("main") {
            let _ = main.show();
            let _ = main.set_focus();
        }
    }
}

async fn close_stream_window(app: &AppHandle, quit_remote_app: bool) {
    let windows = app.state::<WindowLifecycle>();
    let _transition = windows.transition.lock().await;
    let engine = app.state::<StreamEngine>();
    engine.stop_active(Some(app), quit_remote_app).await;
    reset_stream_window(app, !windows.exiting.load(Ordering::SeqCst));
}

fn request_app_shutdown(app: AppHandle) {
    let windows = app.state::<WindowLifecycle>();
    if windows.exiting.swap(true, Ordering::SeqCst) { return; }
    telemetry::record("app_exit_requested", serde_json::json!({}));
    if let Some(main) = app.get_webview_window("main") { let _ = main.hide(); }
    if let Some(stream) = app.get_webview_window("stream") { let _ = stream.hide(); }
    tauri::async_runtime::spawn(async move {
        close_stream_window(&app, true).await;
        app.state::<TsnetManager>().shutdown().await;
        // The player is detached and both native windows hidden. Allow queued
        // WebKit display callbacks to settle before terminating the app.
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        telemetry::record("app_exit_ready", serde_json::json!({}));
        app.state::<WindowLifecycle>().exit_ready.store(true, Ordering::SeqCst);
        app.exit(0);
    });
}

#[tauri::command]
async fn builtin_stop_stream(
    app: AppHandle,
    quit_remote_app: Option<bool>,
) -> Result<(), String> {
    close_stream_window(&app, quit_remote_app.unwrap_or(true)).await;
    Ok(())
}

#[tauri::command]
async fn builtin_resize_stream(
    app: AppHandle,
    tsnet: State<'_, TsnetManager>,
    engine: State<'_, StreamEngine>,
    width: u32,
    height: u32,
) -> Result<BuiltinStreamSession, String> {
    stream_engine::resize_builtin_stream(app, &tsnet, &engine, width, height).await
}

#[tauri::command]
fn builtin_record_viewer_metrics(
    engine: State<'_, StreamEngine>,
    session_id: u64,
    first_frame_ms: Option<u64>,
    rendered_fps: u32,
    decoded_frames: u64,
    dropped_frames: u64,
    decode_queue: u32,
) {
    if engine.current_generation() == session_id {
        telemetry::record("viewer_metrics", serde_json::json!({
            "session_id":session_id,"first_frame_ms":first_frame_ms,
            "rendered_fps":rendered_fps,"decoded_frames":decoded_frames,
            "dropped_frames":dropped_frames,"decode_queue":decode_queue
        }));
    }
}

#[tauri::command]
fn builtin_set_swap_cmd(engine: State<'_, StreamEngine>, swap: bool) {
    engine.set_swap_cmd_to_ctrl(swap);
}

#[tauri::command]
async fn builtin_open_stream_window(
    app: AppHandle,
    engine: State<'_, StreamEngine>,
    session: BuiltinStreamSession,
    host_label: String,
    lang: String,
    is_mac_client: bool,
    adaptive_resolution: Option<bool>,
) -> Result<(), String> {
    let windows = app.state::<WindowLifecycle>();
    let _transition = windows.transition.lock().await;
    if windows.exiting.load(Ordering::SeqCst) {
        return Err("TailStream is shutting down".to_string());
    }
    let title = format!("TailStream — {} ({})", host_label, session.app_title);
    let meta = ActiveStreamWindowInfo {
        session,
        host_label,
        lang,
        is_mac_client,
        adaptive_resolution: adaptive_resolution.unwrap_or(false),
    };
    engine.set_window_meta(Some(meta.clone())).await;

    if let Some(existing) = app.get_webview_window("stream") {
        existing.set_title(&title).map_err(|e| e.to_string())?;
        existing.emit("stream-window-meta", Some(meta)).map_err(|e| e.to_string())?;
        existing.show().map_err(|e| e.to_string())?;
        let _ = existing.unminimize();
        let _ = existing.set_focus();
        #[cfg(target_os = "windows")]
        if let Some(view) = app.get_webview_window("stream") { let _ = view.as_ref().set_focus(); }
        telemetry::record("stream_window_reused", serde_json::json!({}));
        return Ok(());
    }

    WebviewWindowBuilder::new(&app, "stream", WebviewUrl::App("index.html".into()))
        .title(&title)
        .inner_size(1280.0, 720.0)
        .min_inner_size(800.0, 500.0)
        .center()
        .focused(true)
        .initialization_script("window.__TAILSTREAM_VIEW__ = 'stream';")
        .build()
        .map_err(|e| format!("Failed opening remote stream window: {}", e))?;
    #[cfg(target_os = "windows")]
    if let Some(view) = app.get_webview_window("stream") { let _ = view.as_ref().set_focus(); }
    telemetry::record("stream_window_created", serde_json::json!({}));

    Ok(())
}

#[tauri::command]
async fn builtin_get_active_stream(
    engine: State<'_, StreamEngine>,
) -> Result<Option<ActiveStreamWindowInfo>, String> {
    Ok(engine.get_window_meta().await)
}

#[tauri::command]
fn builtin_focus_stream_window(app: AppHandle) -> Result<bool, String> {
    if let Some(stream_win) = app.get_webview_window("stream") {
        let _ = stream_win.show();
        let _ = stream_win.unminimize();
        let _ = stream_win.set_focus();
        #[cfg(target_os = "windows")]
        if let Some(view) = app.get_webview_window("stream") { let _ = view.as_ref().set_focus(); }
        Ok(true)
    } else {
        Ok(false)
    }
}

#[tauri::command]
fn builtin_toggle_stream_fullscreen(app: AppHandle) -> Result<bool, String> {
    let win = app
        .get_webview_window("stream")
        .or_else(|| app.get_webview_window("main"))
        .ok_or_else(|| "Stream window not found".to_string())?;
    let next = !win.is_fullscreen().unwrap_or(false);
    win.set_fullscreen(next)
        .map_err(|e| format!("Failed toggling native fullscreen: {}", e))?;
    Ok(next)
}

#[tauri::command]
fn builtin_set_mouse_lock(
    app: AppHandle,
    engine: State<'_, StreamEngine>,
    locked: bool,
) -> Result<MouseLockResult, String> {
    engine.set_mouse_lock(&app, locked)
}

#[tauri::command]
fn check_macos_input_permissions() -> MacInputPermissions {
    StreamEngine::check_macos_input_permissions()
}

#[tauri::command]
async fn open_accessibility_settings(app: AppHandle) -> Result<ActionResult, String> {
    #[cfg(target_os = "macos")]
    {
        // MUST execute on the macOS AppKit main thread so TCC pops the native authorization
        // alert AND automatically registers TailStream into Accessibility & Input Monitoring!
        let (tx, rx) = tokio::sync::oneshot::channel::<MacInputPermissions>();
        let _ = app.run_on_main_thread(move || {
            let _ = StreamEngine::prompt_macos_input_permissions();
            let perm = StreamEngine::check_macos_input_permissions();
            let _ = tx.send(perm);
        });
        let perm = rx.await.unwrap_or(MacInputPermissions {
            accessibility: false,
            post_event: false,
            input_monitoring: false,
        });
        if !perm.accessibility || !perm.input_monitoring {
            tokio::time::sleep(std::time::Duration::from_millis(450)).await;
            // Open whichever privacy pane is still missing: Accessibility first, then Input Monitoring!
            let url = if !perm.accessibility {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            } else {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent"
            };
            let _ = utils::run_cmd("open", &[url], 5).await;
        }
        return Ok(ActionResult {
            ok: true,
            message: if perm.accessibility && perm.input_monitoring {
                "TailStream 已拥有「辅助功能 + 输入监控」完整权限，游戏模式可全键独占拦截截屏与 Snipaste".to_string()
            } else if !perm.accessibility {
                format!(
                    "已向 macOS 发起权限申请（ax={} post={} listen={}），已打开「辅助功能 / 系统与 App 保护覆盖」，点 + 添加 TailStream 即可",
                    perm.accessibility, perm.post_event, perm.input_monitoring
                )
            } else {
                format!(
                    "已拥有「辅助功能」，还需授权「输入监控」（ax={} post={} listen={}），已为你打开「输入监控」页，点 + 添加或勾选 TailStream 后重启一次生效",
                    perm.accessibility, perm.post_event, perm.input_monitoring
                )
            },
            output: None,
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Ok(ActionResult {
            ok: true,
            message: "Windows 游戏模式无需额外权限即可拦截 Alt+Tab / Win 键".to_string(),
            output: None,
        })
    }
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
    engine: State<'_, StreamEngine>,
    target: String,
    port: u16,
    username: String,
    password: String,
) -> Result<HostConsoleSnapshot, String> {
    let _operation = engine.try_host_operation()?;
    let (connect, _, offset) = stream_engine::resolve_connect_address(&app, &tsnet, &target, true).await?;
    let port = stream_engine::mapped_api_port(port, offset)?;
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
    engine: State<'_, StreamEngine>,
    target: String,
    port: u16,
    username: String,
    password: String,
    pin: String,
    client_name: String,
) -> Result<ActionResult, String> {
    let _operation = engine.try_host_operation()?;
    let (connect, _, offset) = stream_engine::resolve_connect_address(&app, &tsnet, &target, true).await?;
    let port = stream_engine::mapped_api_port(port, offset)?;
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
    engine: State<'_, StreamEngine>,
    target: String,
    port: u16,
    username: String,
    password: String,
    uuid: String,
) -> Result<ActionResult, String> {
    let _operation = engine.try_host_operation()?;
    let (connect, _, offset) = stream_engine::resolve_connect_address(&app, &tsnet, &target, true).await?;
    let port = stream_engine::mapped_api_port(port, offset)?;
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
    engine: State<'_, StreamEngine>,
    target: String,
    port: u16,
    username: String,
    password: String,
) -> Result<ActionResult, String> {
    let _operation = engine.try_host_operation()?;
    let (connect, _, offset) = stream_engine::resolve_connect_address(&app, &tsnet, &target, true).await?;
    let port = stream_engine::mapped_api_port(port, offset)?;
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

#[cfg(target_os = "windows")]
const WINDOWS_TRAY_ID: &str = "tailstream-background";

#[cfg(target_os = "windows")]
fn show_main_from_tray(app: &AppHandle) {
    if app.state::<WindowLifecycle>().exiting.load(Ordering::SeqCst) { return; }
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.show();
        let _ = main.unminimize();
        let _ = main.set_focus();
        telemetry::record("tray_open_main", serde_json::json!({}));
    }
}

#[cfg(target_os = "windows")]
fn setup_windows_tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    let open = MenuItem::with_id(app, "tailstream-open", "打开 TailStream / Open", true, None::<&str>)?;
    let exit = MenuItem::with_id(app, "tailstream-exit", "退出（停止被控） / Exit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &exit])?;
    let mut tray = TrayIconBuilder::with_id(WINDOWS_TRAY_ID)
        .tooltip("TailStream — 后台运行 / Running")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "tailstream-open" => show_main_from_tray(app),
            "tailstream-exit" => request_app_shutdown(app.clone()),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(event, TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
                | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }) {
                show_main_from_tray(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(TsnetManager::new())
        .manage(StreamEngine::new())
        .manage(WindowLifecycle::new())
        .setup(|app| {
            if let Ok(path) = app.path().app_log_dir() {
                telemetry::init(path);
                telemetry::record("app_started", serde_json::json!({}));
            }
            #[cfg(target_os = "windows")]
            if let Err(err) = setup_windows_tray(app) {
                // Keep the app usable if Explorer's notification area is not ready.
                // The close handler then minimizes instead of hiding.
                telemetry::record("tray_setup_failed", serde_json::json!({"error":err.to_string()}));
            }
            Ok(())
        })
        .on_window_event(move |window, event| match event {
            tauri::WindowEvent::Focused(false) => {
                let has_stream_win = window.app_handle().get_webview_window("stream")
                    .and_then(|win| win.is_visible().ok()).unwrap_or(false);
                if window.label() == "stream" || (!has_stream_win && window.label() == "main") {
                    if let Some(eng) = window.app_handle().try_state::<StreamEngine>() {
                        eng.release_mouse_lock_sync(window.app_handle());
                    }
                }
            }
            tauri::WindowEvent::CloseRequested { api, .. } => {
                if window.label() == "stream" {
                    api.prevent_close();
                    let app_handle = window.app_handle().clone();
                    let engine = app_handle.state::<StreamEngine>();
                    engine.release_mouse_lock_sync(&app_handle);
                    telemetry::record("stream_close_requested", serde_json::json!({"active":engine.has_active_stream()}));
                    if engine.has_active_stream() {
                        let _ = window.emit("stream-close-requested", true);
                    } else {
                        tauri::async_runtime::spawn(async move {
                            close_stream_window(&app_handle, true).await;
                        });
                    }
                } else if window.label() == "main" {
                    api.prevent_close();
                    #[cfg(target_os = "windows")]
                    {
                        // The host bridge belongs to the application, not to its
                        // visible window. Keep it running until explicit tray Exit.
                        let app = window.app_handle();
                        if app.tray_by_id(WINDOWS_TRAY_ID).is_some() {
                            if window.hide().is_ok() {
                                telemetry::record("main_hidden_to_tray", serde_json::json!({}));
                            } else {
                                let _ = window.minimize();
                            }
                        } else {
                            let _ = window.minimize();
                            telemetry::record("main_minimized_tray_unavailable", serde_json::json!({}));
                        }
                    }
                    #[cfg(not(target_os = "windows"))]
                    request_app_shutdown(window.app_handle().clone());
                }
            }
            _ => {}
        })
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
            grant_apollo_permissions,
            builtin_start_stream,
            builtin_resize_stream,
            builtin_set_swap_cmd,
            builtin_stop_stream,
            builtin_record_viewer_metrics,
            builtin_open_stream_window,
            builtin_get_active_stream,
            builtin_focus_stream_window,
            builtin_toggle_stream_fullscreen,
            builtin_set_mouse_lock,
            check_macos_input_permissions,
            open_accessibility_settings,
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
        if let RunEvent::ExitRequested { api, .. } = event {
            if !handle.state::<WindowLifecycle>().exit_ready.load(Ordering::SeqCst) {
                api.prevent_exit();
                request_app_shutdown(handle.clone());
            }
        }
    });
}
