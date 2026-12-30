import { invoke } from "@tauri-apps/api/core";
import { listen, UnlistenFn } from "@tauri-apps/api/event";
import {
  ActionResult,
  AppConfig,
  AppRole,
  AutoPairResult,
  DeployLogEvent,
  DeployRequest,
  DeployStepEvent,
  DeploySummary,
  HostConsoleSnapshot,
  HostEngine,
  HostProfile,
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

  // In-app native Apollo/Sunshine & Tailscale auth integration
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

  // Persistent config & host profiles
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
};
