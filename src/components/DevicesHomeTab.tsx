import { useEffect, useMemo, useState } from "react";
import {
  Activity,
  ChevronDown,
  ChevronUp,
  Globe,
  KeyRound,
  Laptop,
  Monitor,
  Play,
  Plus,
  Search,
  Server,
  Sliders,
  Trash2,
  Unlink,
  Wifi,
  X,
  Zap,
} from "lucide-react";
import { api } from "../api";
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
  onRefreshAll: () => void;
  onSaveHost: (host: HostProfile) => void;
  onDeleteHost: (hostId: string) => void;
  onEnterStream: (session: BuiltinStreamSession, hostLabel: string) => void;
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
  labelZh: string;
  labelEn: string;
  width: number;
  height: number;
  fps: number;
  bitrateKbps: number;
  codec: "H264" | "HEVC";
}

const PRESETS: QualityPreset[] = [
  {
    id: "mbp1610",
    labelZh: "MacBook 16:10 (2560×1600 60fps)",
    labelEn: "MacBook 16:10 (2560×1600 60fps)",
    width: 2560,
    height: 1600,
    fps: 60,
    bitrateKbps: 35000,
    codec: "H264",
  },
  {
    id: "mbp120",
    labelZh: "高刷电竞 (2560×1600 120fps)",
    labelEn: "High-FPS 16:10 (2560×1600 120fps)",
    width: 2560,
    height: 1600,
    fps: 120,
    bitrateKbps: 55000,
    codec: "H264",
  },
  {
    id: "1080p",
    labelZh: "流畅办公 (1920×1080 60fps)",
    labelEn: "Smooth 1080p (1920×1080 60fps)",
    width: 1920,
    height: 1080,
    fps: 60,
    bitrateKbps: 20000,
    codec: "H264",
  },
  {
    id: "4k",
    labelZh: "超清 4K (3840×2160 60fps)",
    labelEn: "4K Ultra (3840×2160 60fps)",
    width: 3840,
    height: 2160,
    fps: 60,
    bitrateKbps: 65000,
    codec: "HEVC",
  },
];

function safeHostKey(ip: string): string {
  return ip.trim().replace(/[^a-zA-Z0-9]/g, "_");
}

export function DevicesHomeTab({
  lang,
  snapshot,
  tsnet,
  config,
  pairedKeys,
  onRefreshAll,
  onSaveHost,
  onDeleteHost,
  onEnterStream,
  onQuickPing,
  onNotify,
}: Props) {
  const [search, setSearch] = useState("");
  const [presetId, setPresetId] = useState<string>("mbp1610");
  const [useBuiltinTsnet, setUseBuiltinTsnet] = useState(true);
  const [hideSelfAndMobile, setHideSelfAndMobile] = useState(true);
  const [busyIp, setBusyIp] = useState<string | null>(null);

  // Expanded app lists per device IP
  const [appsByIp, setAppsByIp] = useState<Record<string, BuiltinAppEntry[]>>({});
  const [expandedIp, setExpandedIp] = useState<string | null>(null);

  // In-App Pairing Modal
  const [pairTarget, setPairTarget] = useState<UnifiedDevice | null>(null);
  const [pairMode, setPairMode] = useState<"auto" | "pin">("auto");
  const [pairApiUser, setPairApiUser] = useState("admin");
  const [pairApiPass, setPairApiPass] = useState("");
  const [livePin, setLivePin] = useState<string | null>(null);
  const [pairingBusy, setPairingBusy] = useState(false);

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

    const selfIps = new Set(
      [tsnet?.selfIp, snapshot?.tailscale.selfIp]
        .filter((x): x is string => Boolean(x && x.trim()))
        .map((x) => x.trim()),
    );
    const selfNames = new Set(
      [snapshot?.hostname, snapshot?.tailscale.selfHostName, tsnet?.hostName]
        .filter((x): x is string => Boolean(x && x.trim()))
        .map((x) => x.trim().toLowerCase().replace(/\.local$/, "")),
    );
    const curOs = (snapshot?.os || "").toLowerCase();

    const shouldHidePeer = (ip: string, hostName: string, os: string): boolean => {
      if (!hideSelfAndMobile) return false;
      if (selfIps.has(ip.trim())) return true;
      const peerOs = os.toLowerCase();
      if (peerOs === "ios" || peerOs === "android") return true;
      const norm = hostName.trim().toLowerCase().replace(/\.local$/, "");
      const stripped = norm.replace(/^(ferry-|tailstream-)/, "");
      if (selfNames.has(norm) || (stripped && selfNames.has(stripped))) {
        if (!curOs || !peerOs || peerOs.includes(curOs) || curOs.includes(peerOs)) {
          return true;
        }
      }
      return false;
    };

    // 1. Saved manual hosts (always shown)
    for (const h of config.hosts) {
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
      if (!existing && shouldHidePeer(p.ip, p.hostName, p.os || "")) continue;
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
      if (shouldHidePeer(p.ip, p.hostName, p.os || "")) continue;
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
    snapshot?.hostname,
    snapshot?.os,
    pairedKeys,
    search,
    hideSelfAndMobile,
  ]);

  const currentPreset = PRESETS.find((p) => p.id === presetId) ?? PRESETS[0];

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
    setBusyIp(dev.ip);
    try {
      const apps = await api.builtinListApps(dev.ip, useBuiltinTsnet && tsnetOnline);
      setAppsByIp((prev) => ({ ...prev, [dev.ip]: apps }));
      setExpandedIp(dev.ip);
      if (apps.length === 0) {
        onNotify(lang === "zh" ? "该主机暂未配置可串流应用" : "No apps found on host", true);
      }
      return apps;
    } catch (e) {
      onNotify(String(e), true);
      return [];
    } finally {
      setBusyIp(null);
    }
  };

  const handleConnectApp = async (dev: UnifiedDevice, app?: BuiltinAppEntry) => {
    setBusyIp(dev.ip);
    try {
      let targetApp = app;
      if (!targetApp) {
        let apps = appsByIp[dev.ip];
        if (!apps || apps.length === 0) {
          apps = await api.builtinListApps(dev.ip, useBuiltinTsnet && tsnetOnline);
          setAppsByIp((prev) => ({ ...prev, [dev.ip]: apps }));
        }
        // Prefer Apollo's Virtual Display -> Desktop -> first app!
        targetApp =
          apps.find((a) => a.title.toLowerCase().includes("virtual")) ||
          apps.find((a) => a.title.toLowerCase().includes("desktop")) ||
          apps[0];
        if (!targetApp) {
          throw new Error(
            lang === "zh" ? "未在主机端找到可串流的应用" : "No streamable app found on host",
          );
        }
      }

      const session = await api.builtinStartStream({
        targetIp: dev.ip,
        appId: targetApp.id,
        appTitle: targetApp.title,
        width: currentPreset.width,
        height: currentPreset.height,
        fps: currentPreset.fps,
        bitrateKbps: currentPreset.bitrateKbps,
        codec: currentPreset.codec,
        useTsnet: useBuiltinTsnet && tsnetOnline,
      });
      onEnterStream(session, dev.name);
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusyIp(null);
    }
  };

  const handleRunPair = async () => {
    if (!pairTarget) return;
    setPairingBusy(true);
    setLivePin(null);
    try {
      const res = await api.builtinPairHost({
        targetIp: pairTarget.ip,
        useTsnet: useBuiltinTsnet && tsnetOnline,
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
      onNotify(String(e), true);
    } finally {
      setPairingBusy(false);
    }
  };

  const handleUnpair = async (dev: UnifiedDevice) => {
    try {
      const res = await api.builtinUnpairLocal(dev.ip);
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
      {!tsnetOnline && (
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
            style={{ width: 255 }}
            value={presetId}
            onChange={(e) => setPresetId(e.target.value)}
            title={lang === "zh" ? "默认串流画质" : "Default Stream Quality"}
          >
            {PRESETS.map((p) => (
              <option key={p.id} value={p.id}>
                {lang === "zh" ? p.labelZh : p.labelEn}
              </option>
            ))}
          </select>

          <button className="btn btn-primary" onClick={() => setShowAdd(true)}>
            <Plus size={15} />
            {lang === "zh" ? "添加设备" : "Add Device"}
          </button>
        </div>
      </div>

      {/* Built-in Routing Toggle Strip */}
      {tsnetOnline && (
        <div
          className="btn-row"
          style={{
            marginBottom: 14,
            justifyContent: "space-between",
            padding: "8px 12px",
            borderRadius: 10,
            background: "rgba(34, 197, 94, 0.08)",
            border: "1px solid rgba(34, 197, 94, 0.22)",
          }}
        >
          <div className="btn-row" style={{ gap: 10 }}>
            <span className="mesh-dot ok" />
            <span style={{ fontSize: 12.5 }}>
              <strong>{lang === "zh" ? "内置 Tailscale 已上线" : "Built-in Tailscale Online"}</strong>
              {" · "}
              <span className="mono">{tsnet.selfIp}</span>
              {" · "}
              {tsnet.peers.length} {lang === "zh" ? "台同网设备" : "peers"}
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
                onChange={(e) => setUseBuiltinTsnet(e.target.checked)}
              />
              {lang === "zh" ? "串流走内置 tsnet 隧道（推荐）" : "Route streams via built-in tsnet"}
            </label>
          </div>
        </div>
      )}

      {/* Device Cards Wall */}
      {devices.length === 0 ? (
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
            const expanded = expandedIp === dev.ip;
            const busy = busyIp === dev.ip;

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

                {/* Primary Action Row */}
                <div className="btn-row">
                  {dev.paired ? (
                    <>
                      <button
                        className="btn btn-primary"
                        style={{ flex: 1 }}
                        disabled={busy}
                        onClick={() => handleConnectApp(dev)}
                      >
                        <Play size={15} />
                        {busy
                          ? lang === "zh"
                            ? "正在连接..."
                            : "Connecting..."
                          : lang === "zh"
                            ? "连接远程桌面"
                            : "Connect Desktop"}
                      </button>
                      <button
                        className="btn btn-sm"
                        disabled={busy}
                        onClick={() =>
                          expanded ? setExpandedIp(null) : void handleLoadApps(dev)
                        }
                        title={lang === "zh" ? "查看所有应用" : "Browse Apps"}
                      >
                        {expanded ? <ChevronUp size={14} /> : <ChevronDown size={14} />}
                        {lang === "zh" ? "应用" : "Apps"}
                      </button>
                    </>
                  ) : (
                    <button
                      className="btn btn-primary"
                      style={{ flex: 1 }}
                      onClick={() => {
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

                {/* Expandable Host Apps Tiles with Real Cover Art */}
                {expanded && apps.length > 0 && (
                  <div className="app-tile-grid">
                    {apps.map((app) => (
                      <button
                        key={app.id}
                        className="app-tile"
                        disabled={busy}
                        onClick={() => handleConnectApp(dev, app)}
                      >
                        {app.coverDataUrl ? (
                          <img className="app-tile-cover" src={app.coverDataUrl} alt={app.title} />
                        ) : (
                          <div
                            className="app-tile-cover"
                            style={{ display: "grid", placeItems: "center" }}
                          >
                            <Monitor size={24} color="#38bdf8" />
                          </div>
                        )}
                        <strong style={{ fontSize: 12.5 }}>{app.title}</strong>
                      </button>
                    ))}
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
                  ? "点击下方按钮生成 4 位配对码，然后在对方电脑的 TailStream「本机被控」页面输入这 4 位数字点同意即可（无需打开浏览器）。"
                  : "Generate a 4-digit PIN below, then approve it inside TailStream Host Mode on the target PC."}
              </p>
            )}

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
