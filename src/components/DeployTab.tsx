import { useState } from "react";
import { CheckCircle2, Loader2, Rocket, Terminal, Trash2, AlertTriangle } from "lucide-react";
import { Dict } from "../i18n";
import {
  AppConfig,
  AppRole,
  DeployLogEvent,
  DeployRequest,
  DeployStepEvent,
  DeploySummary,
  HostEngine,
  Language,
  SystemSnapshot,
} from "../types";

interface Props {
  t: Dict;
  lang: Language;
  snapshot: SystemSnapshot | null;
  config: AppConfig;
  deploying: boolean;
  logs: DeployLogEvent[];
  steps: Record<string, DeployStepEvent>;
  summary: DeploySummary | null;
  onUpdatePrefs: (role: AppRole, engine: HostEngine) => void;
  onRunDeploy: (req: DeployRequest) => void;
  onClearLogs: () => void;
}

export function DeployTab({
  t,
  lang,
  snapshot,
  config,
  deploying,
  logs,
  steps,
  summary,
  onUpdatePrefs,
  onRunDeploy,
  onClearLogs,
}: Props) {
  const isWin = snapshot?.os === "windows";
  const [role, setRole] = useState<AppRole>(config.role);
  const [engine, setEngine] = useState<HostEngine>(config.preferredEngine);

  const [installTailscale, setInstallTailscale] = useState(true);
  const [startTailscale, setStartTailscale] = useState(true);
  const [installMoonlight, setInstallMoonlight] = useState(true);
  const [installHost, setInstallHost] = useState(true);
  const [backupSunshine, setBackupSunshine] = useState(true);
  const [installVdd, setInstallVdd] = useState(true);
  const [configureFirewall, setConfigureFirewall] = useState(true);
  const [disableAcSleep, setDisableAcSleep] = useState(true);

  const wantsClient = role === "client" || role === "dual";
  const wantsHost = role === "host" || role === "dual";

  const handleRole = (next: AppRole) => {
    setRole(next);
    onUpdatePrefs(next, engine);
  };

  const handleEngine = (next: HostEngine) => {
    setEngine(next);
    onUpdatePrefs(role, next);
  };

  const handleStart = () => {
    onRunDeploy({
      role,
      hostEngine: engine,
      installTailscale,
      startTailscale,
      installMoonlight: wantsClient && installMoonlight,
      installHost: wantsHost && installHost,
      installVddForSunshine: isWin && wantsHost && engine === "sunshine" && installVdd,
      configureFirewall: wantsHost && configureFirewall,
      disableAcSleep: wantsHost && disableAcSleep,
      backupExistingSunshine: isWin && wantsHost && engine === "apollo" && backupSunshine,
    });
  };

  const stepList = Object.values(steps);

  return (
    <div>
      <div className="page-header">
        <div>
          <h1 className="page-title">{t.deployTitle}</h1>
          <p className="page-sub">{t.deploySub}</p>
        </div>
        <button
          className="btn btn-primary"
          disabled={deploying}
          onClick={handleStart}
        >
          {deploying ? <Loader2 size={15} className="spin" /> : <Rocket size={15} />}
          {deploying ? t.deploying : t.startDeploy}
        </button>
      </div>

      <div className="grid-2">
        <div className="card">
          <h3 className="card-title">{t.selectRole}</h3>
          <div className="segment-group">
            {(
              [
                ["client", t.roleClient, lang === "zh" ? "装 Tailscale + Moonlight" : "Tailscale + Moonlight"],
                [
                  "host",
                  t.roleHost,
                  lang === "zh"
                    ? "装 Tailscale + Apollo/Sunshine + 调优"
                    : "Tailscale + Apollo/Sunshine + Tuning",
                ],
                [
                  "dual",
                  t.roleDual,
                  lang === "zh" ? "既能控制别人也能被别人连" : "Full bidirectional Host + Client",
                ],
              ] as [AppRole, string, string][]
            ).map(([val, label, desc]) => (
              <button
                key={val}
                type="button"
                className={`choice-card ${role === val ? "selected" : ""}`}
                onClick={() => handleRole(val)}
              >
                <strong>{label}</strong>
                <small>{desc}</small>
              </button>
            ))}
          </div>

          {wantsHost && (
            <>
              <div className="divider" />
              <h3 className="card-title">{t.selectEngine}</h3>
              <div className="segment-group">
                <button
                  type="button"
                  className={`choice-card ${engine === "apollo" ? "selected" : ""}`}
                  onClick={() => handleEngine("apollo")}
                >
                  <strong>Apollo (SudoVDA)</strong>
                  <small>{t.apolloDesc}</small>
                </button>
                <button
                  type="button"
                  className={`choice-card ${engine === "sunshine" ? "selected" : ""}`}
                  onClick={() => handleEngine("sunshine")}
                >
                  <strong>Sunshine (Official)</strong>
                  <small>{t.sunshineDesc}</small>
                </button>
              </div>
              {!isWin && engine === "apollo" && (
                <div className="diag-item warn" style={{ padding: "8px 10px" }}>
                  <div className="diag-detail">
                    {lang === "zh"
                      ? "提示：Apollo 的 SudoVDA 虚拟屏驱动仅支持 Windows；在 macOS 上作为主机部署时，会自动为你安装官方 Sunshine（Homebrew）。"
                      : "Note: Apollo SudoVDA is Windows-only; deploying Host on macOS will automatically use official Sunshine via Homebrew."}
                  </div>
                </div>
              )}
            </>
          )}
        </div>

        <div className="card">
          <h3 className="card-title">{t.deployOptions}</h3>
          <div className="check-list">
            <label className="check-row">
              <input
                type="checkbox"
                checked={installTailscale}
                onChange={(e) => setInstallTailscale(e.target.checked)}
              />
              <span>{t.optInstallTs}</span>
            </label>
            <label className="check-row">
              <input
                type="checkbox"
                checked={startTailscale}
                onChange={(e) => setStartTailscale(e.target.checked)}
              />
              <span>{t.optStartTs}</span>
            </label>
            {wantsClient && (
              <label className="check-row">
                <input
                  type="checkbox"
                  checked={installMoonlight}
                  onChange={(e) => setInstallMoonlight(e.target.checked)}
                />
                <span>{t.optInstallMl}</span>
              </label>
            )}
            {wantsHost && (
              <>
                <label className="check-row">
                  <input
                    type="checkbox"
                    checked={installHost}
                    onChange={(e) => setInstallHost(e.target.checked)}
                  />
                  <span>{t.optInstallHost}</span>
                </label>
                {isWin && engine === "apollo" && (
                  <label className="check-row">
                    <input
                      type="checkbox"
                      checked={backupSunshine}
                      onChange={(e) => setBackupSunshine(e.target.checked)}
                    />
                    <span>{t.optBackupSunshine}</span>
                  </label>
                )}
                {isWin && engine === "sunshine" && (
                  <label className="check-row">
                    <input
                      type="checkbox"
                      checked={installVdd}
                      onChange={(e) => setInstallVdd(e.target.checked)}
                    />
                    <span>{t.optInstallVdd}</span>
                  </label>
                )}
                {isWin && (
                  <>
                    <label className="check-row">
                      <input
                        type="checkbox"
                        checked={configureFirewall}
                        onChange={(e) => setConfigureFirewall(e.target.checked)}
                      />
                      <span>{t.optWinFirewall}</span>
                    </label>
                    <label className="check-row">
                      <input
                        type="checkbox"
                        checked={disableAcSleep}
                        onChange={(e) => setDisableAcSleep(e.target.checked)}
                      />
                      <span>{t.optWinSleep}</span>
                    </label>
                  </>
                )}
              </>
            )}
          </div>
        </div>
      </div>

      {/* Live Step Pills */}
      {stepList.length > 0 && (
        <div className="card" style={{ marginBottom: 16 }}>
          <div className="btn-row">
            {stepList.map((s) => (
              <span
                key={s.stepId}
                className={`badge ${
                  s.status === "done"
                    ? "ok"
                    : s.status === "error"
                      ? "error"
                      : s.status === "warn"
                        ? "warn"
                        : "info"
                }`}
              >
                {s.stepId}: {s.message}
              </span>
            ))}
          </div>
        </div>
      )}

      {summary && (
        <div className={`diag-item ${summary.ok ? "ok" : "error"}`} style={{ marginBottom: 16 }}>
          <div>
            <div className="diag-title" style={{ display: "flex", alignItems: "center", gap: 6 }}>
              {summary.ok ? <CheckCircle2 size={15} color="#22c55e" /> : <AlertTriangle size={15} color="#ef4444" />}
              {summary.ok
                ? lang === "zh"
                  ? "一键部署完成"
                  : "Deployment completed"
                : lang === "zh"
                  ? "部署存在错误，请查看日志"
                  : "Deployment finished with errors"}
            </div>
            {summary.warnings.map((w, i) => (
              <div key={i} className="diag-hint">
                ⚠ {w}
              </div>
            ))}
            {summary.errors.map((e, i) => (
              <div key={i} className="diag-detail" style={{ color: "#fca5a5" }}>
                ✖ {e}
              </div>
            ))}
          </div>
        </div>
      )}

      {/* Streaming Logs */}
      <div className="card">
        <div className="card-header">
          <h3 className="card-title">
            <Terminal size={15} />
            {t.deployLogs}
          </h3>
          <button className="btn btn-sm" onClick={onClearLogs}>
            <Trash2 size={13} />
            {t.clearLogs}
          </button>
        </div>
        <div className="terminal-box">
          {logs.length === 0 ? (
            <span className="muted">
              {lang === "zh"
                ? "点击右上角「开始一键部署」后，这里会实时输出安装与配置命令的真实日志..."
                : "Click 'Run One-Click Deploy' to view live deployment output here..."}
            </span>
          ) : (
            logs.map((l, idx) => (
              <div key={idx} className={`log-line-${l.level}`}>
                <span className="muted">[{l.timestamp}] </span>
                {l.line}
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
