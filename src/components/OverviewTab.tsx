import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Cpu,
  Monitor,
  Network,
  Play,
  Power,
  ShieldAlert,
  Skull,
  KeyRound,
} from "lucide-react";
import { Dict } from "../i18n";
import { Language, SystemSnapshot } from "../types";

interface Props {
  t: Dict;
  lang: Language;
  snapshot: SystemSnapshot | null;
  busyAction: string | null;
  onQuickFix: (actionId: string) => void;
  onNavigate: (tab: string) => void;
  onTailscaleToggle: (up: boolean) => void;
  onOpenMoonlight: () => void;
  onKillMoonlight: () => void;
  onOpenTsInAppLogin: () => void;
}

export function OverviewTab({
  t,
  lang,
  snapshot,
  busyAction,
  onQuickFix,
  onNavigate,
  onTailscaleToggle,
  onOpenMoonlight,
  onKillMoonlight,
  onOpenTsInAppLogin,
}: Props) {
  if (!snapshot) {
    return (
      <div className="card">
        <span className="muted">{t.refreshing}</span>
      </div>
    );
  }

  const ts = snapshot.tailscale;
  const ml = snapshot.moonlight;
  const hostActive = snapshot.apollo.installed ? snapshot.apollo : snapshot.sunshine;
  const hostLabel = snapshot.apollo.installed
    ? "Apollo"
    : snapshot.sunshine.installed
      ? "Sunshine"
      : snapshot.os === "windows"
        ? "Apollo / Sunshine"
        : "Sunshine";

  const tsRunning = ts.backendState === "Running";

  return (
    <div>
      <div className="page-header">
        <div>
          <h1 className="page-title">{t.overviewTitle}</h1>
          <p className="page-sub">{t.overviewSub}</p>
        </div>
        <span className="badge info mono">
          {snapshot.os} / {snapshot.arch} · {snapshot.hostname}
        </span>
      </div>

      <div className="grid-4">
        {/* Tailscale Card */}
        <div className="card">
          <div className="card-header">
            <span className="card-title">
              <Network size={16} />
              {t.cardTailscale}
            </span>
            <span className={`badge ${tsRunning ? "ok" : ts.installed ? "warn" : "error"}`}>
              {tsRunning ? t.running : ts.installed ? ts.backendState : t.notInstalled}
            </span>
          </div>
          <div className="stat-value mono">{ts.selfIp || "—"}</div>
          <div className="stat-meta">
            {ts.version ? `v${ts.version}` : t.notInstalled} · {ts.peers.length}{" "}
            {lang === "zh" ? "台同网设备" : "peers"}
          </div>
          <div className="btn-row">
            {ts.installed && (
              <button
                className={`btn btn-sm ${tsRunning ? "" : "btn-primary"}`}
                disabled={busyAction !== null}
                onClick={() => onTailscaleToggle(!tsRunning)}
              >
                <Power size={13} />
                {tsRunning ? t.stopTailscale : t.startTailscale}
              </button>
            )}
            <button
              className="btn btn-sm"
              disabled={busyAction !== null}
              onClick={onOpenTsInAppLogin}
            >
              <KeyRound size={13} />
              {t.tailscaleInAppLogin}
            </button>
          </div>
        </div>

        {/* Moonlight Card */}
        <div className="card">
          <div className="card-header">
            <span className="card-title">
              <Monitor size={16} />
              {t.cardMoonlight}
            </span>
            <span className={`badge ${ml.installed ? "ok" : "info"}`}>
              {ml.installed ? (ml.running ? t.running : t.installed) : t.notInstalled}
            </span>
          </div>
          <div className="stat-value">{ml.version ? `v${ml.version}` : ml.installed ? t.installed : "—"}</div>
          <div className="stat-meta">
            {ml.running && ml.pid
              ? `PID ${ml.pid}`
              : ml.path || (lang === "zh" ? "未检测到客户端" : "Client not installed")}
          </div>
          <div className="btn-row">
            {ml.installed ? (
              <>
                <button
                  className="btn btn-sm btn-primary"
                  disabled={busyAction !== null}
                  onClick={onOpenMoonlight}
                >
                  <Play size={13} />
                  {t.openMoonlight}
                </button>
                <button
                  className="btn btn-sm btn-danger"
                  disabled={busyAction !== null}
                  onClick={onKillMoonlight}
                >
                  <Skull size={13} />
                  {t.forceKillMoonlight}
                </button>
              </>
            ) : (
              <button className="btn btn-sm btn-primary" onClick={() => onNavigate("deploy")}>
                {t.navDeploy}
              </button>
            )}
          </div>
        </div>

        {/* Host Card */}
        <div className="card">
          <div className="card-header">
            <span className="card-title">
              <Cpu size={16} />
              {t.cardHost}
            </span>
            <span
              className={`badge ${hostActive.installed ? (hostActive.running ? "ok" : "warn") : "info"}`}
            >
              {hostActive.installed ? (hostActive.running ? t.running : t.installed) : t.notInstalled}
            </span>
          </div>
          <div className="stat-value">{hostLabel}</div>
          <div className="stat-meta">
            {hostActive.installed
              ? hostActive.version || hostActive.path || t.installed
              : lang === "zh"
                ? "作为被控主机时前往一键部署"
                : "Install via One-Click Deploy if hosting"}
          </div>
          <div className="btn-row">
            <button className="btn btn-sm" onClick={() => onNavigate("console")}>
              {t.navConsole}
            </button>
            <button className="btn btn-sm" onClick={() => onNavigate("deploy")}>
              {t.navDeploy}
            </button>
          </div>
        </div>

        {/* Network / Virtual Display Card */}
        <div className="card">
          <div className="card-header">
            <span className="card-title">
              <Activity size={16} />
              {t.cardNetwork}
            </span>
            <span
              className={`badge ${
                ts.proxyTunDetected || ts.ferryTsnetConflict
                  ? "warn"
                  : ts.hasSystem100Route
                    ? "ok"
                    : "info"
              }`}
            >
              {ts.proxyTunDetected
                ? "TUN"
                : ts.ferryTsnetConflict
                  ? "Ferry"
                  : ts.hasSystem100Route
                    ? "100.x OK"
                    : "Pending"}
            </span>
          </div>
          <div className="stat-value">
            {snapshot.windowsHost
              ? snapshot.windowsHost.sudovdaInstalled
                ? "SudoVDA OK"
                : snapshot.windowsHost.vddInstalled
                  ? "VDD OK"
                  : lang === "zh"
                    ? "无虚拟屏"
                    : "No Virtual Display"
              : ts.hasSystem100Route
                ? "100.64/10 OK"
                : lang === "zh"
                  ? "无系统 100.x 路由"
                  : "No 100.x Route"}
          </div>
          <div className="stat-meta">
            {ts.proxyTunDetected
              ? ts.proxyTunDetail
              : ts.ferryTsnetConflict
                ? lang === "zh"
                  ? "检测到 Ferry 内置 tsnet（无系统路由）"
                  : "Ferry built-in tsnet detected"
                : lang === "zh"
                  ? "未检测到代理 TUN 路由冲突"
                  : "No proxy TUN conflict detected"}
          </div>
          <div className="btn-row">
            <button className="btn btn-sm" onClick={() => onNavigate("doctor")}>
              {t.navDoctor}
            </button>
          </div>
        </div>
      </div>

      {/* Live Diagnostics Summary */}
      <div className="card">
        <div className="card-header">
          <h3 className="card-title">
            <ShieldAlert size={16} />
            {t.liveDiagnostics}
          </h3>
          <span className="muted" style={{ fontSize: 12 }}>
            {snapshot.timestamp}
          </span>
        </div>

        <div className="diag-list">
          {snapshot.diagnostics.map((d) => (
            <div key={d.id} className={`diag-item ${d.severity}`}>
              <div>
                <div className="diag-title" style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  {d.severity === "ok" ? (
                    <CheckCircle2 size={15} color="#22c55e" />
                  ) : (
                    <AlertTriangle
                      size={15}
                      color={d.severity === "error" ? "#ef4444" : "#f59e0b"}
                    />
                  )}
                  <span>{lang === "zh" ? d.titleZh : d.titleEn}</span>
                </div>
                <div className="diag-detail">{lang === "zh" ? d.detailZh : d.detailEn}</div>
                {(lang === "zh" ? d.fixHintZh : d.fixHintEn) && (
                  <div className="diag-hint">
                    → {lang === "zh" ? d.fixHintZh : d.fixHintEn}
                  </div>
                )}
              </div>
              {d.quickAction && (
                <button
                  className="btn btn-sm btn-primary"
                  disabled={busyAction !== null}
                  onClick={() => onQuickFix(d.quickAction!)}
                >
                  {t.quickFix}
                </button>
              )}
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}
