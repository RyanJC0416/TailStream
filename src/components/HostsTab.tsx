import { useState } from "react";
import {
  Activity,
  Download,
  Edit3,
  KeyRound,
  ListVideo,
  Play,
  Plus,
  Radio,
  Star,
  Trash2,
} from "lucide-react";
import { Dict } from "../i18n";
import {
  AppConfig,
  HostEngine,
  HostProfile,
  Language,
  StreamLaunchRequest,
  SystemSnapshot,
  TailscalePeer,
} from "../types";

interface Props {
  t: Dict;
  lang: Language;
  snapshot: SystemSnapshot | null;
  config: AppConfig;
  busyAction: string | null;
  onSaveHost: (host: HostProfile) => void;
  onDeleteHost: (hostId: string) => void;
  onStream: (req: StreamLaunchRequest) => void;
  onFetchApps: (ip: string) => Promise<string[]>;
  onOpenInConsole: (host: HostProfile) => void;
  onQuickPing: (ip: string) => void;
  onQuickProbe: (ip: string) => void;
}

function emptyHost(): HostProfile {
  return {
    id: `host-${Date.now()}`,
    name: "",
    ip: "",
    os: "windows",
    engine: "apollo",
    appName: "Virtual Display",
    width: 2560,
    height: 1600,
    fps: 120,
    bitrateKbps: 45000,
    videoCodec: "HEVC",
    displayMode: "fullscreen",
    apiPort: 47990,
    apiUsername: "",
    favorite: false,
    notes: "",
  };
}

export function HostsTab({
  t,
  lang,
  snapshot,
  config,
  busyAction,
  onSaveHost,
  onDeleteHost,
  onStream,
  onFetchApps,
  onOpenInConsole,
  onQuickPing,
  onQuickProbe,
}: Props) {
  const [editing, setEditing] = useState<HostProfile | null>(null);
  const [appsByIp, setAppsByIp] = useState<Record<string, string[]>>({});
  const [loadingAppsIp, setLoadingAppsIp] = useState<string | null>(null);

  const peers = snapshot?.tailscale.peers ?? [];

  const importPeer = (peer: TailscalePeer) => {
    const isWin = peer.os.toLowerCase().includes("win");
    const profile: HostProfile = {
      id: `ts-${peer.id}`,
      name: peer.hostName,
      ip: peer.ip,
      os: peer.os,
      engine: isWin ? "apollo" : "sunshine",
      appName: isWin ? "Virtual Display" : "Desktop",
      width: 2560,
      height: 1600,
      fps: 120,
      bitrateKbps: 45000,
      videoCodec: "HEVC",
      displayMode: "fullscreen",
      apiPort: 47990,
      apiUsername: "",
      favorite: isWin,
      notes: peer.dnsName,
    };
    onSaveHost(profile);
  };

  const applyPreset = (w: number, h: number, fps: number, bitrateKbps: number) => {
    if (!editing) return;
    setEditing({ ...editing, width: w, height: h, fps, bitrateKbps });
  };

  const handleLoadApps = async (ip: string) => {
    setLoadingAppsIp(ip);
    try {
      const list = await onFetchApps(ip);
      setAppsByIp((prev) => ({ ...prev, [ip]: list }));
    } finally {
      setLoadingAppsIp(null);
    }
  };

  const sortedHosts = [...config.hosts].sort(
    (a, b) => Number(b.favorite) - Number(a.favorite) || a.name.localeCompare(b.name),
  );

  return (
    <div>
      <div className="page-header">
        <div>
          <h1 className="page-title">{t.hostsTitle}</h1>
          <p className="page-sub">{t.hostsSub}</p>
        </div>
        <button className="btn btn-primary" onClick={() => setEditing(emptyHost())}>
          <Plus size={15} />
          {t.addHost}
        </button>
      </div>

      {/* Add / Edit Host Form */}
      {editing && (
        <div className="card" style={{ marginBottom: 18, borderColor: "var(--border-strong)" }}>
          <div className="card-header">
            <h3 className="card-title">{editing.name ? `${t.edit}: ${editing.name}` : t.addHost}</h3>
            <div className="btn-row">
              <button className="btn btn-sm" onClick={() => applyPreset(2560, 1600, 120, 45000)}>
                {t.presetMac1610}
              </button>
              <button className="btn btn-sm" onClick={() => applyPreset(1920, 1080, 60, 20000)}>
                {t.preset1080p}
              </button>
              <button className="btn btn-sm" onClick={() => applyPreset(2560, 1440, 120, 45000)}>
                {t.preset1440p}
              </button>
              <button className="btn btn-sm" onClick={() => applyPreset(3840, 2160, 60, 60000)}>
                {t.preset4k}
              </button>
            </div>
          </div>

          <div className="field-grid">
            <div className="field">
              <label>{lang === "zh" ? "主机名称" : "Host Name"}</label>
              <input
                className="input"
                value={editing.name}
                placeholder="Workstation Win11"
                onChange={(e) => setEditing({ ...editing, name: e.target.value })}
              />
            </div>
            <div className="field">
              <label>Tailscale IP</label>
              <input
                className="input mono"
                value={editing.ip}
                placeholder="100.x.x.x"
                onChange={(e) => setEditing({ ...editing, ip: e.target.value })}
              />
            </div>
            <div className="field">
              <label>{lang === "zh" ? "系统" : "OS"}</label>
              <select
                className="select"
                value={editing.os}
                onChange={(e) => setEditing({ ...editing, os: e.target.value })}
              >
                <option value="windows">Windows</option>
                <option value="macos">macOS</option>
                <option value="linux">Linux</option>
              </select>
            </div>
            <div className="field">
              <label>{lang === "zh" ? "服务端引擎" : "Host Engine"}</label>
              <select
                className="select"
                value={editing.engine}
                onChange={(e) => setEditing({ ...editing, engine: e.target.value as HostEngine })}
              >
                <option value="apollo">Apollo (Virtual Display)</option>
                <option value="sunshine">Sunshine</option>
              </select>
            </div>
            <div className="field">
              <label>{lang === "zh" ? "默认串流应用" : "Default App"}</label>
              <input
                className="input"
                value={editing.appName}
                placeholder="Virtual Display / Desktop"
                onChange={(e) => setEditing({ ...editing, appName: e.target.value })}
              />
            </div>
            <div className="field">
              <label>{lang === "zh" ? "宽度 (px)" : "Width"}</label>
              <input
                className="input mono"
                type="number"
                value={editing.width}
                onChange={(e) => setEditing({ ...editing, width: Number(e.target.value) || 1920 })}
              />
            </div>
            <div className="field">
              <label>{lang === "zh" ? "高度 (px)" : "Height"}</label>
              <input
                className="input mono"
                type="number"
                value={editing.height}
                onChange={(e) => setEditing({ ...editing, height: Number(e.target.value) || 1080 })}
              />
            </div>
            <div className="field">
              <label>FPS</label>
              <input
                className="input mono"
                type="number"
                value={editing.fps}
                onChange={(e) => setEditing({ ...editing, fps: Number(e.target.value) || 60 })}
              />
            </div>
            <div className="field">
              <label>{lang === "zh" ? "码率 (Kbps)" : "Bitrate (Kbps)"}</label>
              <input
                className="input mono"
                type="number"
                step={5000}
                value={editing.bitrateKbps}
                onChange={(e) =>
                  setEditing({ ...editing, bitrateKbps: Number(e.target.value) || 20000 })
                }
              />
            </div>
            <div className="field">
              <label>{lang === "zh" ? "编码器" : "Codec"}</label>
              <select
                className="select"
                value={editing.videoCodec}
                onChange={(e) => setEditing({ ...editing, videoCodec: e.target.value })}
              >
                <option value="HEVC">HEVC (H.265)</option>
                <option value="AV1">AV1</option>
                <option value="H.264">H.264</option>
                <option value="auto">Auto</option>
              </select>
            </div>
            <div className="field">
              <label>{lang === "zh" ? "显示模式" : "Display Mode"}</label>
              <select
                className="select"
                value={editing.displayMode}
                onChange={(e) => setEditing({ ...editing, displayMode: e.target.value })}
              >
                <option value="fullscreen">Fullscreen</option>
                <option value="borderless">Borderless</option>
                <option value="windowed">Windowed</option>
              </select>
            </div>
            <div className="field">
              <label>{lang === "zh" ? "API 管理员名 (选填)" : "Host API Username"}</label>
              <input
                className="input"
                value={editing.apiUsername}
                placeholder="admin"
                onChange={(e) => setEditing({ ...editing, apiUsername: e.target.value })}
              />
            </div>
          </div>

          <div className="btn-row">
            <button
              className="btn btn-primary"
              disabled={!editing.ip.trim()}
              onClick={() => {
                onSaveHost({
                  ...editing,
                  name: editing.name.trim() || editing.ip.trim(),
                  ip: editing.ip.trim(),
                });
                setEditing(null);
              }}
            >
              {t.saveHost}
            </button>
            <button className="btn" onClick={() => setEditing(null)}>
              {t.cancel}
            </button>
          </div>
        </div>
      )}

      {/* Saved Hosts */}
      <div className="card" style={{ marginBottom: 18 }}>
        <div className="card-header">
          <h3 className="card-title">{t.savedHosts}</h3>
          <span className="muted" style={{ fontSize: 12 }}>
            {sortedHosts.length} {lang === "zh" ? "台" : "saved"}
          </span>
        </div>

        {sortedHosts.length === 0 ? (
          <p className="muted" style={{ margin: 0 }}>
            {t.noSavedHosts}
          </p>
        ) : (
          <div className="grid-2" style={{ marginBottom: 0 }}>
            {sortedHosts.map((h) => {
              const livePeer = peers.find((p) => p.ip === h.ip);
              const apps = appsByIp[h.ip] || [];
              return (
                <div key={h.id} className={`host-card ${h.favorite ? "favorite" : ""}`}>
                  <div className="card-header">
                    <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                      <button
                        className="btn btn-sm"
                        style={{ padding: "4px 6px" }}
                        onClick={() => onSaveHost({ ...h, favorite: !h.favorite })}
                        title="Favorite"
                      >
                        <Star
                          size={13}
                          fill={h.favorite ? "#38bdf8" : "none"}
                          color={h.favorite ? "#38bdf8" : "#64748b"}
                        />
                      </button>
                      <strong>{h.name}</strong>
                      <span className="badge info">{h.engine}</span>
                    </div>
                    {livePeer && (
                      <span className={`badge ${livePeer.online ? "ok" : "warn"}`}>
                        {livePeer.online ? t.online : t.offline}
                      </span>
                    )}
                  </div>

                  <div className="stat-meta mono">
                    {h.ip} · {h.os} · {h.width}×{h.height}@{h.fps}fps ·{" "}
                    {Math.round(h.bitrateKbps / 1000)} Mbps ({h.videoCodec})
                  </div>

                  <div className="btn-row">
                    <button
                      className="btn btn-primary btn-sm"
                      disabled={busyAction !== null}
                      onClick={() =>
                        onStream({
                          ip: h.ip,
                          appName: h.appName || "Desktop",
                          width: h.width,
                          height: h.height,
                          fps: h.fps,
                          bitrateKbps: h.bitrateKbps,
                          videoCodec: h.videoCodec,
                          displayMode: h.displayMode,
                        })
                      }
                    >
                      <Play size={13} />
                      {t.streamNow} ({h.appName})
                    </button>
                    <button className="btn btn-sm" onClick={() => onOpenInConsole(h)}>
                      <KeyRound size={13} />
                      {t.autoPairBtn}
                    </button>
                    <button
                      className="btn btn-sm"
                      disabled={loadingAppsIp === h.ip}
                      onClick={() => handleLoadApps(h.ip)}
                    >
                      <ListVideo size={13} />
                      {t.fetchApps}
                    </button>
                    <button className="btn btn-sm" onClick={() => onQuickPing(h.ip)}>
                      <Activity size={13} />
                      {t.pingBtn}
                    </button>
                    <button className="btn btn-sm" onClick={() => onQuickProbe(h.ip)}>
                      <Radio size={13} />
                      {t.probeBtn}
                    </button>
                    <button className="btn btn-sm" onClick={() => setEditing(h)}>
                      <Edit3 size={13} />
                    </button>
                    <button
                      className="btn btn-sm btn-danger"
                      onClick={() => onDeleteHost(h.id)}
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>

                  {apps.length > 0 && (
                    <div className="btn-row" style={{ marginTop: 4 }}>
                      {apps.map((app) => (
                        <button
                          key={app}
                          className="btn btn-sm"
                          style={{ borderColor: "var(--border-strong)" }}
                          onClick={() =>
                            onStream({
                              ip: h.ip,
                              appName: app,
                              width: h.width,
                              height: h.height,
                              fps: h.fps,
                              bitrateKbps: h.bitrateKbps,
                              videoCodec: h.videoCodec,
                              displayMode: h.displayMode,
                            })
                          }
                        >
                          <Play size={11} />
                          {app}
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* Discovered Tailscale Peers */}
      <div className="card">
        <div className="card-header">
          <h3 className="card-title">{t.discoverPeers}</h3>
          <span className="muted" style={{ fontSize: 12 }}>
            {peers.length} {lang === "zh" ? "台在线/历史节点" : "peers"}
          </span>
        </div>

        {peers.length === 0 ? (
          <p className="muted" style={{ margin: 0 }}>
            {lang === "zh"
              ? "暂未发现 Tailscale 节点。请先开启官方 Tailscale 后点击右上角「刷新体检」。"
              : "No Tailscale peers discovered. Start official Tailscale and click Refresh."}
          </p>
        ) : (
          <div className="diag-list">
            {peers.map((p) => {
              const alreadySaved = config.hosts.some((h) => h.ip === p.ip);
              return (
                <div key={p.id} className="peer-row">
                  <div>
                    <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                      <strong>{p.hostName}</strong>
                      <span className={`badge ${p.online ? "ok" : "warn"}`}>
                        {p.online ? t.online : t.offline}
                      </span>
                      <span className="badge info">{p.os}</span>
                    </div>
                    <div className="stat-meta mono">
                      {p.ip}
                      {p.curAddr ? ` · direct ${p.curAddr}` : p.relay ? ` · relay ${p.relay}` : ""}
                    </div>
                  </div>
                  <div className="btn-row">
                    <button className="btn btn-sm" onClick={() => onQuickPing(p.ip)}>
                      {t.pingBtn}
                    </button>
                    <button
                      className={`btn btn-sm ${alreadySaved ? "" : "btn-primary"}`}
                      onClick={() => importPeer(p)}
                    >
                      <Download size={13} />
                      {alreadySaved
                        ? lang === "zh"
                          ? "更新导入"
                          : "Re-import"
                        : t.importAsHost}
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
