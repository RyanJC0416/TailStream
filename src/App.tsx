import { useCallback, useEffect, useState } from "react";
import {
  Activity,
  KeyRound,
  Languages,
  LayoutDashboard,
  LifeBuoy,
  Monitor,
  RefreshCw,
  Rocket,
  Zap,
} from "lucide-react";
import { api } from "./api";
import { ConsoleTab } from "./components/ConsoleTab";
import { DeployTab } from "./components/DeployTab";
import { DoctorTab } from "./components/DoctorTab";
import { HostsTab } from "./components/HostsTab";
import { OverviewTab } from "./components/OverviewTab";
import { RescueTab } from "./components/RescueTab";
import { getDict } from "./i18n";
import {
  AppConfig,
  AppRole,
  DeployLogEvent,
  DeployRequest,
  DeployStepEvent,
  DeploySummary,
  HostEngine,
  HostProfile,
  Language,
  StreamLaunchRequest,
  SystemSnapshot,
} from "./types";

type TabId = "overview" | "deploy" | "hosts" | "console" | "doctor" | "rescue";

const DEFAULT_CONFIG: AppConfig = {
  language: "zh",
  role: "client",
  preferredEngine: "apollo",
  hosts: [],
};

export function App() {
  const [tab, setTab] = useState<TabId>("overview");
  const [snapshot, setSnapshot] = useState<SystemSnapshot | null>(null);
  const [config, setConfig] = useState<AppConfig>(DEFAULT_CONFIG);
  const [refreshing, setRefreshing] = useState(false);
  const [busyAction, setBusyAction] = useState<string | null>(null);

  // Deploy state
  const [deploying, setDeploying] = useState(false);
  const [deployLogs, setDeployLogs] = useState<DeployLogEvent[]>([]);
  const [deploySteps, setDeploySteps] = useState<Record<string, DeployStepEvent>>({});
  const [deploySummary, setDeploySummary] = useState<DeploySummary | null>(null);

  // Cross-tab context
  const [consoleTarget, setConsoleTarget] = useState<{
    ip: string;
    port: number;
    username: string;
  } | null>(null);
  const [doctorTarget, setDoctorTarget] = useState("");
  const [doctorAutoRun, setDoctorAutoRun] = useState<"ping" | "probe" | null>(null);

  // Toast feedback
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

  const refreshSnapshot = useCallback(async () => {
    setRefreshing(true);
    try {
      const snap = await api.getSystemSnapshot();
      setSnapshot(snap);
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
    refreshSnapshot();

    let unlistenLog: (() => void) | null = null;
    let unlistenStep: (() => void) | null = null;

    api.onDeployLog((ev) => {
      setDeployLogs((prev) => [...prev.slice(-400), ev]);
    }).then((fn) => {
      unlistenLog = fn;
    });

    api.onDeployStep((ev) => {
      setDeploySteps((prev) => ({ ...prev, [ev.stepId]: ev }));
    }).then((fn) => {
      unlistenStep = fn;
    });

    return () => {
      unlistenLog?.();
      unlistenStep?.();
    };
  }, [refreshSnapshot]);

  const toggleLanguage = async () => {
    const next: Language = lang === "zh" ? "en" : "zh";
    try {
      const updated = await api.updateAppPreferences({ language: next });
      setConfig(updated);
    } catch {
      setConfig((prev) => ({ ...prev, language: next }));
    }
  };

  const handleUpdatePrefs = async (role: AppRole, preferredEngine: HostEngine) => {
    try {
      const updated = await api.updateAppPreferences({ role, preferredEngine });
      setConfig(updated);
    } catch {
      setConfig((prev) => ({ ...prev, role, preferredEngine }));
    }
  };

  const handleRunDeploy = async (req: DeployRequest) => {
    setDeploying(true);
    setDeploySteps({});
    setDeploySummary(null);
    try {
      const summary = await api.runOneClickDeploy(req);
      setDeploySummary(summary);
      notify(
        summary.ok
          ? lang === "zh"
            ? "一键部署完成"
            : "One-click deploy completed"
          : lang === "zh"
            ? "部署存在错误，请查看日志"
            : "Deploy finished with errors",
        !summary.ok,
      );
      await refreshSnapshot();
    } catch (e) {
      notify(String(e), true);
    } finally {
      setDeploying(false);
    }
  };

  const handleTailscaleToggle = async (up: boolean) => {
    setBusyAction("tailscale");
    try {
      const res = await api.setTailscaleState(up);
      notify(res.message, !res.ok);
      await refreshSnapshot();
    } catch (e) {
      notify(String(e), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleOpenMoonlight = async () => {
    setBusyAction("open_ml");
    try {
      const res = await api.openMoonlight();
      notify(res.message, !res.ok);
      await refreshSnapshot();
    } catch (e) {
      notify(String(e), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleKillMoonlight = async () => {
    setBusyAction("kill_ml");
    try {
      const res = await api.killMoonlight();
      notify(res.message, !res.ok);
      await refreshSnapshot();
    } catch (e) {
      notify(String(e), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleRestartHost = async (engine: HostEngine) => {
    setBusyAction("restart_host");
    try {
      const res = await api.restartHost(engine);
      notify(res.message, !res.ok);
      await refreshSnapshot();
    } catch (e) {
      notify(String(e), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleOpenTsInAppLogin = async () => {
    setBusyAction("ts_login");
    try {
      const res = await api.openTailscaleInAppLogin();
      notify(res.message, !res.ok);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleQuickFix = async (actionId: string) => {
    if (actionId === "go_deploy") {
      setTab("deploy");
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
      await refreshSnapshot();
    } catch (e) {
      notify(String(e), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleSaveHost = async (profile: HostProfile) => {
    try {
      const updated = await api.upsertHostProfile(profile);
      setConfig(updated);
      notify(lang === "zh" ? `已保存主机 ${profile.name}` : `Saved host ${profile.name}`);
    } catch (e) {
      notify(String(e), true);
    }
  };

  const handleDeleteHost = async (hostId: string) => {
    try {
      const updated = await api.deleteHostProfile(hostId);
      setConfig(updated);
      notify(lang === "zh" ? "已删除主机配置" : "Deleted host profile");
    } catch (e) {
      notify(String(e), true);
    }
  };

  const handleLaunchStream = async (req: StreamLaunchRequest) => {
    setBusyAction("stream");
    try {
      const res = await api.launchStream(req);
      notify(res.message, !res.ok);
    } catch (e) {
      notify(String(e), true);
    } finally {
      setBusyAction(null);
    }
  };

  const handleFetchApps = async (ip: string): Promise<string[]> => {
    try {
      const apps = await api.fetchMoonlightApps(ip);
      notify(
        lang === "zh"
          ? `读取到 ${apps.length} 个可串流应用`
          : `Loaded ${apps.length} streamable app(s)`,
      );
      return apps;
    } catch (e) {
      notify(String(e), true);
      return [];
    }
  };

  const warnCount =
    snapshot?.diagnostics.filter((d) => d.severity === "warn" || d.severity === "error").length ?? 0;

  const navItems: { id: TabId; label: string; icon: typeof LayoutDashboard; badge?: number }[] = [
    { id: "overview", label: t.navOverview, icon: LayoutDashboard },
    { id: "deploy", label: t.navDeploy, icon: Rocket },
    { id: "hosts", label: t.navHosts, icon: Monitor },
    { id: "console", label: t.navConsole, icon: KeyRound },
    { id: "doctor", label: t.navDoctor, icon: Activity, badge: warnCount },
    { id: "rescue", label: t.navRescue, icon: LifeBuoy },
  ];

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-mark">
            <Zap size={18} />
          </div>
          <div>
            <div className="brand-title">TailStream</div>
            <div className="brand-sub">v1.0.0 · Win & Mac</div>
          </div>
        </div>

        <nav className="nav-list">
          {navItems.map((item) => {
            const Icon = item.icon;
            return (
              <button
                key={item.id}
                className={`nav-btn ${tab === item.id ? "active" : ""}`}
                onClick={() => setTab(item.id)}
              >
                <span className="nav-btn-left">
                  <Icon size={16} />
                  {item.label}
                </span>
                {item.badge ? <span className="nav-badge warn">{item.badge}</span> : null}
              </button>
            );
          })}
        </nav>

        <div className="sidebar-footer">
          <div className="env-pill">
            <strong>{snapshot?.hostname || "..."}</strong>
            <span className="mono">
              {snapshot?.tailscale.selfIp || (lang === "zh" ? "Tailscale 未上线" : "TS Offline")}
            </span>
          </div>
        </div>
      </aside>

      <div className="main-area">
        <header className="topbar">
          <div className="topbar-left">
            <span className="muted" style={{ fontSize: 12.5 }}>
              {t.appTagline}
            </span>
          </div>
          <div className="topbar-right">
            <button className="btn btn-sm" onClick={toggleLanguage}>
              <Languages size={14} />
              {lang === "zh" ? "EN" : "中文"}
            </button>
            <button
              className="btn btn-sm btn-primary"
              disabled={refreshing}
              onClick={refreshSnapshot}
            >
              <RefreshCw size={13} />
              {refreshing ? t.refreshing : t.refresh}
            </button>
          </div>
        </header>

        <main className="content-scroll">
          {tab === "overview" && (
            <OverviewTab
              t={t}
              lang={lang}
              snapshot={snapshot}
              busyAction={busyAction}
              onQuickFix={handleQuickFix}
              onNavigate={(next) => setTab(next as TabId)}
              onTailscaleToggle={handleTailscaleToggle}
              onOpenMoonlight={handleOpenMoonlight}
              onKillMoonlight={handleKillMoonlight}
              onOpenTsInAppLogin={handleOpenTsInAppLogin}
            />
          )}

          {tab === "deploy" && (
            <DeployTab
              t={t}
              lang={lang}
              snapshot={snapshot}
              config={config}
              deploying={deploying}
              logs={deployLogs}
              steps={deploySteps}
              summary={deploySummary}
              onUpdatePrefs={handleUpdatePrefs}
              onRunDeploy={handleRunDeploy}
              onClearLogs={() => setDeployLogs([])}
            />
          )}

          {tab === "hosts" && (
            <HostsTab
              t={t}
              lang={lang}
              snapshot={snapshot}
              config={config}
              busyAction={busyAction}
              onSaveHost={handleSaveHost}
              onDeleteHost={handleDeleteHost}
              onStream={handleLaunchStream}
              onFetchApps={handleFetchApps}
              onOpenInConsole={(h) => {
                setConsoleTarget({
                  ip: h.ip,
                  port: h.apiPort || 47990,
                  username: h.apiUsername || "admin",
                });
                setTab("console");
              }}
              onQuickPing={(ip) => {
                setDoctorTarget(ip);
                setDoctorAutoRun("ping");
                setTab("doctor");
              }}
              onQuickProbe={(ip) => {
                setDoctorTarget(ip);
                setDoctorAutoRun("probe");
                setTab("doctor");
              }}
            />
          )}

          {tab === "console" && (
            <ConsoleTab
              t={t}
              lang={lang}
              snapshot={snapshot}
              config={config}
              initialTarget={consoleTarget}
              onNotify={notify}
              onRefreshSnapshot={refreshSnapshot}
              onStream={handleLaunchStream}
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
              onKillMoonlight={handleKillMoonlight}
              onOpenMoonlight={handleOpenMoonlight}
              onRestartHost={handleRestartHost}
              onTailscaleToggle={handleTailscaleToggle}
              onQuickFix={handleQuickFix}
            />
          )}
        </main>
      </div>

      {toast && (
        <div className={`toast ${toast.isError ? "error" : "ok"}`}>
          <span>{toast.msg}</span>
        </div>
      )}
    </div>
  );
}
export default App;
