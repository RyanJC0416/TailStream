import { useEffect, useState } from "react";
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Copy,
  MonitorOff,
  Radio,
  ShieldAlert,
} from "lucide-react";
import { api } from "../api";
import { Dict } from "../i18n";
import {
  AppConfig,
  BuiltinTsnetStatus,
  Language,
  PingResult,
  PortProbeResult,
  SystemSnapshot,
} from "../types";

interface Props {
  t: Dict;
  lang: Language;
  snapshot: SystemSnapshot | null;
  tsnet: BuiltinTsnetStatus | null;
  config: AppConfig;
  initialTarget: string;
  autoRunMode: "ping" | "probe" | null;
  onClearAutoRun: () => void;
  onQuickFix: (actionId: string) => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

export function DoctorTab({
  t,
  lang,
  snapshot,
  tsnet,
  config,
  initialTarget,
  autoRunMode,
  onClearAutoRun,
  onQuickFix,
  onNotify,
}: Props) {
  const activePeers = (tsnet?.peers?.length ? tsnet.peers : snapshot?.tailscale.peers) ?? [];
  const defaultPeerIp =
    activePeers.find((p) => p.os.toLowerCase().includes("win"))?.ip ||
    activePeers[0]?.ip ||
    "";
  const [target, setTarget] = useState(
    initialTarget || config.hosts[0]?.ip || defaultPeerIp,
  );
  const [pingRes, setPingRes] = useState<PingResult | null>(null);
  const [portRes, setPortRes] = useState<PortProbeResult | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [proxyRules, setProxyRules] = useState("");
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    api.getProxyBypassRules().then(setProxyRules).catch(() => {});
  }, []);

  useEffect(() => {
    if (initialTarget) {
      setTarget(initialTarget);
    }
  }, [initialTarget]);

  const runPing = async (ipOverride?: string) => {
    const ip = (ipOverride ?? target).trim();
    if (!ip) return;
    setBusy("ping");
    try {
      const res = await api.runTailscalePing(ip, 3);
      setPingRes(res);
      onNotify(res.summary, !res.ok);
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  const runProbe = async (ipOverride?: string) => {
    const ip = (ipOverride ?? target).trim();
    if (!ip) return;
    setBusy("probe");
    try {
      const res = await api.probeHostPorts(ip);
      setPortRes(res);
      onNotify(
        lang === "zh"
          ? `端口探测完成：${res.reachableCount}/${res.ports.length} 个端口开放`
          : `Port probe done: ${res.reachableCount}/${res.ports.length} ports open`,
        res.reachableCount === 0,
      );
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  useEffect(() => {
    if (autoRunMode && initialTarget) {
      if (autoRunMode === "ping") runPing(initialTarget);
      if (autoRunMode === "probe") runProbe(initialTarget);
      onClearAutoRun();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [autoRunMode, initialTarget]);

  const copyRules = async () => {
    try {
      await navigator.clipboard.writeText(proxyRules);
      setCopied(true);
      onNotify(lang === "zh" ? "已复制代理放行规则" : "Copied proxy bypass rules");
      setTimeout(() => setCopied(false), 1800);
    } catch {
      onNotify(lang === "zh" ? "复制失败，请手动选中复制" : "Clipboard copy failed", true);
    }
  };

  const peerChips = activePeers
    .filter((p) => p.ip !== tsnet?.selfIp && p.ip !== snapshot?.tailscale.selfIp)
    .slice(0, 6);

  return (
    <div>
      <div className="page-header">
        <div>
          <h1 className="page-title">{t.doctorTitle}</h1>
          <p className="page-sub">{t.doctorSub}</p>
        </div>
      </div>

      {/* Ping & Port Probe */}
      <div className="card" style={{ marginBottom: 18 }}>
        <h3 className="card-title">
          <Activity size={16} />
          {t.pingProbeCard}
        </h3>

        {peerChips.length > 0 && (
          <div className="btn-row">
            {peerChips.map((p) => (
              <button
                key={p.id}
                className={`btn btn-sm ${target === p.ip ? "btn-primary" : ""}`}
                onClick={() => setTarget(p.ip)}
              >
                {p.hostName} ({p.ip})
              </button>
            ))}
          </div>
        )}

        <div className="btn-row">
          <input
            className="input mono"
            style={{ flex: 1, minWidth: 220 }}
            placeholder={t.pingTargetPlaceholder}
            value={target}
            onChange={(e) => setTarget(e.target.value)}
          />
          <button
            className="btn btn-primary"
            disabled={busy !== null || !target.trim()}
            onClick={() => runPing()}
          >
            <Activity size={14} />
            {t.runPing}
          </button>
          <button
            className="btn"
            disabled={busy !== null || !target.trim()}
            onClick={() => runProbe()}
          >
            <Radio size={14} />
            {t.runPortProbe}
          </button>
        </div>

        {pingRes && (
          <div className={`diag-item ${pingRes.isDirect ? "ok" : pingRes.ok ? "warn" : "error"}`}>
            <div style={{ width: "100%" }}>
              <div className="card-header" style={{ marginBottom: 6 }}>
                <strong>
                  {pingRes.target} — {pingRes.summary}
                </strong>
                <span className={`badge ${pingRes.isDirect ? "ok" : pingRes.ok ? "warn" : "error"}`}>
                  {pingRes.isDirect ? t.direct : pingRes.ok ? t.relayed : "Offline"}
                </span>
              </div>
              <div className="terminal-box" style={{ maxHeight: 140 }}>
                {pingRes.rawOutput || "(empty)"}
              </div>
            </div>
          </div>
        )}

        {portRes && (
          <div className="port-grid">
            {portRes.ports.map((p) => (
              <div key={p.port} className="port-pill">
                <div>
                  <div className="mono" style={{ fontWeight: 600 }}>
                    :{p.port}
                  </div>
                  <div className="muted" style={{ fontSize: 11.5 }}>
                    {p.label}
                  </div>
                </div>
                <span className={`badge ${p.open ? "ok" : "error"}`}>
                  {p.open ? `${p.latencyMs ?? 0}ms` : "Closed"}
                </span>
              </div>
            ))}
          </div>
        )}
      </div>

      {/* Live Local Diagnostics */}
      {snapshot && (
        <div className="card" style={{ marginBottom: 18 }}>
          <h3 className="card-title">
            <ShieldAlert size={16} />
            {t.liveDiagnostics}
          </h3>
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
                    {lang === "zh" ? d.titleZh : d.titleEn}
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
                    onClick={() => onQuickFix(d.quickAction!)}
                  >
                    {t.quickFix}
                  </button>
                )}
              </div>
            ))}
          </div>
        </div>
      )}

      {/* Proxy TUN Bypass Rules + Headless Monitor-Off Guide */}
      <div className="grid-2">
        <div className="card">
          <div className="card-header">
            <h3 className="card-title">{t.proxyRulesCard}</h3>
            <button className="btn btn-sm" onClick={copyRules}>
              <Copy size={13} />
              {copied ? t.copied : t.copy}
            </button>
          </div>
          <p className="muted" style={{ margin: 0, fontSize: 12.5 }}>
            {t.proxyRulesDesc}
          </p>
          <div className="code-block">{proxyRules}</div>
        </div>

        <div className="card">
          <h3 className="card-title">
            <MonitorOff size={16} />
            {t.headlessGuideCard}
          </h3>
          {lang === "zh" ? (
            <div className="diag-detail" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
              <div>
                <strong>1. 为什么关物理显示器会卡死？</strong>
                <br />
                DP/HDMI 显示器断电后 Windows 会注销该屏幕变成 0 台显示器，DXGI 抓屏立即定格。
              </div>
              <div>
                <strong>2. Apollo 虚拟屏最佳拓扑（一次设置终身记忆）：</strong>
                <br />
                • 在主机端通过「一键部署」装好 Apollo（自带 SudoVDA）并勾选关闭 AC 自动睡眠；
                <br />
                • 在客户端连上 Apollo 的 <span className="mono">Virtual Display</span> 应用；
                <br />
                • 首次在实体屏亮着的状态下连接时，打开 Windows 显示设置选一次「<strong>仅在 2 上显示</strong>」（虚拟屏）；
                <br />
                • 以后 Windows 会自动记住：Moonlight 一连自动熄灭实体屏、断开自动点亮实体屏；<strong>直接按电源键关掉实体显示器也完全丝滑不卡死</strong>。
              </div>
              <div>
                <strong>3. macOS 作主机时的无头建议：</strong>
                <br />
                macOS 主机端使用 Homebrew Sunshine，若需合盖/息屏串流，配合 BetterDisplay 虚拟屏或 10 元 HDMI 显卡欺骗器即可。
              </div>
            </div>
          ) : (
            <div className="diag-detail" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
              <div>
                <strong>1. Why does turning off the monitor freeze Moonlight?</strong>
                <br />
                Powering off a DP/HDMI monitor leaves Windows with 0 active displays, freezing DXGI capture immediately.
              </div>
              <div>
                <strong>2. Apollo Headless Topology (set once, Windows remembers forever):</strong>
                <br />
                • Deploy Apollo (bundles SudoVDA) and disable AC sleep via One-Click Deploy;
                <br />
                • Launch <span className="mono">Virtual Display</span> from TailStream / Moonlight;
                <br />
                • On first connection with physical monitor on, set Windows Display Settings to <strong>Show only on 2</strong> (virtual display);
                <br />
                • Windows remembers this topology: streaming automatically blanks the physical screen and restores it on disconnect — powering off the monitor never freezes again.
              </div>
              <div>
                <strong>3. macOS as Host:</strong>
                <br />
                Use Homebrew Sunshine on macOS; pair with BetterDisplay or an HDMI dummy plug for clamshell streaming.
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
