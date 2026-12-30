import { Lock, Power, RefreshCw, Shield, Skull, Zap } from "lucide-react";
import { Dict } from "../i18n";
import { HostEngine, Language, SystemSnapshot } from "../types";

interface Props {
  t: Dict;
  lang: Language;
  snapshot: SystemSnapshot | null;
  busyAction: string | null;
  onKillMoonlight: () => void;
  onOpenMoonlight: () => void;
  onRestartHost: (engine: HostEngine) => void;
  onTailscaleToggle: (up: boolean) => void;
  onQuickFix: (actionId: string) => void;
}

export function RescueTab({
  t,
  lang,
  snapshot,
  busyAction,
  onKillMoonlight,
  onOpenMoonlight,
  onRestartHost,
  onTailscaleToggle,
  onQuickFix,
}: Props) {
  const isWin = snapshot?.os === "windows";
  const isMac = snapshot?.os === "macos";

  return (
    <div>
      <div className="page-header">
        <div>
          <h1 className="page-title">{t.rescueTitle}</h1>
          <p className="page-sub">{t.rescueSub}</p>
        </div>
      </div>

      <div className="grid-2">
        <div className="card">
          <h3 className="card-title">
            <Skull size={16} color="#f87171" />
            {t.rescueKillTitle}
          </h3>
          <p className="muted" style={{ margin: 0 }}>
            {t.rescueKillDesc}
          </p>
          <div className="btn-row">
            <button
              className="btn btn-danger"
              disabled={busyAction !== null}
              onClick={onKillMoonlight}
            >
              <Skull size={14} />
              {t.forceKillMoonlight}
            </button>
            <button
              className="btn"
              disabled={busyAction !== null}
              onClick={onOpenMoonlight}
            >
              {t.openMoonlight}
            </button>
          </div>
          <small className="muted">
            {lang === "zh"
              ? "小技巧：正常串流时按 Control + Option + Shift + Q（Win 为 Ctrl+Alt+Shift+Q）可安全退出。"
              : "Shortcut: Ctrl + Option + Shift + Q (Ctrl+Alt+Shift+Q on Win) cleanly exits an active stream."}
          </small>
        </div>

        <div className="card">
          <h3 className="card-title">
            <RefreshCw size={16} color="#38bdf8" />
            {t.rescueRestartHostTitle}
          </h3>
          <p className="muted" style={{ margin: 0 }}>
            {t.rescueRestartHostDesc}
          </p>
          <div className="btn-row">
            {isWin && (
              <button
                className="btn btn-primary"
                disabled={busyAction !== null}
                onClick={() => onRestartHost("apollo")}
              >
                <RefreshCw size={14} />
                {lang === "zh" ? "重启 Apollo 服务" : "Restart Apollo"}
              </button>
            )}
            <button
              className="btn"
              disabled={busyAction !== null}
              onClick={() => onRestartHost("sunshine")}
            >
              <RefreshCw size={14} />
              {lang === "zh" ? "重启 Sunshine 服务" : "Restart Sunshine"}
            </button>
          </div>
        </div>

        <div className="card">
          <h3 className="card-title">
            <Power size={16} color="#4ade80" />
            {t.rescueTsTitle}
          </h3>
          <p className="muted" style={{ margin: 0 }}>
            {t.rescueTsDesc}
          </p>
          <div className="btn-row">
            <button
              className="btn btn-primary"
              disabled={busyAction !== null}
              onClick={() => onTailscaleToggle(true)}
            >
              {t.startTailscale}
            </button>
            <button
              className="btn"
              disabled={busyAction !== null}
              onClick={() => onTailscaleToggle(false)}
            >
              {t.stopTailscale}
            </button>
          </div>
        </div>

        {isWin && (
          <div className="card">
            <h3 className="card-title">
              <Shield size={16} color="#fbbf24" />
              {t.rescueWinTuneTitle}
            </h3>
            <p className="muted" style={{ margin: 0 }}>
              {t.rescueWinTuneDesc}
            </p>
            <div className="btn-row">
              <button
                className="btn btn-primary"
                disabled={busyAction !== null}
                onClick={() => onQuickFix("fix_firewall")}
              >
                <Shield size={14} />
                {lang === "zh" ? "放行防火墙端口" : "Fix Firewall"}
              </button>
              <button
                className="btn"
                disabled={busyAction !== null}
                onClick={() => onQuickFix("disable_sleep")}
              >
                <Zap size={14} />
                {lang === "zh" ? "关闭 AC 自动睡眠" : "Disable AC Sleep"}
              </button>
            </div>
          </div>
        )}

        {isMac && (
          <div className="card">
            <h3 className="card-title">
              <Lock size={16} color="#a78bfa" />
              {t.rescueMacPrivTitle}
            </h3>
            <p className="muted" style={{ margin: 0 }}>
              {t.rescueMacPrivDesc}
            </p>
            <div className="btn-row">
              <button
                className="btn btn-primary"
                disabled={busyAction !== null}
                onClick={() => onQuickFix("open_mac_privacy")}
              >
                <Lock size={14} />
                {lang === "zh" ? "打开屏幕录制权限" : "Open Screen Recording Privacy"}
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
