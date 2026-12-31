export type AppRole = "client" | "host" | "dual";
export type HostEngine = "apollo" | "sunshine";
export type Severity = "ok" | "info" | "warn" | "error";
export type Language = "zh" | "en";

export interface SoftwareStatus {
  installed: boolean;
  running: boolean;
  version: string | null;
  path: string | null;
  pid: number | null;
  detail: string | null;
}

export interface TailscalePeer {
  id: string;
  hostName: string;
  dnsName: string;
  os: string;
  ip: string;
  online: boolean;
  active: boolean;
  curAddr: string;
  relay: string;
}

export interface TailscaleInfo {
  installed: boolean;
  cliPath: string | null;
  version: string | null;
  backendState: string;
  selfIp: string | null;
  selfHostName: string | null;
  selfDnsName: string | null;
  localInterfaceIps?: string[];
  online: boolean;
  hasSystem100Route: boolean;
  ferryDetected: boolean;
  ferryTsnetConflict: boolean;
  proxyTunDetected: boolean;
  proxyTunDetail: string | null;
  peers: TailscalePeer[];
}

export interface BuiltinTsnetStatus {
  sidecarAvailable: boolean;
  started: boolean;
  backendState: string;
  authUrl: string;
  selfIp: string;
  hostName: string;
  dnsName: string;
  online: boolean;
  peers: TailscalePeer[];
  tunnelTarget: string;
  tunnelReady: boolean;
  tunnelErrors: string[];
  hostBridgeEnabled: boolean;
  ferryBridgeEnabled?: boolean;
  ferryBridgeError?: string;
  hostBridgeErrors: string[];
  error: string | null;
}

export interface BuiltinAppEntry {
  id: number;
  title: string;
  isHdrSupported: boolean;
  coverDataUrl: string | null;
}

export interface BuiltinStreamStartRequest {
  targetIp: string;
  appId: number;
  appTitle: string;
  width: number;
  height: number;
  fps: number;
  bitrateKbps: number;
  codec: string;
  useTsnet: boolean;
}

export interface BuiltinStreamSession {
  wsUrl: string;
  targetIp: string;
  appTitle: string;
  width: number;
  height: number;
  fps: number;
  codec: string;
  audioSampleRate: number;
  audioChannels: number;
  routedViaTsnet: boolean;
  networkLimited?: boolean;
  effectiveBitrateKbps?: number;
  sessionId?: number;
  connectTimings?: {
    previousCleanupMs: number;
    routeMs: number;
    serverInfoMs: number;
    handshakeMs: number;
    totalMs: number;
  };
}

export interface BuiltinPairResult {
  ok: boolean;
  pin: string;
  message: string;
}

export interface PairPinEvent {
  targetIp: string;
  pin: string;
}

export interface WindowsHostHealth {
  wingetInstalled: boolean;
  sudovdaInstalled: boolean;
  vddInstalled: boolean;
  virtualDisplayDetail: string | null;
  firewallOk: boolean;
  firewallDetail: string | null;
  acSleepDisabled: boolean;
  powerDetail: string | null;
  hostServiceName: string | null;
  hostServiceRunning: boolean;
}

export interface MacHostHealth {
  brewInstalled: boolean;
  brewPath: string | null;
  sunshineServiceRunning: boolean;
}

export interface DiagnosticItem {
  id: string;
  severity: Severity;
  titleZh: string;
  titleEn: string;
  detailZh: string;
  detailEn: string;
  fixHintZh: string | null;
  fixHintEn: string | null;
  quickAction: string | null;
}

export interface SystemSnapshot {
  os: string;
  arch: string;
  hostname: string;
  localHostNames?: string[];
  timestamp: string;
  tailscale: TailscaleInfo;
  moonlight: SoftwareStatus;
  apollo: SoftwareStatus;
  sunshine: SoftwareStatus;
  windowsHost: WindowsHostHealth | null;
  macHost: MacHostHealth | null;
  diagnostics: DiagnosticItem[];
}

export interface PingHop {
  line: string;
  mode: string;
  via: string;
  latencyMs: number | null;
}

export interface PingResult {
  target: string;
  ok: boolean;
  isDirect: boolean;
  summary: string;
  avgLatencyMs: number | null;
  hops: PingHop[];
  rawOutput: string;
}

export interface PortStatus {
  port: number;
  label: string;
  open: boolean;
  latencyMs: number | null;
}

export interface PortProbeResult {
  target: string;
  ports: PortStatus[];
  reachableCount: number;
}

export interface HostProfile {
  id: string;
  name: string;
  ip: string;
  os: string;
  engine: HostEngine;
  appName: string;
  width: number;
  height: number;
  fps: number;
  bitrateKbps: number;
  videoCodec: string;
  displayMode: string;
  apiPort: number;
  apiUsername: string;
  favorite: boolean;
  notes: string;
}

export interface AppConfig {
  language: Language;
  role: AppRole;
  preferredEngine: HostEngine;
  hosts: HostProfile[];
}

export interface DeployRequest {
  role: AppRole;
  hostEngine: HostEngine;
  installTailscale: boolean;
  startTailscale: boolean;
  installMoonlight: boolean;
  installHost: boolean;
  installVddForSunshine: boolean;
  configureFirewall: boolean;
  disableAcSleep: boolean;
  backupExistingSunshine: boolean;
}

export interface DeployStepEvent {
  stepId: string;
  status: "running" | "done" | "warn" | "error";
  message: string;
}

export interface DeployLogEvent {
  level: string;
  line: string;
  timestamp: string;
}

export interface DeploySummary {
  ok: boolean;
  completedSteps: string[];
  warnings: string[];
  errors: string[];
}

export interface ActionResult {
  ok: boolean;
  message: string;
  output: string | null;
}

export interface StreamLaunchRequest {
  ip: string;
  appName: string;
  width: number;
  height: number;
  fps: number;
  bitrateKbps: number;
  videoCodec: string;
  displayMode: string;
}

export interface HostAppItem {
  name: string;
  cmd: string;
  outputName: string;
}

export interface PairedClientItem {
  uuid: string;
  name: string;
}

export interface HostConsoleSnapshot {
  target: string;
  port: number;
  reachable: boolean;
  authenticated: boolean;
  needsInitialSetup: boolean;
  hostName: string | null;
  originWebUiAllowed: string | null;
  apps: HostAppItem[];
  clients: PairedClientItem[];
  message: string;
}

export interface AutoPairResult {
  ok: boolean;
  pin: string;
  message: string;
  moonlightOutput: string;
  apiResponse: string;
}

export interface ActiveStreamWindowInfo {
  session: BuiltinStreamSession;
  hostLabel: string;
  lang: Language;
  isMacClient: boolean;
  adaptiveResolution?: boolean;
}

export interface EscHoldEvent {
  holding: boolean;
  elapsedMs: number;
  targetMs: number;
}

export interface MouseLockResult {
  locked: boolean;
  sysKeysCaptured: boolean;
  accessibilityNeeded: boolean;
  tapMode?: string;
  permDetail?: string;
}

export interface MacInputPermissions {
  accessibility: boolean;
  postEvent: boolean;
  inputMonitoring: boolean;
}
