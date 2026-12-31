import { useState } from "react";
import {
  CheckCircle2,
  Globe,
  KeyRound,
  Lock,
  RefreshCw,
  Rocket,
  Shield,
  Terminal,
  Trash2,
  Zap,
} from "lucide-react";
import { api } from "../api";
import {
  BuiltinTsnetStatus,
  DeployLogEvent,
  DeployRequest,
  HostConsoleSnapshot,
  HostEngine,
  Language,
  SystemSnapshot,
} from "../types";

interface Props {
  lang: Language;
  snapshot: SystemSnapshot | null;
  tsnet: BuiltinTsnetStatus | null;
  deploying: boolean;
  deployLogs: DeployLogEvent[];
  onRunDeploy: (req: DeployRequest) => void;
  onClearLogs: () => void;
  onRefreshAll: () => void;
  onNotify: (msg: string, isError?: boolean) => void;
}

export function HostModeTab({
  lang,
  snapshot,
  tsnet,
  deploying,
  deployLogs,
  onRunDeploy,
  onClearLogs,
  onRefreshAll,
  onNotify,
}: Props) {
  const isWin = snapshot?.os === "windows";
  const [engine, setEngine] = useState<HostEngine>(isWin ? "apollo" : "sunshine");
  const [installVdd, setInstallVdd] = useState(true);
  const [showLogs, setShowLogs] = useState(false);

  // Local Host Console (127.0.0.1:47990) — Zero External Browser!
  const [apiUser, setApiUser] = useState("admin");
  const [apiPass, setApiPass] = useState("");
  const [hostConsole, setHostConsole] = useState<HostConsoleSnapshot | null>(null);
  const [pinInput, setPinInput] = useState("");
  const [pinClientName, setPinClientName] = useState("Remote Mac/Win");
  const [newUser, setNewUser] = useState("admin");
  const [newPass, setNewPass] = useState("");
  const [busy, setBusy] = useState<string | null>(null);

  const hostInstalled = Boolean(snapshot?.apollo.installed || snapshot?.sunshine.installed);
  const hostRunning = Boolean(snapshot?.apollo.running || snapshot?.sunshine.running);
  const bridgeOn = Boolean(tsnet?.hostBridgeEnabled);
  const toggleHostBridge = async () => {
    setBusy("bridge");
    try {
      if (tsnet?.backendState !== "Running") {
        onNotify(
          lang === "zh"
            ? "请先登录「内置 Tailscale」，再开启本机被控桥接"
            : "Please sign in to built-in Tailscale first",
          true,
        );
        return;
      }
      const res = await api.tsnetSetHostBridge(!bridgeOn);
      onNotify(res.message, !res.ok);
      onRefreshAll();
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  const handleOneClickHostSetup = () => {
    setShowLogs(true);
    onRunDeploy({
      role: "host",
      hostEngine: engine,
      installTailscale: false, // Built-in tsnet handles networking!
      startTailscale: false,
      installMoonlight: false, // Built-in Moonlight player handles client!
      installHost: true,
      installVddForSunshine: isWin && engine === "sunshine" && installVdd,
      configureFirewall: isWin,
      disableAcSleep: isWin,
      backupExistingSunshine: isWin && engine === "apollo",
    });
  };

  const connectLocalHostApi = async () => {
    setBusy("connect");
    try {
      const res = await api.inspectHostConsole("127.0.0.1", 47990, apiUser.trim(), apiPass);
      setHostConsole(res);
      onNotify(res.message, !res.authenticated);
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  const handleApprovePin = async () => {
    setBusy("pin");
    try {
      const res = await api.submitHostPin(
        "127.0.0.1",
        47990,
        apiUser.trim(),
        apiPass,
        pinInput.trim(),
        pinClientName.trim(),
      );
      onNotify(res.message);
      setPinInput("");
      await connectLocalHostApi();
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  const handleInitLocalCreds = async () => {
    setBusy("creds");
    try {
      const res = await api.initOrUpdateHostCredentials(
        "127.0.0.1",
        47990,
        apiUser.trim(),
        apiPass,
        newUser.trim(),
        newPass,
      );
      onNotify(res.message);
      setApiUser(newUser.trim());
      setApiPass(newPass);
      setNewPass("");
      await connectLocalHostApi();
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  const handleToggleRemoteApi = async (allow: boolean) => {
    setBusy("remote");
    try {
      const res = await api.setHostRemoteApiAccess(
        "127.0.0.1",
        47990,
        apiUser.trim(),
        apiPass,
        allow,
      );
      onNotify(res.message);
      await connectLocalHostApi();
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  const handleUnpairClient = async (uuid: string) => {
    setBusy(uuid);
    try {
      const res = await api.unpairHostClient("127.0.0.1", 47990, apiUser.trim(), apiPass, uuid);
      onNotify(res.message);
      await connectLocalHostApi();
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  const handleRestartLocal = async () => {
    setBusy("restart");
    try {
      const res = await api.restartHost(snapshot?.apollo.installed ? "apollo" : "sunshine");
      onNotify(res.message, !res.ok);
      onRefreshAll();
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  return (
    <div>
      <div className="page-header">
        <div>
          <h1 className="page-title">
            {lang === "zh" ? "本机被控模式（Host Mode）" : "Host Mode (Allow Remote Control)"}
          </h1>
          <p className="page-sub">
            {lang === "zh"
              ? "像 UU远程 / ToDesk 一样开启本机被控：内置 tsnet 暴露串流通道 + 自动托管 Apollo（含关屏防卡死 SudoVDA 虚拟屏）"
              : "Enable remote control for this machine via built-in tsnet bridge + Apollo/Sunshine virtual display"}
          </p>
        </div>
      </div>

      {/* Hero Big Toggle Switch */}
      <div className="hero-host-card">
        <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
          <div style={{ fontSize: 17, fontWeight: 700 }}>
            {lang === "zh" ? "允许其他 TailStream 设备远程控制本机" : "Allow Remote Control via Built-in Tailscale"}
          </div>
          <div className="muted" style={{ fontSize: 12.5 }}>
            {bridgeOn
              ? lang === "zh"
                ? `已通过内置 tsnet 暴露本机串流通道（${tsnet?.selfIp}），远程设备无需本机安装外部 Tailscale 即可直连。`
                : `Host bridge active on built-in Tailscale (${tsnet?.selfIp}) — no external Tailscale needed.`
              : lang === "zh"
                ? "打开开关后，自动将本机串流引擎及已有的系统远程服务（Ferry 手机兼容）桥接到内置 Tailscale 节点（零外部 Tailscale、免配置路由）。"
                : "Flip on to bridge local Apollo/Sunshine directly onto your built-in Tailscale node."}
          </div>
          <div className="btn-row" style={{ marginTop: 4 }}>
            {bridgeOn && (
              <span className={`badge ${tsnet?.ferryBridgeEnabled ? "ok" : "warn"}`}
                title={tsnet?.ferryBridgeError || (isWin ? "RDP / 3389" : "Screen Sharing / 5900")}>
                {tsnet?.ferryBridgeEnabled
                  ? (lang === "zh" ? "Ferry 手机兼容" : "Ferry mobile ready")
                  : (lang === "zh" ? "Ferry：系统远程服务未就绪" : "Ferry: OS remote service unavailable")}
              </span>
            )}

            <span className={`badge ${hostRunning ? "ok" : hostInstalled ? "warn" : "error"}`}>
              {snapshot?.apollo.installed
                ? "Apollo"
                : snapshot?.sunshine.installed
                  ? "Sunshine"
                  : lang === "zh"
                    ? "未装串流引擎"
                    : "Host Not Installed"}
              {" · "}
              {hostRunning
                ? lang === "zh"
                  ? "运行中"
                  : "Running"
                : hostInstalled
                  ? lang === "zh"
                    ? "未运行"
                    : "Stopped"
                  : lang === "zh"
                    ? "需安装"
                    : "Missing"}
            </span>
            {snapshot?.windowsHost && (
              <>
                <span
                  className={`badge ${
                    snapshot.windowsHost.sudovdaInstalled || snapshot.windowsHost.vddInstalled
                      ? "ok"
                      : "warn"
                  }`}
                >
                  {snapshot.windowsHost.sudovdaInstalled
                    ? "SudoVDA 虚拟屏 OK"
                    : snapshot.windowsHost.vddInstalled
                      ? "VDD 虚拟屏 OK"
                      : lang === "zh"
                        ? "缺少虚拟屏（关屏会卡）"
                        : "No Virtual Display"}
                </span>
                <span className={`badge ${snapshot.windowsHost.firewallOk ? "ok" : "warn"}`}>
                  {snapshot.windowsHost.firewallOk ? "Firewall OK" : "Firewall Pending"}
                </span>
                <span className={`badge ${snapshot.windowsHost.acSleepDisabled ? "ok" : "warn"}`}>
                  {!snapshot.windowsHost.powerDetail ? (lang === "zh" ? "AC 休眠状态未知" : "AC Sleep Unknown") : snapshot.windowsHost.acSleepDisabled ? "No AC Sleep OK" : "AC Sleep On"}
                </span>
              </>
            )}
          </div>
        </div>

        <button
          type="button"
          className={`big-switch ${bridgeOn ? "on" : ""}`}
          disabled={busy !== null}
          onClick={toggleHostBridge}
          title="Toggle Built-in Host Bridge"
        />
      </div>

      {/* Host Engine Auto-Setup & Tuning */}
      <div className="grid-2">
        <div className="card">
          <div className="card-header">
            <h3 className="card-title">
              <Rocket size={16} color="#38bdf8" />
              {lang === "zh" ? "本机主机引擎与防关屏卡死配置" : "Host Engine & Headless Setup"}
            </h3>
            <button
              className="btn btn-sm"
              disabled={busy !== null}
              onClick={handleRestartLocal}
            >
              <RefreshCw size={13} />
              {lang === "zh" ? "重启引擎" : "Restart"}
            </button>
          </div>

          <div className="btn-row">
            <button
              className={`btn btn-sm ${engine === "apollo" ? "btn-primary" : ""}`}
              onClick={() => setEngine("apollo")}
            >
              Apollo (Windows 推荐·含 SudoVDA 虚拟屏)
            </button>
            <button
              className={`btn btn-sm ${engine === "sunshine" ? "btn-primary" : ""}`}
              onClick={() => setEngine("sunshine")}
            >
              Sunshine (Win / macOS 官方版)
            </button>
          </div>

          {isWin && engine === "sunshine" && (
            <label className="check-row">
              <input
                type="checkbox"
                checked={installVdd}
                onChange={(e) => setInstallVdd(e.target.checked)}
              />
              <span>
                {lang === "zh"
                  ? "同时安装 Virtual-Display-Driver (VDD) 支持关显示器不卡死"
                  : "Also install Virtual-Display-Driver (VDD) for monitor-off"}
              </span>
            </label>
          )}

          <p className="muted" style={{ margin: 0, fontSize: 12.5 }}>
            {isWin
              ? lang === "zh"
                ? "一键自动完成：备份停用旧 Sunshine → 安装 Apollo（含 SudoVDA 虚拟屏驱动）→ 放行专用+公用防火墙 → 关闭插电自动睡眠。"
                : "One-click: backup/disable legacy Sunshine → install Apollo + SudoVDA → Private+Public Firewall → disable AC sleep."
              : lang === "zh"
                ? "macOS 主机端自动通过 Homebrew 安装官方 Sunshine；完成后需在系统设置授予「屏幕录制」与「辅助功能」权限。"
                : "macOS Host installs official Sunshine via Homebrew; grant Screen Recording & Accessibility afterward."}
          </p>

          <div className="btn-row">
            <button
              className="btn btn-primary"
              disabled={deploying}
              onClick={handleOneClickHostSetup}
            >
              <Zap size={14} />
              {deploying
                ? lang === "zh"
                  ? "正在自动部署..."
                  : "Deploying..."
                : lang === "zh"
                  ? "一键配置本机为主机"
                  : "One-Click Setup Host"}
            </button>
            {isWin && (
              <>
                <button
                  className="btn btn-sm"
                  disabled={busy !== null}
                  onClick={() =>
                    api
                      .runQuickFix("fix_firewall")
                      .then((r) => {
                        onNotify(r.message, !r.ok);
                        onRefreshAll();
                      })
                      .catch((e) => onNotify(String(e), true))
                  }
                >
                  <Shield size={13} />
                  {lang === "zh" ? "补齐防火墙" : "Fix Firewall"}
                </button>
                <button
                  className="btn btn-sm"
                  disabled={busy !== null}
                  onClick={() =>
                    api
                      .runQuickFix("disable_sleep")
                      .then((r) => {
                        onNotify(r.message, !r.ok);
                        onRefreshAll();
                      })
                      .catch((e) => onNotify(String(e), true))
                  }
                >
                  {lang === "zh" ? "禁 AC 休眠" : "Disable Sleep"}
                </button>
              </>
            )}
            {!isWin && (
              <button
                className="btn btn-sm"
                onClick={() =>
                  api
                    .runQuickFix("open_mac_privacy")
                    .then((r) => onNotify(r.message))
                    .catch((e) => onNotify(String(e), true))
                }
              >
                <Lock size={13} />
                {lang === "zh" ? "打开屏幕录制权限" : "Screen Recording Privacy"}
              </button>
            )}
          </div>
        </div>

        {/* Native Incoming Pairing Approval (Zero External Browser!) */}
        <div className="card">
          <div className="card-header">
            <h3 className="card-title">
              <KeyRound size={16} color="#22c55e" />
              {lang === "zh" ? "同意远程配对（免开网页）" : "Approve Pairing (Zero Browser)"}
            </h3>
            {hostConsole && (
              <span className={`badge ${hostConsole.authenticated ? "ok" : "warn"}`}>
                {hostConsole.authenticated
                  ? lang === "zh"
                    ? "本机已解锁"
                    : "Unlocked"
                  : lang === "zh"
                    ? "请先验证密码"
                    : "Locked"}
              </span>
            )}
          </div>

          <div className="field-grid">
            <div className="field">
              <label>{lang === "zh" ? "本机管理账号" : "Local Admin"}</label>
              <input
                className="input"
                value={apiUser}
                onChange={(e) => setApiUser(e.target.value)}
              />
            </div>
            <div className="field">
              <label>{lang === "zh" ? "本机管理密码" : "Password"}</label>
              <input
                className="input"
                type="password"
                value={apiPass}
                onChange={(e) => setApiPass(e.target.value)}
              />
            </div>
          </div>

          <div className="btn-row">
            <button
              className="btn btn-primary btn-sm"
              disabled={busy !== null}
              onClick={connectLocalHostApi}
            >
              {lang === "zh" ? "连接本机引擎" : "Unlock Local Host"}
            </button>
            {hostConsole?.authenticated && (
              <button
                className="btn btn-sm"
                disabled={busy !== null}
                onClick={() =>
                  handleToggleRemoteApi(hostConsole.originWebUiAllowed !== "wan")
                }
              >
                <Globe size={13} />
                {hostConsole.originWebUiAllowed === "wan"
                  ? lang === "zh"
                    ? "已允许远程免输码自动配对 (wan)"
                    : "Remote Auto-Pair Enabled (wan)"
                  : lang === "zh"
                    ? "开启远程免输码自动配对"
                    : "Enable Remote Auto-Pair"}
              </button>
            )}
          </div>

          <div className="divider" />

          {/* 4-Digit PIN Approval Box */}
          <div className="field-grid">
            <div className="field">
              <label>{lang === "zh" ? "输入对方显示的 4 位 PIN" : "Incoming 4-Digit PIN"}</label>
              <input
                className="input mono"
                maxLength={4}
                placeholder="1234"
                value={pinInput}
                onChange={(e) => setPinInput(e.target.value.replace(/\D/g, ""))}
              />
            </div>
            <div className="field">
              <label>{lang === "zh" ? "设备备注名" : "Client Name"}</label>
              <input
                className="input"
                value={pinClientName}
                onChange={(e) => setPinClientName(e.target.value)}
              />
            </div>
          </div>

          <button
            className="btn btn-primary"
            disabled={busy !== null || pinInput.length !== 4}
            onClick={handleApprovePin}
          >
            <CheckCircle2 size={14} />
            {lang === "zh" ? "同意该设备配对" : "Approve Pairing PIN"}
          </button>

          {/* First-time password setup inline */}
          <details style={{ marginTop: 4 }}>
            <summary className="muted" style={{ cursor: "pointer", fontSize: 12 }}>
              {lang === "zh"
                ? "首次安装还未设置主机密码？点此直接初始化 / 重置"
                : "First time setup or forgot host password? Click here"}
            </summary>
            <div className="field-grid" style={{ marginTop: 8 }}>
              <input
                className="input"
                placeholder="New username (admin)"
                value={newUser}
                onChange={(e) => setNewUser(e.target.value)}
              />
              <input
                className="input"
                type="password"
                placeholder="New password"
                value={newPass}
                onChange={(e) => setNewPass(e.target.value)}
              />
            </div>
            <button
              className="btn btn-sm"
              style={{ marginTop: 8 }}
              disabled={busy !== null || !newUser.trim() || !newPass}
              onClick={handleInitLocalCreds}
            >
              {lang === "zh" ? "初始化 / 重置本机密码" : "Set Local Password"}
            </button>
          </details>
        </div>
      </div>

      {/* Paired Clients on This Host */}
      {hostConsole?.authenticated && (
        <div className="card" style={{ marginBottom: 18 }}>
          <h3 className="card-title">
            {lang === "zh" ? "已授权连接本机的设备" : "Authorized Clients"} (
            {hostConsole.clients.length})
          </h3>
          {hostConsole.clients.length === 0 ? (
            <span className="muted">
              {lang === "zh" ? "暂无已授权设备" : "No authorized clients yet"}
            </span>
          ) : (
            <div className="diag-list">
              {hostConsole.clients.map((c) => (
                <div key={c.uuid || c.name} className="peer-row">
                  <div>
                    <strong>{c.name}</strong>
                    <div className="stat-meta mono">{c.uuid}</div>
                  </div>
                  <button
                    className="btn btn-sm btn-danger"
                    disabled={busy !== null}
                    onClick={() => handleUnpairClient(c.uuid)}
                  >
                    <Trash2 size={12} />
                    {lang === "zh" ? "解除授权" : "Unpair"}
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {/* Collapsible Live Setup Logs */}
      {(showLogs || deployLogs.length > 0) && (
        <div className="card">
          <div className="card-header">
            <h3 className="card-title">
              <Terminal size={15} />
              {lang === "zh" ? "主机配置日志" : "Host Setup Logs"}
            </h3>
            <button className="btn btn-sm" onClick={onClearLogs}>
              {lang === "zh" ? "清空" : "Clear"}
            </button>
          </div>
          <div className="terminal-box">
            {deployLogs.map((l, idx) => (
              <div key={idx} className={`log-line-${l.level}`}>
                <span className="muted">[{l.timestamp}] </span>
                {l.line}
              </div>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
