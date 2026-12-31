import { invoke } from "@tauri-apps/api/core";
import { listen, UnlistenFn } from "@tauri-apps/api/event";
import {
  ActionResult,
  ActiveStreamWindowInfo,
  AppConfig,
  AppRole,
  AutoPairResult,
  BuiltinAppEntry,
  BuiltinPairResult,
  BuiltinStreamSession,
  BuiltinStreamStartRequest,
  BuiltinTsnetStatus,
  DeployLogEvent,
  DeployRequest,
  DeployStepEvent,
  DeploySummary,
  EscHoldEvent,
  HostConsoleSnapshot,
  HostEngine,
  HostProfile,
  MacInputPermissions,
  MouseLockResult,
  PairPinEvent,
  PingResult,
  PortProbeResult,
  StreamLaunchRequest,
  SystemSnapshot,
} from "./types";

export const api = {
  getSystemSnapshot: () => invoke<SystemSnapshot>("get_system_snapshot"),
  runTailscalePing: (target: string, count = 3) =>
    invoke<PingResult>("run_tailscale_ping", { target, count }),
  probeHostPorts: (target: string) =>
    invoke<PortProbeResult>("probe_host_ports", { target }),

  // Built-in tsnet (zero external Tailscale)
  tsnetStatus: () => invoke<BuiltinTsnetStatus>("tsnet_status"),
  tsnetStart: (authKey?: string, hostname?: string) =>
    invoke<BuiltinTsnetStatus>("tsnet_start", {
      authKey: authKey || null,
      hostname: hostname || null,
    }),
  tsnetLoginWindow: () => invoke<ActionResult>("tsnet_login_window"),
  tsnetLogout: () => invoke<ActionResult>("tsnet_logout"),
  tsnetSetHostBridge: (enabled: boolean) =>
    invoke<ActionResult>("tsnet_set_host_bridge", { enabled }),

  // Built-in pure-Rust Moonlight Engine (zero external Moonlight)
  builtinIsPaired: (targetIp: string) =>
    invoke<boolean>("builtin_is_paired", { targetIp }),
  builtinPairedHosts: () => invoke<string[]>("builtin_paired_hosts"),
  builtinUnpairLocal: (targetIp: string) =>
    invoke<ActionResult>("builtin_unpair_local", { targetIp }),
  builtinPairHost: (params: {
    targetIp: string;
    useTsnet: boolean;
    apiPort?: number;
    apiUsername?: string;
    apiPassword?: string;
    clientName?: string;
  }) => invoke<BuiltinPairResult>("builtin_pair_host", params),
  builtinListApps: (targetIp: string, useTsnet: boolean, includeCovers = true) =>
    invoke<BuiltinAppEntry[]>("builtin_list_apps", { targetIp, useTsnet, includeCovers }),
  grantApolloPermissions: (params: {
    targetIp: string;
    useTsnet: boolean;
    apiPort?: number;
    apiUsername: string;
    apiPassword: string;
  }) => invoke<ActionResult>("grant_apollo_permissions", params),
  builtinStartStream: (request: BuiltinStreamStartRequest) =>
    invoke<BuiltinStreamSession>("builtin_start_stream", { request }),
  builtinResizeStream: (width: number, height: number) =>
    invoke<BuiltinStreamSession>("builtin_resize_stream", { width, height }),
  builtinSetSwapCmd: (swap: boolean) =>
    invoke<void>("builtin_set_swap_cmd", { swap }),
  builtinRecordViewerMetrics: (metrics: { sessionId: number; firstFrameMs?: number; renderedFps: number; decodedFrames: number; droppedFrames: number; decodeQueue: number }) =>
    invoke<void>("builtin_record_viewer_metrics", metrics),
  builtinStopStream: (quitRemoteApp = true) =>
    invoke<void>("builtin_stop_stream", { quitRemoteApp }),
  builtinOpenStreamWindow: (params: {
    session: BuiltinStreamSession;
    hostLabel: string;
    lang: string;
    isMacClient: boolean;
    adaptiveResolution?: boolean;
  }) => invoke<void>("builtin_open_stream_window", params),
  builtinGetActiveStream: () =>
    invoke<ActiveStreamWindowInfo | null>("builtin_get_active_stream"),
  builtinFocusStreamWindow: () => invoke<boolean>("builtin_focus_stream_window"),
  builtinToggleStreamFullscreen: () => invoke<boolean>("builtin_toggle_stream_fullscreen"),
  builtinSetMouseLock: (locked: boolean) =>
    invoke<MouseLockResult>("builtin_set_mouse_lock", { locked }),
  checkMacosInputPermissions: () =>
    invoke<MacInputPermissions>("check_macos_input_permissions"),
  openAccessibilitySettings: () => invoke<ActionResult>("open_accessibility_settings"),

  // Host setup & tuning
  runOneClickDeploy: (request: DeployRequest) =>
    invoke<DeploySummary>("run_one_click_deploy", { request }),
  launchStream: (request: StreamLaunchRequest) =>
    invoke<ActionResult>("launch_stream", { request }),
  pairHost: (ip: string, pin?: string) =>
    invoke<ActionResult>("pair_host", { ip, pin: pin || null }),
  openMoonlight: () => invoke<ActionResult>("open_moonlight"),
  killMoonlight: () => invoke<ActionResult>("kill_moonlight"),
  setTailscaleState: (up: boolean) =>
    invoke<ActionResult>("set_tailscale_state", { up }),
  restartHost: (engine: HostEngine) =>
    invoke<ActionResult>("restart_host", { engine }),
  runQuickFix: (actionId: string) =>
    invoke<ActionResult>("run_quick_fix", { actionId }),
  getProxyBypassRules: () => invoke<string>("get_proxy_bypass_rules"),

  // Native Apollo/Sunshine API
  inspectHostConsole: (target: string, port: number, username: string, password: string) =>
    invoke<HostConsoleSnapshot>("inspect_host_console", { target, port, username, password }),
  initOrUpdateHostCredentials: (
    target: string,
    port: number,
    currentUsername: string,
    currentPassword: string,
    newUsername: string,
    newPassword: string,
  ) =>
    invoke<ActionResult>("init_or_update_host_credentials", {
      target,
      port,
      currentUsername,
      currentPassword,
      newUsername,
      newPassword,
    }),
  submitHostPin: (
    target: string,
    port: number,
    username: string,
    password: string,
    pin: string,
    clientName: string,
  ) =>
    invoke<ActionResult>("submit_host_pin", {
      target,
      port,
      username,
      password,
      pin,
      clientName,
    }),
  autoPairInApp: (
    target: string,
    port: number,
    username: string,
    password: string,
    clientName: string,
  ) =>
    invoke<AutoPairResult>("auto_pair_in_app", {
      target,
      port,
      username,
      password,
      clientName,
    }),
  unpairHostClient: (
    target: string,
    port: number,
    username: string,
    password: string,
    uuid: string,
  ) =>
    invoke<ActionResult>("unpair_host_client", {
      target,
      port,
      username,
      password,
      uuid,
    }),
  setHostRemoteApiAccess: (
    target: string,
    port: number,
    username: string,
    password: string,
    allowTailscale: boolean,
  ) =>
    invoke<ActionResult>("set_host_remote_api_access", {
      target,
      port,
      username,
      password,
      allowTailscale,
    }),
  restartHostViaApi: (target: string, port: number, username: string, password: string) =>
    invoke<ActionResult>("restart_host_via_api", { target, port, username, password }),
  fetchMoonlightApps: (target: string) =>
    invoke<string[]>("fetch_moonlight_apps", { target }),
  tailscaleLoginWithAuthkey: (authKey: string) =>
    invoke<ActionResult>("tailscale_login_with_authkey", { authKey }),
  openTailscaleInAppLogin: () => invoke<ActionResult>("open_tailscale_in_app_login"),

  // Config & profiles
  getAppConfig: () => invoke<AppConfig>("get_app_config"),
  updateAppPreferences: (prefs: {
    language?: string;
    role?: AppRole;
    preferredEngine?: HostEngine;
  }) => invoke<AppConfig>("update_app_preferences", prefs),
  upsertHostProfile: (profile: HostProfile) =>
    invoke<AppConfig>("upsert_host_profile", { profile }),
  deleteHostProfile: (hostId: string) =>
    invoke<AppConfig>("delete_host_profile", { hostId }),

  onDeployLog: (cb: (ev: DeployLogEvent) => void): Promise<UnlistenFn> =>
    listen<DeployLogEvent>("deploy-log", (e) => cb(e.payload)),
  onDeployStep: (cb: (ev: DeployStepEvent) => void): Promise<UnlistenFn> =>
    listen<DeployStepEvent>("deploy-step", (e) => cb(e.payload)),
  onPairPin: (cb: (ev: PairPinEvent) => void): Promise<UnlistenFn> =>
    listen<PairPinEvent>("pair-pin", (e) => cb(e.payload)),
  onStreamMouseLock: (cb: (locked: boolean) => void): Promise<UnlistenFn> =>
    listen<boolean>("stream-mouse-lock", (e) => cb(e.payload)),
  onStreamEscHold: (cb: (ev: EscHoldEvent) => void): Promise<UnlistenFn> =>
    listen<EscHoldEvent>("stream-esc-hold", (e) => cb(e.payload)),
  onStreamSessionEnded: (cb: () => void): Promise<UnlistenFn> =>
    listen<boolean>("stream-session-ended", () => cb()),
  onStreamWindowMeta: (cb: (meta: ActiveStreamWindowInfo | null) => void): Promise<UnlistenFn> =>
    listen<ActiveStreamWindowInfo | null>("stream-window-meta", (event) => cb(event.payload)),
  onStreamCloseRequested: (cb: () => void): Promise<UnlistenFn> =>
    listen<boolean>("stream-close-requested", () => cb()),
};
