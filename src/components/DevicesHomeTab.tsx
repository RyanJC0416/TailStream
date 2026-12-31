import { useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  Check,
  Globe,
  KeyRound,
  Laptop,
  Monitor,
  Play,
  Plus,
  RefreshCw,
  Search,
  Server,
  ShieldAlert,
  Sliders,
  Trash2,
  Unlink,
  Wifi,
  X,
  Zap,
} from "lucide-react";
import { api } from "../api";
import { createSelfMobileFilter } from "../deviceFilter";
import {
  AppConfig,
  BuiltinAppEntry,
  BuiltinStreamSession,
  BuiltinTsnetStatus,
  HostProfile,
  Language,
  SystemSnapshot,
} from "../types";

interface Props {
  lang: Language;
  snapshot: SystemSnapshot | null;
  tsnet: BuiltinTsnetStatus | null;
  config: AppConfig;
  pairedKeys: string[];
  initialReady: boolean;
  onRefreshAll: () => void;
  onSaveHost: (host: HostProfile) => void;
  onDeleteHost: (hostId: string) => void;
  onEnterStream: (session: BuiltinStreamSession, hostLabel: string, adaptiveResolution: boolean) => void;
  onQuickPing: (ip: string) => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

interface UnifiedDevice {
  key: string;
  name: string;
  ip: string;
  os: string;
  online: boolean;
  via: string;
  paired: boolean;
  saved: HostProfile | null;
}

interface QualityPreset {
  id: string;
  aspect: "auto" | "16:9" | "16:10";
  adaptive?: boolean;
  labelZh: string;
  labelEn: string;
  width: number;
  height: number;
  fps: number;
  bitrateKbps: number;
  codec: "H264" | "HEVC";
}

const PRESETS: QualityPreset[] = [
  // Ferry-style adaptive window/screen resolution (auto-renegotiates Apollo Virtual Display on resize/fullscreen!)
  {
    id: "auto60",
    aspect: "auto",
    adaptive: true,
    labelZh: "✨ 自适应窗口分辨率 (60fps · Ferry 同款)",
    labelEn: "✨ Adaptive Window Resolution (60fps)",
    width: 2560,
    height: 1600,
    fps: 60,
    bitrateKbps: 35000,
    codec: "H264",
  },
  {
    id: "auto120",
    aspect: "auto",
    adaptive: true,
    labelZh: "✨ 自适应窗口高刷 (120fps · Ferry 同款)",
    labelEn: "✨ Adaptive Window High-FPS (120fps)",
    width: 2560,
    height: 1600,
    fps: 120,
    bitrateKbps: 55000,
    codec: "H264",
  },
  // 16:9 Standard
  {
    id: "1440p60",
    aspect: "16:9",
    labelZh: "16:9 · 2K 流畅 (2560×1440 60fps)",
    labelEn: "16:9 · 1440p Smooth (2560×1440 60fps)",
    width: 2560,
    height: 1440,
    fps: 60,
    bitrateKbps: 35000,
    codec: "H264",
  },
  {
    id: "1440p120",
    aspect: "16:9",
    labelZh: "16:9 · 2K 高刷 (2560×1440 120fps)",
    labelEn: "16:9 · 1440p High-FPS (2560×1440 120fps)",
    width: 2560,
    height: 1440,
    fps: 120,
    bitrateKbps: 55000,
    codec: "H264",
  },
  {
    id: "1080p60",
    aspect: "16:9",
    labelZh: "16:9 · 1080p 流畅 (1920×1080 60fps)",
    labelEn: "16:9 · 1080p Smooth (1920×1080 60fps)",
    width: 1920,
    height: 1080,
    fps: 60,
    bitrateKbps: 20000,
    codec: "H264",
  },
  {
    id: "1080p120",
    aspect: "16:9",
    labelZh: "16:9 · 1080p 高刷 (1920×1080 120fps)",
    labelEn: "16:9 · 1080p High-FPS (1920×1080 120fps)",
    width: 1920,
    height: 1080,
    fps: 120,
    bitrateKbps: 35000,
    codec: "H264",
  },
  {
    id: "4k60",
    aspect: "16:9",
    labelZh: "16:9 · 4K 超清 (3840×2160 60fps)",
    labelEn: "16:9 · 4K Ultra (3840×2160 60fps)",
    width: 3840,
    height: 2160,
    fps: 60,
    bitrateKbps: 65000,
    codec: "HEVC",
  },
  // 16:10 MacBook
  {
    id: "mbp1610",
    aspect: "16:10",
    labelZh: "16:10 · MacBook 2K (2560×1600 60fps)",
    labelEn: "16:10 · MacBook 2K (2560×1600 60fps)",
    width: 2560,
    height: 1600,
    fps: 60,
    bitrateKbps: 35000,
    codec: "H264",
  },
  {
    id: "mbp120",
    aspect: "16:10",
    labelZh: "16:10 · MacBook 高刷 (2560×1600 120fps)",
    labelEn: "16:10 · MacBook High-FPS (2560×1600 120fps)",
    width: 2560,
    height: 1600,
    fps: 120,
    bitrateKbps: 55000,
    codec: "H264",
  },
  {
    id: "1200p60",
    aspect: "16:10",
    labelZh: "16:10 · 1200p 办公 (1920×1200 60fps)",
    labelEn: "16:10 · 1200p Office (1920×1200 60fps)",
    width: 1920,
    height: 1200,
    fps: 60,
    bitrateKbps: 20000,
    codec: "H264",
  },
];

const PRESET_STORAGE_KEY = "tailstream.presetId";

function loadSavedPresetId(): string {
  try {
    const saved = localStorage.getItem(PRESET_STORAGE_KEY);
    if (saved && PRESETS.some((p) => p.id === saved)) return saved;
  } catch {
    // ignore
  }
  return "auto60";
}

function computeInitialAdaptiveResolution(): { width: number; height: number } {
  // Match the stream window's initial 1280×720 (16:9) logical frame, scaled cleanly for Retina, capped at 2560w
  const scale = Math.min(2, Math.max(1, window.devicePixelRatio || 1));
  let w = Math.round(1280 * scale);
  let h = Math.round(720 * scale);
  if (w > 2560) {
    h = Math.round((h * 2560) / w);
    w = 2560;
  }
  return {
    width: Math.max(800, Math.floor(w / 8) * 8),
    height: Math.max(600, Math.floor(h / 8) * 8),
  };
}

function safeHostKey(ip: string): string {
  return ip.trim().replace(/[^a-zA-Z0-9]/g, "_");
}

const SELECTED_APP_STORAGE_KEY = "tailstream.selectedAppByIp";

function loadSavedSelectedApps(): Record<string, number> {
  try {
    const raw = localStorage.getItem(SELECTED_APP_STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    return parsed && typeof parsed === "object" ? parsed : {};
  } catch {
    return {};
  }
}

function pickDefaultApp(apps: BuiltinAppEntry[]): BuiltinAppEntry | undefined {
  return (
    apps.find((a) => a.title.toLowerCase().includes("virtual")) ||
    apps.find((a) => a.title.toLowerCase().includes("desktop")) ||
    apps[0]
  );
}

export function DevicesHomeTab({
  lang,
  snapshot,
  tsnet,
  config,
  pairedKeys,
  initialReady,
  onRefreshAll,
  onSaveHost,
  onDeleteHost,
  onEnterStream,
  onQuickPing,
  onNotify,
}: Props) {
  const [search, setSearch] = useState("");
  const [presetId, setPresetId] = useState<string>(() => loadSavedPresetId());
  const [useBuiltinTsnet, setUseBuiltinTsnet] = useState(true);
  const [hideSelfAndMobile, setHideSelfAndMobile] = useState(true);
  const [macPerm, setMacPerm] = useState<{
    accessibility: boolean;
    postEvent: boolean;
    inputMonitoring: boolean;
  } | null>(null);

  const isMacHost = snapshot?.os === "macos";
  const macPermMissing = Boolean(macPerm && (!macPerm.accessibility || !macPerm.inputMonitoring));

  useEffect(() => {
    if (!isMacHost) {
      setMacPerm(null);
      return;
    }
    const refreshPerm = () => {
      void api
        .checkMacosInputPermissions()
        .then((p) => setMacPerm(p))
        .catch(() => {});
    };
    refreshPerm();
    window.addEventListener("focus", refreshPerm);
    return () => window.removeEventListener("focus", refreshPerm);
  }, [isMacHost]);
  const [busyIp, setBusyIp] = useState<string | null>(null);
  const connectingRef = useRef(false);
  const appFetchRef = useRef<{ ip: string; promise: Promise<BuiltinAppEntry[]> } | null>(null);

  // Connection modes (apps) & user's selected mode per device IP
  const [appsByIp, setAppsByIp] = useState<Record<string, BuiltinAppEntry[]>>({});
  const [loadingAppsIp, setLoadingAppsIp] = useState<string | null>(null);
  const [selectedAppIdByIp, setSelectedAppIdByIp] = useState<Record<string, number>>(() =>
    loadSavedSelectedApps(),
  );
  const autoFetchedIpsRef = useRef<Set<string>>(new Set());

  // Inline Apollo 403 permission rescue panel
  const [permBlockedIp, setPermBlockedIp] = useState<string | null>(null);
  const [permUser, setPermUser] = useState("admin");
  const [permPass, setPermPass] = useState("");
  const [permBusy, setPermBusy] = useState(false);

  // In-App Pairing Modal
  const [pairTarget, setPairTarget] = useState<UnifiedDevice | null>(null);
  const [pairMode, setPairMode] = useState<"auto" | "pin">("auto");
  const [pairApiUser, setPairApiUser] = useState("admin");
  const [pairApiPass, setPairApiPass] = useState("");
  const [livePin, setLivePin] = useState<string | null>(null);
  const [pairingBusy, setPairingBusy] = useState(false);
  const [pairError, setPairError] = useState<string | null>(null);

  // Add Device Modal
  const [showAdd, setShowAdd] = useState(false);
  const [newName, setNewName] = useState("");
  const [newIp, setNewIp] = useState("");
  const [newOs, setNewOs] = useState("windows");

  // Built-in Tailscale AuthKey inline bar
  const [showAuthKey, setShowAuthKey] = useState(false);
  const [authKey, setAuthKey] = useState("");
  const [tsBusy, setTsBusy] = useState(false);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    api.onPairPin((ev) => {
      setLivePin(ev.pin);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => unlisten?.();
  }, []);

  const tsnetOnline = tsnet?.backendState === "Running";

  // Merge built-in tsnet peers + system Tailscale peers + saved hosts into ONE clean Ferry-style device wall!
  const devices: UnifiedDevice[] = useMemo(() => {
    const map = new Map<string, UnifiedDevice>();
    const pairedSet = new Set(pairedKeys);

    if (!initialReady) return [];
    const shouldHidePeer = createSelfMobileFilter(
      [snapshot?.hostname, ...(snapshot?.localHostNames ?? []), snapshot?.tailscale.selfHostName, snapshot?.tailscale.selfDnsName, tsnet?.hostName],
      [tsnet?.selfIp, snapshot?.tailscale.selfIp, ...(snapshot?.tailscale.localInterfaceIps ?? [])],
      snapshot?.os || "",
    );
    const peerDevices = [...(tsnet?.peers ?? []), ...(snapshot?.tailscale.peers ?? [])];
    const hiddenIps = new Set(hideSelfAndMobile ? peerDevices.filter(shouldHidePeer).map((p) => p.ip) : []);

    // 1. Saved hosts are retained in config, but obey the same display filter.
    for (const h of config.hosts) {
      if (hideSelfAndMobile && (hiddenIps.has(h.ip) || shouldHidePeer({ ip: h.ip, hostName: h.name, os: h.os }))) continue;
      map.set(h.ip, {
        key: h.id,
        name: h.name,
        ip: h.ip,
        os: h.os,
        online: true,
        via: "saved",
        paired: pairedSet.has(safeHostKey(h.ip)),
        saved: h,
      });
    }

    // 2. Built-in tsnet peers (primary)
    for (const p of tsnet?.peers ?? []) {
      const existing = map.get(p.ip);
      if (hideSelfAndMobile && hiddenIps.has(p.ip)) continue;
      map.set(p.ip, {
        key: existing?.key || `ts-${p.id}`,
        name: existing?.name || p.hostName,
        ip: p.ip,
        os: p.os || existing?.os || "windows",
        online: p.online,
        via: p.curAddr ? `P2P ${p.curAddr}` : p.relay ? `DERP(${p.relay})` : "tsnet",
        paired: pairedSet.has(safeHostKey(p.ip)),
        saved: existing?.saved || null,
      });
    }

    // 3. System Tailscale peers fallback
    for (const p of snapshot?.tailscale.peers ?? []) {
      if (map.has(p.ip)) continue;
      if (hideSelfAndMobile && hiddenIps.has(p.ip)) continue;
      map.set(p.ip, {
        key: `sys-${p.id}`,
        name: p.hostName,
        ip: p.ip,
        os: p.os || "windows",
        online: p.online,
        via: p.curAddr ? `P2P ${p.curAddr}` : p.relay ? `DERP(${p.relay})` : "tailscale",
        paired: pairedSet.has(safeHostKey(p.ip)),
        saved: null,
      });
    }

    const list = Array.from(map.values()).filter((d) => {
      if (!search.trim()) return true;
      const q = search.toLowerCase();
      return d.name.toLowerCase().includes(q) || d.ip.toLowerCase().includes(q);
    });

    list.sort((a, b) => {
      if (a.paired !== b.paired) return Number(b.paired) - Number(a.paired);
      if (a.online !== b.online) return Number(b.online) - Number(a.online);
      return a.name.localeCompare(b.name);
    });
    return list;
  }, [
    config.hosts,
    tsnet?.peers,
    tsnet?.selfIp,
    tsnet?.hostName,
    snapshot?.tailscale.peers,
    snapshot?.tailscale.selfIp,
    snapshot?.tailscale.selfHostName,
    snapshot?.tailscale.selfDnsName,
    snapshot?.tailscale.localInterfaceIps,
    snapshot?.localHostNames,
    snapshot?.hostname,
    initialReady,
    snapshot?.os,
    pairedKeys,
    search,
    hideSelfAndMobile,
  ]);

  const currentPreset = PRESETS.find((p) => p.id === presetId) ?? PRESETS[0];

  const selectAppForDevice = (ip: string, appId: number) => {
    setSelectedAppIdByIp((prev) => {
      const next = { ...prev, [ip]: appId };
      try {
        localStorage.setItem(SELECTED_APP_STORAGE_KEY, JSON.stringify(next));
      } catch {
        // ignore storage quota errors
      }
      return next;
    });
  };

  // Only one app-list request may use the shared tunnel at a time.
  // A user clicking Connect reuses a pending same-host query rather than querying twice.
  const fetchDeviceApps = async (ip: string, includeCovers = true): Promise<BuiltinAppEntry[]> => {
    while (appFetchRef.current) {
      const pending = appFetchRef.current;
      if (pending.ip === ip) return pending.promise;
      await pending.promise.catch(() => []);
    }
    const promise = api.builtinListApps(ip, useBuiltinTsnet, includeCovers);
    appFetchRef.current = { ip, promise };
    try {
      return await promise;
    } finally {
      if (appFetchRef.current?.promise === promise) appFetchRef.current = null;
    }
  };

  // Load one device per refresh; do not start background host requests while connecting.
  useEffect(() => {
    const canRoute = useBuiltinTsnet ? tsnetOnline : Boolean(snapshot?.tailscale.online);
    if (!canRoute || connectingRef.current || appFetchRef.current || pairingBusy || permBusy) return;
    const dev = devices.find((d) => d.paired && d.online && !autoFetchedIpsRef.current.has(d.ip));
    if (!dev) return;
    autoFetchedIpsRef.current.add(dev.ip);
    void fetchDeviceApps(dev.ip)
      .then((apps) => setAppsByIp((prev) => ({ ...prev, [dev.ip]: apps })))
      .catch(() => autoFetchedIpsRef.current.delete(dev.ip));
  }, [devices, tsnetOnline, useBuiltinTsnet, snapshot?.tailscale.online, pairingBusy, permBusy]);

  const handleTsnetLoginWindow = async () => {
    setTsBusy(true);
    try {
      const res = await api.tsnetLoginWindow();
      onNotify(res.message, !res.ok);
      onRefreshAll();
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setTsBusy(false);
    }
  };

  const handleTsnetAuthKey = async () => {
    if (!authKey.trim()) return;
    setTsBusy(true);
    try {
      await api.tsnetStart(authKey.trim());
      onNotify(lang === "zh" ? "内置 Tailscale 已静默登录上线" : "Built-in Tailscale connected");
      setAuthKey("");
      setShowAuthKey(false);
      onRefreshAll();
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setTsBusy(false);
    }
  };

  const handleLoadApps = async (dev: UnifiedDevice) => {
    setLoadingAppsIp(dev.ip);
    try {
      const apps = await fetchDeviceApps(dev.ip);
      setAppsByIp((prev) => ({ ...prev, [dev.ip]: apps }));
      if (apps.length === 0) {
        onNotify(lang === "zh" ? "该主机暂未配置可串流模式" : "No apps found on host", true);
      }
      return apps;
    } catch (e) {
      onNotify(String(e), true);
      return [];
    } finally {
      setLoadingAppsIp(null);
    }
  };

  const handleConnectApp = async (dev: UnifiedDevice, explicitApp?: BuiltinAppEntry) => {
    if (connectingRef.current) return;
    connectingRef.current = true;
    setBusyIp(dev.ip);
    try {
      let targetApp = explicitApp;
      if (!targetApp) {
        let apps = appsByIp[dev.ip];
        if (!apps || apps.length === 0) {
          apps = await fetchDeviceApps(dev.ip, false);
          setAppsByIp((prev) => ({ ...prev, [dev.ip]: apps }));
        }
        const savedId = selectedAppIdByIp[dev.ip];
        targetApp =
          (savedId !== undefined ? apps.find((a) => a.id === savedId) : undefined) ||
          pickDefaultApp(apps);
        if (!targetApp) {
          throw new Error(
            lang === "zh" ? "未在主机端找到可串流的模式" : "No streamable app found on host",
          );
        }
      }

      const adaptiveDims = currentPreset.adaptive
        ? computeInitialAdaptiveResolution()
        : { width: currentPreset.width, height: currentPreset.height };

      const session = await api.builtinStartStream({
        targetIp: dev.ip,
        appId: targetApp.id,
        appTitle: targetApp.title,
        width: adaptiveDims.width,
        height: adaptiveDims.height,
        fps: currentPreset.fps,
        bitrateKbps: currentPreset.bitrateKbps,
        codec: currentPreset.codec,
        useTsnet: useBuiltinTsnet,
      });
      setPermBlockedIp(null);
      onEnterStream(session, dev.name, Boolean(currentPreset.adaptive));
    } catch (e) {
      const msg = String(e);
      if (msg.includes("APOLLO_403") || (msg.includes("403") && msg.toLowerCase().includes("permission"))) {
        setPermBlockedIp(dev.ip);
        onNotify(msg.replace(/^APOLLO_403:\s*/, ""), true);
      } else {
        onNotify(msg, true);
      }
    } finally {
      connectingRef.current = false;
      setBusyIp(null);
    }
  };

  const handleGrantApolloPermissions = async (dev: UnifiedDevice) => {
    if (!permPass) return;
    setPermBusy(true);
    try {
      const res = await api.grantApolloPermissions({
        targetIp: dev.ip,
        useTsnet: useBuiltinTsnet,
        apiPort: 47990,
        apiUsername: permUser.trim() || "admin",
        apiPassword: permPass,
      });
      onNotify(res.message, !res.ok);
      if (res.ok) {
        setPermBlockedIp(null);
        setPermPass("");
        await handleConnectApp(dev);
      }
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setPermBusy(false);
    }
  };

  const handleRunPair = async () => {
    if (!pairTarget) return;
    setPairingBusy(true);
    setLivePin(null);
    setPairError(null);
    try {
      const res = await api.builtinPairHost({
        targetIp: pairTarget.ip,
        useTsnet: useBuiltinTsnet,
        apiPort: 47990,
        apiUsername: pairMode === "auto" ? pairApiUser.trim() : undefined,
        apiPassword: pairMode === "auto" ? pairApiPass : undefined,
        clientName: snapshot?.hostname || "TailStream",
      });
      onNotify(res.message, !res.ok);
      if (res.ok) {
        setPairTarget(null);
        setPairApiPass("");
        setLivePin(null);
        onRefreshAll();
      }
    } catch (e) {
      setPairError(String(e));
      setLivePin(null);
      onNotify(String(e), true);
    } finally {
      setPairingBusy(false);
    }
  };

  const handleUnpair = async (dev: UnifiedDevice) => {
    try {
      const res = await api.builtinUnpairLocal(dev.ip);
      autoFetchedIpsRef.current.delete(dev.ip);
      setAppsByIp((prev) => {
        const next = { ...prev };
        delete next[dev.ip];
        return next;
      });
      if (permBlockedIp === dev.ip) setPermBlockedIp(null);
      onNotify(res.message);
      onRefreshAll();
    } catch (e) {
      onNotify(String(e), true);
    }
  };

  const handleAddManual = () => {
    if (!newIp.trim()) return;
    onSaveHost({
      id: `manual-${Date.now()}`,
      name: newName.trim() || newIp.trim(),
      ip: newIp.trim(),
      os: newOs,
      engine: newOs === "windows" ? "apollo" : "sunshine",
      appName: newOs === "windows" ? "Virtual Display" : "Desktop",
      width: currentPreset.width,
      height: currentPreset.height,
      fps: currentPreset.fps,
      bitrateKbps: currentPreset.bitrateKbps,
      videoCodec: currentPreset.codec,
      displayMode: "fullscreen",
      apiPort: 47990,
      apiUsername: "admin",
      favorite: true,
      notes: "",
    });
    setNewName("");
    setNewIp("");
    setShowAdd(false);
  };

  return (
    <div>
      {/* Built-in Tailscale Mesh Banner (Zero External Tailscale!) */}
      {initialReady && !tsnetOnline && tsnet?.backendState !== "Starting" && (
        <div className="hero-host-card" style={{ marginBottom: 18 }}>
          <div>
            <div style={{ fontSize: 16, fontWeight: 700, marginBottom: 4 }}>
              {lang === "zh"
                ? "登录内置 Tailscale，自动发现你所有的 Win / Mac 设备"
                : "Sign in to built-in Tailscale to auto-discover your devices"}
            </div>
            <div className="muted" style={{ fontSize: 12.5 }}>
              {lang === "zh"
                ? "点击右侧按钮将拉起系统默认浏览器完成 Tailscale 登录（复用浏览器账号免重输密码）；内置组网独立运行，与 Ferry 操控本机及代理完全共存。"
                : "Opens your default browser for 1-click Tailscale sign-in; runs isolated inside TailStream so Ferry & proxies stay untouched."}
            </div>
            {showAuthKey && (
              <div className="btn-row" style={{ marginTop: 10 }}>
                <input
                  className="input mono"
                  style={{ maxWidth: 320 }}
                  type="password"
                  placeholder="tskey-auth-..."
                  value={authKey}
                  onChange={(e) => setAuthKey(e.target.value)}
                />
                <button
                  className="btn btn-primary btn-sm"
                  disabled={tsBusy || !authKey.trim()}
                  onClick={handleTsnetAuthKey}
                >
                  {lang === "zh" ? "密钥登录" : "Connect"}
                </button>
              </div>
            )}
          </div>
          <div className="btn-row">
            <button
              className="btn btn-primary"
              disabled={tsBusy}
              onClick={handleTsnetLoginWindow}
            >
              <Globe size={15} />
              {lang === "zh" ? "浏览器登录组网" : "Sign In via Browser"}
            </button>
            <button className="btn btn-sm" onClick={() => setShowAuthKey((v) => !v)}>
              <KeyRound size={13} />
              AuthKey
            </button>
          </div>
        </div>
      )}

      {/* Clean Ferry-style Header & Controls */}
      <div className="page-header" style={{ alignItems: "center" }}>
        <div>
          <h1 className="page-title">
            {lang === "zh" ? "我的远程设备" : "My Devices"}
          </h1>
          <p className="page-sub">
            {lang === "zh"
              ? "点一下「连接远程桌面」，直接在本窗口内全屏操控，无需外部 Moonlight / 网页"
              : "Click Connect to open the remote desktop directly inside TailStream — no external apps"}
          </p>
        </div>

        <div className="btn-row">
          <div style={{ position: "relative" }}>
            <Search
              size={14}
              style={{
                position: "absolute",
                left: 10,
                top: "50%",
                transform: "translateY(-50%)",
                color: "#64748b",
              }}
            />
            <input
              className="input"
              style={{ paddingLeft: 30, width: 185 }}
              placeholder={lang === "zh" ? "搜索设备 / IP..." : "Search devices..."}
              value={search}
              onChange={(e) => setSearch(e.target.value)}
            />
          </div>

          <select
            className="select"
            style={{ width: 290 }}
            value={presetId}
            onChange={(e) => {
              const v = e.target.value;
              setPresetId(v);
              try {
                localStorage.setItem(PRESET_STORAGE_KEY, v);
              } catch {
                // ignore
              }
            }}
            title={lang === "zh" ? "默认串流画质与比例" : "Default Stream Resolution & Aspect"}
          >
            <optgroup label={lang === "zh" ? "自适应窗口分辨率（推荐）" : "Adaptive Window Size"}>
              {PRESETS.filter((p) => p.aspect === "auto").map((p) => (
                <option key={p.id} value={p.id}>
                  {lang === "zh" ? p.labelZh : p.labelEn}
                </option>
              ))}
            </optgroup>
            <optgroup label={lang === "zh" ? "16:9 标准宽屏" : "16:9 Standard"}>
              {PRESETS.filter((p) => p.aspect === "16:9").map((p) => (
                <option key={p.id} value={p.id}>
                  {lang === "zh" ? p.labelZh : p.labelEn}
                </option>
              ))}
            </optgroup>
            <optgroup label={lang === "zh" ? "16:10 MacBook 比例" : "16:10 MacBook"}>
              {PRESETS.filter((p) => p.aspect === "16:10").map((p) => (
                <option key={p.id} value={p.id}>
                  {lang === "zh" ? p.labelZh : p.labelEn}
                </option>
              ))}
            </optgroup>
          </select>

          <button className="btn btn-primary" onClick={() => setShowAdd(true)}>
            <Plus size={15} />
            {lang === "zh" ? "添加设备" : "Add Device"}
          </button>
        </div>
      </div>

      {/* The controls exist from the first paint, even while discovery runs. */}
        <div
          className="btn-row"
          style={{
            marginBottom: 14,
            justifyContent: "space-between",
            padding: "8px 12px",
            borderRadius: 10,
            background: tsnetOnline ? "rgba(34, 197, 94, 0.08)" : "rgba(100, 116, 139, 0.10)",
            border: tsnetOnline ? "1px solid rgba(34, 197, 94, 0.22)" : "1px solid rgba(100, 116, 139, 0.24)",
          }}
        >
          <div className="btn-row" style={{ gap: 10 }}>
            <span className={`mesh-dot ${tsnetOnline ? "ok" : "warn"}`} />
            <span style={{ fontSize: 12.5 }}>
              <strong>{tsnetOnline
                ? (lang === "zh" ? "内置 Tailscale 已上线" : "Built-in Tailscale Online")
                : (!initialReady || tsnet?.backendState === "Starting")
                  ? (lang === "zh" ? "正在初始化设备..." : "Initializing devices...")
                  : (lang === "zh" ? "内置 Tailscale 未上线" : "Built-in Tailscale Offline")}</strong>
              {tsnetOnline && <>{" · "}<span className="mono">{tsnet?.selfIp}</span></>}
              {initialReady && <>{" · "}{lang === "zh" ? `显示 ${devices.length} 台设备` : `${devices.length} visible devices`}</>}
            </span>
          </div>
          <div className="btn-row" style={{ gap: 14 }}>
            <label style={{ display: "flex", alignItems: "center", gap: 6, fontSize: 12, cursor: "pointer" }}>
              <input
                type="checkbox"
                checked={hideSelfAndMobile}
                onChange={(e) => setHideSelfAndMobile(e.target.checked)}
              />
              {lang === "zh" ? "屏蔽本机与手机" : "Hide self & mobile"}
            </label>
            <label style={{ display: "flex", alignItems: "center", gap: 6, fontSize: 12, cursor: "pointer" }}>
              <input
                type="checkbox"
                checked={useBuiltinTsnet}
                disabled={!tsnetOnline}
                onChange={(e) => setUseBuiltinTsnet(e.target.checked)}
              />
              {lang === "zh" ? "串流走内置 tsnet 隧道（推荐）" : "Route streams via built-in tsnet"}
            </label>
          </div>
        </div>

      {/* macOS Accessibility / Input Monitoring 1-click native prompt strip */}
      {isMacHost && macPermMissing && (
        <div
          className="btn-row"
          style={{
            marginBottom: 14,
            justifyContent: "space-between",
            padding: "8px 12px",
            borderRadius: 10,
            background: "rgba(245, 158, 11, 0.1)",
            border: "1px solid rgba(245, 158, 11, 0.34)",
          }}
        >
          <div className="btn-row" style={{ gap: 8 }}>
            <ShieldAlert size={15} color="#fbbf24" />
            <span style={{ fontSize: 12.5, color: "#fde68a" }}>
              {lang === "zh"
                ? macPerm && macPerm.accessibility && !macPerm.inputMonitoring
                  ? `已授权「辅助功能」，还需开启「输入监控」才能拦截截屏 / Snipaste（ax=${macPerm.accessibility ? "✓" : "✗"} post=${macPerm.postEvent ? "✓" : "✗"} listen=${macPerm.inputMonitoring ? "✓" : "✗"}）`
                  : `游戏模式拦截截屏 / Snipaste / Spotlight 需授权 macOS「辅助功能 + 输入监控」（ax=${macPerm?.accessibility ? "✓" : "✗"} post=${macPerm?.postEvent ? "✓" : "✗"} listen=${macPerm?.inputMonitoring ? "✓" : "✗"}）`
                : "Game Mode full key capture needs macOS Accessibility + Input Monitoring"}
            </span>
          </div>
          <button
            className="btn btn-sm"
            style={{
              background: "rgba(245, 158, 11, 0.22)",
              borderColor: "rgba(245, 158, 11, 0.5)",
              color: "#fef3c7",
              flexShrink: 0,
            }}
            onClick={async () => {
              try {
                const res = await api.openAccessibilitySettings();
                onNotify(res.message);
                const p = await api.checkMacosInputPermissions();
                setMacPerm(p);
              } catch (e) {
                onNotify(String(e), true);
              }
            }}
          >
            {lang === "zh"
              ? macPerm && macPerm.accessibility && !macPerm.inputMonitoring
                ? "打开「输入监控」授权"
                : "一键向系统申请权限"
              : "Request Permission"}
          </button>
        </div>
      )}

      {/* Device Cards Wall */}
      {!initialReady ? (
        <div className="card" style={{ padding: 36, alignItems: "center", textAlign: "center" }}>
          <RefreshCw size={24} color="#38bdf8" />
          <div>{lang === "zh" ? "正在加载设备并识别本机..." : "Loading devices and identifying this computer..."}</div>
        </div>
      ) : devices.length === 0 ? (
        <div className="card" style={{ padding: 36, alignItems: "center", textAlign: "center" }}>
          <Monitor size={36} color="#38bdf8" />
          <div style={{ fontSize: 16, fontWeight: 600 }}>
            {lang === "zh" ? "暂无发现的设备" : "No devices discovered yet"}
          </div>
          <p className="muted" style={{ maxWidth: 420, margin: 0 }}>
            {lang === "zh"
              ? "登录上方「内置 Tailscale」会自动列出同账号的所有 Windows/Mac 设备；也可以点击右上角「添加设备」直接输入局域网或 100.x IP。"
              : "Sign in to built-in Tailscale above to auto-discover peers, or click Add Device to enter a LAN / 100.x IP."}
          </p>
        </div>
      ) : (
        <div className="device-grid">
          {devices.map((dev) => {
            const isWin = dev.os.toLowerCase().includes("win");
            const isMac = dev.os.toLowerCase().includes("mac") || dev.os.toLowerCase().includes("darwin");
            const apps = appsByIp[dev.ip] || [];
            const selectedApp =
              (selectedAppIdByIp[dev.ip] !== undefined
                ? apps.find((a) => a.id === selectedAppIdByIp[dev.ip])
                : undefined) || pickDefaultApp(apps);
            const busy = busyIp === dev.ip;
            const loadingModes = loadingAppsIp === dev.ip;

            return (
              <div key={dev.ip} className={`device-card ${dev.online ? "online" : ""}`}>
                <div className="device-head">
                  <div style={{ display: "flex", gap: 12, alignItems: "center" }}>
                    <div className="device-icon-box">
                      {isWin ? (
                        <Monitor size={22} />
                      ) : isMac ? (
                        <Laptop size={22} />
                      ) : (
                        <Server size={22} />
                      )}
                    </div>
                    <div>
                      <div className="device-name">
                        <span className={`mesh-dot ${dev.online ? "ok" : "off"}`} />
                        <span>{dev.name}</span>
                      </div>
                      <div className="device-ip mono">
                        {dev.ip} · {dev.os}
                      </div>
                    </div>
                  </div>
                  <span className={`badge ${dev.paired ? "ok" : "warn"}`}>
                    {dev.paired
                      ? lang === "zh"
                        ? "已配对"
                        : "Paired"
                      : lang === "zh"
                        ? "未配对"
                        : "Unpaired"}
                  </span>
                </div>

                <div className="stat-meta" style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <Wifi size={12} />
                  <span>{dev.via}</span>
                </div>

                {/* Selectable Connection Mode Picker (Radio Cards — Click to Choose, Not Launch) */}
                {dev.paired && (
                  <div className="mode-picker-section">
                    <div className="mode-picker-header">
                      <span className="mode-picker-label">
                        {lang === "zh" ? "选择连接方式" : "Connection Mode"}
                        {selectedApp ? (
                          <strong style={{ color: "#e2e8f0", marginLeft: 6 }}>
                            {selectedApp.title}
                          </strong>
                        ) : null}
                      </span>
                      <button
                        type="button"
                        className="btn-ghost-xs"
                        disabled={loadingModes || busy}
                        onClick={() => void handleLoadApps(dev)}
                        title={lang === "zh" ? "刷新主机可用模式" : "Refresh host modes"}
                      >
                        <RefreshCw size={12} />
                        {loadingModes
                          ? lang === "zh"
                            ? "读取中..."
                            : "Loading..."
                          : apps.length === 0
                            ? lang === "zh"
                              ? "读取模式"
                              : "Load Modes"
                            : lang === "zh"
                              ? "刷新"
                              : "Refresh"}
                      </button>
                    </div>

                    {apps.length > 0 && (
                      <div className="mode-option-grid" role="radiogroup">
                        {apps.map((app) => {
                          const isSelected = selectedApp?.id === app.id;
                          return (
                            <button
                              key={app.id}
                              type="button"
                              role="radio"
                              aria-checked={isSelected}
                              className={`mode-option ${isSelected ? "selected" : ""}`}
                              disabled={busy}
                              onClick={() => selectAppForDevice(dev.ip, app.id)}
                            >
                              {isSelected && (
                                <span className="mode-option-check" aria-hidden="true">
                                  <Check size={11} strokeWidth={3} />
                                </span>
                              )}
                              <div className="mode-option-thumb">
                                {app.coverDataUrl ? (
                                  <img
                                    className="mode-option-cover"
                                    src={app.coverDataUrl}
                                    alt=""
                                  />
                                ) : (
                                  <Monitor size={24} color="#38bdf8" />
                                )}
                              </div>
                              <span className="mode-option-title">{app.title}</span>
                            </button>
                          );
                        })}
                      </div>
                    )}
                  </div>
                )}

                {/* Primary Action Row */}
                <div className="btn-row">
                  {dev.paired ? (
                    <button
                      className="btn btn-primary"
                      style={{ flex: 1 }}
                      disabled={busyIp !== null}
                      onClick={() => handleConnectApp(dev, selectedApp)}
                    >
                      <Play size={15} />
                      {busy
                        ? lang === "zh"
                          ? "正在连接..."
                          : "Connecting..."
                        : selectedApp
                          ? lang === "zh"
                            ? `连接远程桌面 · ${selectedApp.title}`
                            : `Connect · ${selectedApp.title}`
                          : lang === "zh"
                            ? "连接远程桌面"
                            : "Connect Desktop"}
                    </button>
                  ) : (
                    <button
                      className="btn btn-primary"
                      style={{ flex: 1 }}
                      onClick={() => {
                        setPairError(null);
                        setPairTarget(dev);
                        setLivePin(null);
                      }}
                    >
                      <KeyRound size={15} />
                      {lang === "zh" ? "立即配对" : "Pair Device"}
                    </button>
                  )}

                  <button
                    className="btn btn-sm"
                    onClick={() => onQuickPing(dev.ip)}
                    title={lang === "zh" ? "测直连延迟" : "Ping P2P"}
                  >
                    <Activity size={13} />
                  </button>

                  {dev.paired && (
                    <button
                      className="btn btn-sm"
                      onClick={() => handleUnpair(dev)}
                      title={lang === "zh" ? "清除本地配对重新配对" : "Unpair"}
                    >
                      <Unlink size={13} />
                    </button>
                  )}

                  {dev.saved && (
                    <button
                      className="btn btn-sm btn-danger"
                      onClick={() => onDeleteHost(dev.saved!.id)}
                      title={lang === "zh" ? "删除手动保存" : "Remove"}
                    >
                      <Trash2 size={13} />
                    </button>
                  )}
                </div>

                {/* Inline Apollo 403 Permission Rescue Panel */}
                {permBlockedIp === dev.ip && (
                  <div className="perm-rescue-box">
                    <div className="perm-rescue-head">
                      <span style={{ display: "flex", alignItems: "center", gap: 6, fontWeight: 600 }}>
                        <ShieldAlert size={15} color="#f59e0b" />
                        {lang === "zh"
                          ? "Apollo 未开放本设备「启动与键鼠」权限 (403)"
                          : "Apollo Permission Denied (403)"}
                      </span>
                      <button
                        type="button"
                        className="btn-ghost-xs"
                        onClick={() => setPermBlockedIp(null)}
                      >
                        <X size={13} />
                      </button>
                    </div>
                    <p className="perm-rescue-desc">
                      {lang === "zh"
                        ? "Apollo 对新配对设备默认只开「查看列表」。请在 Windows 打开 Apollo 后台 → PIN → 设备管理 → 编辑本设备，勾选全部权限（Launch Apps + 鼠标 + 键盘）保存；若已开放远程管理接口，也可直接填主机密码一键授权："
                        : "Apollo disables Launch Apps & input by default for new clients. Grant permissions in Apollo Web UI (PIN → Device Management → Edit), or enter host credentials below:"}
                    </p>
                    <div className="btn-row" style={{ gap: 6 }}>
                      <input
                        className="input"
                        style={{ flex: "0 0 96px", padding: "6px 8px", fontSize: 12 }}
                        placeholder="admin"
                        value={permUser}
                        onChange={(e) => setPermUser(e.target.value)}
                      />
                      <input
                        className="input"
                        type="password"
                        style={{ flex: 1, minWidth: 110, padding: "6px 8px", fontSize: 12 }}
                        placeholder={lang === "zh" ? "Windows 主机 Apollo 密码" : "Host Apollo password"}
                        value={permPass}
                        onChange={(e) => setPermPass(e.target.value)}
                      />
                      <button
                        type="button"
                        className="btn btn-primary btn-sm"
                        disabled={permBusy || !permPass}
                        onClick={() => void handleGrantApolloPermissions(dev)}
                      >
                        {permBusy
                          ? lang === "zh"
                            ? "授权中..."
                            : "Granting..."
                          : lang === "zh"
                            ? "一键授权并连接"
                            : "Grant & Connect"}
                      </button>
                    </div>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}

      {/* In-App Pairing Modal (Zero External Web!) */}
      {pairTarget && (
        <div className="modal-backdrop">
          <div className="modal-box">
            <div className="card-header">
              <h3 className="card-title">
                <KeyRound size={17} color="#38bdf8" />
                {lang === "zh" ? `配对 ${pairTarget.name}` : `Pair ${pairTarget.name}`}
              </h3>
              <button
                className="btn btn-sm"
                onClick={() => {
                  setPairTarget(null);
                  setLivePin(null);
                }}
              >
                <X size={14} />
              </button>
            </div>

            <div className="stat-meta mono">Target: {pairTarget.ip}</div>

            <div className="btn-row">
              <button
                className={`btn btn-sm ${pairMode === "auto" ? "btn-primary" : ""}`}
                onClick={() => setPairMode("auto")}
              >
                <Zap size={13} />
                {lang === "zh" ? "免输码自动配对（填对方主机密码）" : "Auto-Pair (Host Password)"}
              </button>
              <button
                className={`btn btn-sm ${pairMode === "pin" ? "btn-primary" : ""}`}
                onClick={() => setPairMode("pin")}
              >
                <Sliders size={13} />
                {lang === "zh" ? "4 位 PIN 码手动确认" : "4-Digit PIN Mode"}
              </button>
            </div>

            {pairMode === "auto" ? (
              <div className="field-grid">
                <div className="field">
                  <label>{lang === "zh" ? "对方主机管理员名" : "Host Admin Username"}</label>
                  <input
                    className="input"
                    value={pairApiUser}
                    onChange={(e) => setPairApiUser(e.target.value)}
                  />
                </div>
                <div className="field">
                  <label>{lang === "zh" ? "对方主机密码（仅内存）" : "Host Admin Password"}</label>
                  <input
                    className="input"
                    type="password"
                    value={pairApiPass}
                    onChange={(e) => setPairApiPass(e.target.value)}
                  />
                </div>
              </div>
            ) : (
              <p className="muted" style={{ margin: 0, fontSize: 12.5 }}>
                {lang === "zh"
                  ? "点击下方按钮生成 4 位配对码，在对方电脑的 TailStream「本机被控」输入点同意即可（会自动开启 Apollo 全部控制权限）；如在 Apollo 网页后台手动输码，请在 PIN → 设备管理 中编辑该设备勾选 Launch Apps 与鼠标/键盘权限。"
                  : "Generate a 4-digit PIN below, then approve it inside TailStream Host Mode (auto-grants Apollo permissions). If approved manually in Apollo Web UI, also enable Launch Apps & input permissions."}
              </p>
            )}

            {pairError && <p className="diag-item error" role="alert">{pairError}</p>}
            {livePin && (
              <div>
                <div className="pin-display">{livePin}</div>
                <div className="muted" style={{ textAlign: "center", fontSize: 12, marginTop: 6 }}>
                  {pairMode === "auto"
                    ? lang === "zh"
                      ? "正在自动向主机提交 PIN 码完成握手..."
                      : "Submitting PIN to host automatically..."
                    : lang === "zh"
                      ? "请在对方电脑的 TailStream「本机被控」中输入上方 4 位数字（60秒内有效）"
                      : "Enter this 4-digit PIN on the host PC within 60 seconds"}
                </div>
              </div>
            )}

            <div className="btn-row" style={{ justifyContent: "flex-end" }}>
              <button
                className="btn"
                onClick={() => {
                  setPairTarget(null);
                  setLivePin(null);
                }}
              >
                {lang === "zh" ? "取消" : "Cancel"}
              </button>
              <button
                className="btn btn-primary"
                disabled={pairingBusy || (pairMode === "auto" && !pairApiPass)}
                onClick={handleRunPair}
              >
                {pairingBusy
                  ? lang === "zh"
                    ? "配对握手中..."
                    : "Pairing..."
                  : pairMode === "auto"
                    ? lang === "zh"
                      ? "一键自动配对"
                      : "Auto-Pair Now"
                    : lang === "zh"
                      ? "生成 4 位配对码"
                      : "Generate 4-Digit PIN"}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Manual Add Device Modal */}
      {showAdd && (
        <div className="modal-backdrop">
          <div className="modal-box">
            <div className="card-header">
              <h3 className="card-title">
                {lang === "zh" ? "手动添加远程设备" : "Add Remote Device"}
              </h3>
              <button className="btn btn-sm" onClick={() => setShowAdd(false)}>
                <X size={14} />
              </button>
            </div>
            <div className="field">
              <label>{lang === "zh" ? "设备名称" : "Device Name"}</label>
              <input
                className="input"
                placeholder="Windows 主机"
                value={newName}
                onChange={(e) => setNewName(e.target.value)}
              />
            </div>
            <div className="field">
              <label>{lang === "zh" ? "IP 地址（Tailscale 100.x 或局域网 IP）" : "IP Address"}</label>
              <input
                className="input mono"
                placeholder="100.x.x.x"
                value={newIp}
                onChange={(e) => setNewIp(e.target.value)}
              />
            </div>
            <div className="field">
              <label>{lang === "zh" ? "系统" : "OS"}</label>
              <select
                className="select"
                value={newOs}
                onChange={(e) => setNewOs(e.target.value)}
              >
                <option value="windows">Windows (Apollo / Sunshine)</option>
                <option value="macos">macOS (Sunshine)</option>
                <option value="linux">Linux</option>
              </select>
            </div>
            <div className="btn-row" style={{ justifyContent: "flex-end" }}>
              <button className="btn" onClick={() => setShowAdd(false)}>
                {lang === "zh" ? "取消" : "Cancel"}
              </button>
              <button
                className="btn btn-primary"
                disabled={!newIp.trim()}
                onClick={handleAddManual}
              >
                {lang === "zh" ? "添加" : "Add"}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
