import { useCallback, useEffect, useState } from "react";
import {
  Activity,
  Languages,
  LifeBuoy,
  LogOut,
  Monitor,
  RefreshCw,
  Server,
  Zap,
} from "lucide-react";
import { api } from "./api";
import { DevicesHomeTab } from "./components/DevicesHomeTab";
import { DoctorTab } from "./components/DoctorTab";
import { HostModeTab } from "./components/HostModeTab";
import { RescueTab } from "./components/RescueTab";
import { StreamViewer } from "./components/StreamViewer";
import { getDict } from "./i18n";
import {
  AppConfig,
  BuiltinStreamSession,
  BuiltinTsnetStatus,
  DeployLogEvent,
  DeployRequest,
  HostEngine,
  HostProfile,
  Language,
  SystemSnapshot,
} from "./types";

type TabId = "devices" | "host" | "doctor" | "rescue";

const DEFAULT_CONFIG: AppConfig = {
  language: "zh",
  role: "dual",
  preferredEngine: "apollo",
  hosts: [],
};

export function App() {
  const [tab, setTab] = useState<TabId>("devices");
  const [snapshot, setSnapshot] = useState<SystemSnapshot | null>(null);
  const [tsnet, setTsnet] = useState<BuiltinTsnetStatus | null>(null);
  const [pairedKeys, setPairedKeys] = useState<string[]>([]);
  const [config, setConfig] = useState<AppConfig>(DEFAULT_CONFIG);
  const [refreshing, setRefreshing] = useState(false);
  const [busyAction, setBusyAction] = useState<string | null>(null);

  // Active Built-in Fullscreen Remote Desktop Stream!
  const [activeStream, setActiveStream] = useState<{
    session: BuiltinStreamSession;
    hostLabel: string;
  } | null>(null);

  // Host setup logs
  const [deploying, setDeploying] = useState(false);
  const [deployLogs, setDeployLogs] = useState<DeployLogEvent[]>([]);

  // Doctor quick target
  const [doctorTarget, setDoctorTarget] = useState("");
  const [doctorAutoRun, setDoctorAutoRun] = useState<"ping" | "probe" | null>(null);

  // Toast
  const [toast, setToast] = useState<{ msg: string; isError: boolean } | null>(null);
  const notify = useCallback((msg: string, isError = false) => {
    setToast({ msg, isError });
  }, []);

  useEffect(() => {
    if (!toast) return;
    const timer = setTimeout(() => setToast(null), 4200);
    return () => clearTimeout(timer);
  }, [toast]);

  const lang: Language = config.language === "en" ? "en" : "zh";
  const t = getDict(lang);

  const refreshAll = useCallback(async () => {
    setRefreshing(true);
    try {
      const [snap, ts, paired] = await Promise.all([
        api.getSystemSnapshot(),
        api.tsnetStatus().catch(() => null),
        api.builtinPairedHosts().catch(() => []),
      ]);
      setSnapshot(snap);
      if (ts) setTsnet(ts);
      setPairedKeys(paired);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setRefreshing(false);
    }
  }, [notify]);

  useEffect(() => {
    api
      .getAppConfig()
      .then((cfg) => setConfig(cfg))
      .catch(() => {});
    refreshAll();

    let unlistenLog: (() => void) | null = null;
    api.onDeployLog((ev) => {
      setDeployLogs((prev) => [...prev.slice(-400), ev]);
    }).then((fn) => {
      unlistenLog = fn;
    });

    // Periodically refresh built-in tsnet status every 6s when signing in / discovering peers
    const poll = setInterval(() => {
      api
        .tsnetStatus()
        .then((ts) => setTsnet(ts))
        .catch(() => {});
    }, 6000);

    return () => {
      unlistenLog?.();
      clearInterval(poll);
    };
  }, [refreshAll]);

  const toggleLanguage = async () => {
    const next: Language = lang === "zh" ? "en" : "zh";
    try {
      const updated = await api.updateAppPreferences({ language: next });
      setConfig(updated);
    } catch {
      setConfig((prev) => ({ ...prev, language: next }));
    }
  };

  const handleSaveHost = async (profile: HostProfile) => {
    try {
      const updated = await api.upsertHostProfile(profile);
      setConfig(updated);
      notify(lang === "zh" ? `已保存设备 ${profile.name}` : `Saved ${profile.name}`);
    } catch (e) {
      notify(String(e), true);
    }
  };

  const handleDeleteHost = async (hostId: string) => {
    try {
      const updated = await api.deleteHostProfile(hostId);
      setConfig(updated);
      notify(lang === "zh" ? "已移除设备" : "Removed device");
    } catch (e) {
      notify(String(e), true);
    }
  };

  const handleRunDeploy = async (req: DeployRequest) => {
    setDeploying(true);
    try {
      const summary = await api.runOneClickDeploy(req);
      notify(
        summary.ok
          ? lang === "zh"
            ? "本机主机环境配置完成"
            : "Host setup completed"
          : lang === "zh"
            ? "配置存在错误，请查看日志"
            : "Setup finished with errors",
        !summary.ok,
      );
      await refreshAll();
    } catch (e) {
      notify(String(e), true);
    } finally {
      setDeploying(false);
    }
  };

  const handleQuickFix = async (actionId: string) => {
    if (actionId === "go_deploy") {
      setTab("host");
      return;
    }
    if (actionId === "copy_proxy_rules") {
      try {
        const rules = await api.getProxyBypassRules();
        await navigator.clipboard.writeText(rules);
        notify(lang === "zh" ? "已复制代理放行规则" : "Copied proxy bypass rules");
      } catch {
        setTab("doctor");
      }
      return;
    }
    setBusyAction(actionId);
    try {
      const res = await api.runQuickFix(actionId);
      notify(res.message, !res.ok);
      await refreshAll();
    } catch (e) {
      notify(String(e), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleTsnetLogout = async () => {
    try {
      const res = await api.tsnetLogout();
      notify(res.message);
      await refreshAll();
    } catch (e) {
      notify(String(e), true);
    }
  };

  const handleRestartHost = async (engine: HostEngine) => {
    setBusyAction("restart");
    try {
      const res = await api.restartHost(engine);
      notify(res.message, !res.ok);
      await refreshAll();
    } catch (e) {
      notify(String(e), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleExitStream = async () => {
    setActiveStream(null);
    try {
      await api.builtinStopStream();
    } catch {
      // ignore
    }
  };

  // Full-window takeover when actively viewing a remote desktop!
  if (activeStream) {
    return (
      <StreamViewer
        session={activeStream.session}
        hostLabel={activeStream.hostLabel}
        lang={lang}
        isMacClient={snapshot?.os === "macos"}
        onExit={handleExitStream}
      />
    );
  }

  const tsnetRunning = tsnet?.backendState === "Running";
  const warnCount =
    snapshot?.diagnostics.filter((d) => d.severity === "warn" || d.severity === "error").length ?? 0;

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-mark">
            <Zap size={19} />
          </div>
          <div>
            <div className="brand-title">TailStream</div>
            <div className="brand-sub">v2.0 · All-in-One</div>
          </div>
        </div>

        <nav className="nav-list">
          <button
            className={`nav-btn ${tab === "devices" ? "active" : ""}`}
            onClick={() => setTab("devices")}
          >
            <span className="nav-btn-left">
              <Monitor size={16} />
              {lang === "zh" ? "远程控制" : "Devices"}
            </span>
            {tsnetRunning && (
              <span className="nav-badge ok">{tsnet?.peers.filter((p) => p.online).length ?? 0}</span>
            )}
          </button>

          <button
            className={`nav-btn ${tab === "host" ? "active" : ""}`}
            onClick={() => setTab("host")}
          >
            <span className="nav-btn-left">
              <Server size={16} />
              {lang === "zh" ? "本机被控" : "Host Mode"}
            </span>
            {tsnet?.hostBridgeEnabled && <span className="nav-badge ok">ON</span>}
          </button>

          <button
            className={`nav-btn ${tab === "doctor" ? "active" : ""}`}
            onClick={() => setTab("doctor")}
          >
            <span className="nav-btn-left">
              <Activity size={16} />
              {lang === "zh" ? "网络体检" : "Doctor"}
            </span>
            {warnCount > 0 && <span className="nav-badge warn">{warnCount}</span>}
          </button>

          <button
            className={`nav-btn ${tab === "rescue" ? "active" : ""}`}
            onClick={() => setTab("rescue")}
          >
            <span className="nav-btn-left">
              <LifeBuoy size={16} />
              {lang === "zh" ? "急救工具" : "Rescue"}
            </span>
          </button>
        </nav>

        <div className="sidebar-footer">
          <div className="mesh-card">
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
              <div style={{ display: "flex", alignItems: "center", gap: 6, fontSize: 12 }}>
                <span className={`mesh-dot ${tsnetRunning ? "ok" : "warn"}`} />
                <strong>{lang === "zh" ? "内置 Tailscale" : "Built-in Mesh"}</strong>
              </div>
              {tsnetRunning && (
                <button
                  className="btn btn-sm"
                  style={{ padding: "2px 6px" }}
                  onClick={handleTsnetLogout}
                  title={lang === "zh" ? "退出内置组网账号" : "Sign out"}
                >
                  <LogOut size={11} />
                </button>
              )}
            </div>
            <div className="mono muted" style={{ fontSize: 11.5 }}>
              {tsnetRunning
                ? tsnet?.selfIp
                : tsnet?.sidecarAvailable
                  ? lang === "zh"
                    ? "未登录（点设备页登录）"
                    : "Not signed in"
                  : lang === "zh"
                    ? "核心初始化中..."
                    : "Initializing..."}
            </div>
          </div>
        </div>
      </aside>

      <div className="main-area">
        <header className="topbar">
          <div className="topbar-left">
            <span className="badge info mono">
              {snapshot ? `${snapshot.os}/${snapshot.arch} · ${snapshot.hostname}` : "TailStream"}
            </span>
            {tsnet?.hostBridgeEnabled && (
              <span className="badge ok">
                {lang === "zh" ? "本机可被远程控制" : "Host Bridge Active"}
              </span>
            )}
          </div>
          <div className="topbar-right">
            <button className="btn btn-sm" onClick={toggleLanguage}>
              <Languages size={14} />
              {lang === "zh" ? "EN" : "中文"}
            </button>
            <button
              className="btn btn-sm btn-primary"
              disabled={refreshing}
              onClick={refreshAll}
            >
              <RefreshCw size={13} />
              {refreshing ? t.refreshing : t.refresh}
            </button>
          </div>
        </header>

        <main className="content-scroll">
          {tab === "devices" && (
            <DevicesHomeTab
              lang={lang}
              snapshot={snapshot}
              tsnet={tsnet}
              config={config}
              pairedKeys={pairedKeys}
              onRefreshAll={refreshAll}
              onSaveHost={handleSaveHost}
              onDeleteHost={handleDeleteHost}
              onEnterStream={(session, hostLabel) => setActiveStream({ session, hostLabel })}
              onQuickPing={(ip) => {
                setDoctorTarget(ip);
                setDoctorAutoRun("ping");
                setTab("doctor");
              }}
              onNotify={notify}
            />
          )}

          {tab === "host" && (
            <HostModeTab
              lang={lang}
              snapshot={snapshot}
              tsnet={tsnet}
              deploying={deploying}
              deployLogs={deployLogs}
              onRunDeploy={handleRunDeploy}
              onClearLogs={() => setDeployLogs([])}
              onRefreshAll={refreshAll}
              onNotify={notify}
            />
          )}

          {tab === "doctor" && (
            <DoctorTab
              t={t}
              lang={lang}
              snapshot={snapshot}
              config={config}
              initialTarget={doctorTarget}
              autoRunMode={doctorAutoRun}
              onClearAutoRun={() => setDoctorAutoRun(null)}
              onQuickFix={handleQuickFix}
              onNotify={notify}
            />
          )}

          {tab === "rescue" && (
            <RescueTab
              t={t}
              lang={lang}
              snapshot={snapshot}
              busyAction={busyAction}
              onKillMoonlight={async () => {
                const res = await api.killMoonlight();
                notify(res.message, !res.ok);
                refreshAll();
              }}
              onOpenMoonlight={async () => {
                const res = await api.openMoonlight();
                notify(res.message, !res.ok);
              }}
              onRestartHost={handleRestartHost}
              onTailscaleToggle={async (up) => {
                const res = await api.setTailscaleState(up);
                notify(res.message, !res.ok);
                refreshAll();
              }}
              onQuickFix={handleQuickFix}
            />
          )}
        </main>
      </div>

      {toast && <div className={`toast ${toast.isError ? "error" : "ok"}`}>{toast.msg}</div>}
    </div>
  );
}

export default App;
