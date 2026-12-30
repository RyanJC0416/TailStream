import { useEffect, useState } from "react";
import {
  CheckCircle2,
  Globe,
  KeyRound,
  Link2,
  Lock,
  Play,
  RefreshCw,
  ShieldCheck,
  Trash2,
  Zap,
} from "lucide-react";
import { api } from "../api";
import { Dict } from "../i18n";
import {
  AppConfig,
  AutoPairResult,
  HostConsoleSnapshot,
  Language,
  StreamLaunchRequest,
  SystemSnapshot,
} from "../types";

interface Props {
  t: Dict;
  lang: Language;
  snapshot: SystemSnapshot | null;
  config: AppConfig;
  initialTarget: { ip: string; port: number; username: string } | null;
  onNotify: (msg: string, isError?: boolean) => void;
  onRefreshSnapshot: () => void;
  onStream: (req: StreamLaunchRequest) => void;
}

export function ConsoleTab({
  t,
  lang,
  snapshot,
  config,
  initialTarget,
  onNotify,
  onRefreshSnapshot,
  onStream,
}: Props) {
  // Tailscale In-App Auth state
  const [authKey, setAuthKey] = useState("");
  const [tsBusy, setTsBusy] = useState(false);

  // Apollo / Sunshine Native In-App API state
  const [target, setTarget] = useState(initialTarget?.ip || "127.0.0.1");
  const [port, setPort] = useState(initialTarget?.port || 47990);
  const [username, setUsername] = useState(initialTarget?.username || "admin");
  const [password, setPassword] = useState("");
  const [consoleState, setConsoleState] = useState<HostConsoleSnapshot | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  // Pairing & Credential Forms
  const [clientName, setClientName] = useState(snapshot?.hostname || "TailStream");
  const [manualPin, setManualPin] = useState("");
  const [autoPairRes, setAutoPairRes] = useState<AutoPairResult | null>(null);

  const [newUser, setNewUser] = useState("admin");
  const [newPass, setNewPass] = useState("");

  useEffect(() => {
    if (initialTarget) {
      setTarget(initialTarget.ip);
      setPort(initialTarget.port || 47990);
      if (initialTarget.username) setUsername(initialTarget.username);
    }
  }, [initialTarget]);

  useEffect(() => {
    if (snapshot?.hostname && clientName === "TailStream") {
      setClientName(snapshot.hostname);
    }
  }, [snapshot?.hostname, clientName]);

  const handleTsAuthKey = async () => {
    if (!authKey.trim()) return;
    setTsBusy(true);
    try {
      const res = await api.tailscaleLoginWithAuthkey(authKey);
      onNotify(res.message);
      setAuthKey("");
      onRefreshSnapshot();
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setTsBusy(false);
    }
  };

  const handleTsWebView = async () => {
    setTsBusy(true);
    try {
      const res = await api.openTailscaleInAppLogin();
      onNotify(res.message);
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setTsBusy(false);
    }
  };

  const handleConnectHost = async () => {
    setBusy("connect");
    try {
      const res = await api.inspectHostConsole(target.trim(), port, username.trim(), password);
      setConsoleState(res);
      onNotify(res.message, !res.authenticated);
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  const handleAutoPair = async () => {
    setBusy("autopair");
    setAutoPairRes(null);
    try {
      const res = await api.autoPairInApp(
        target.trim(),
        port,
        username.trim(),
        password,
        clientName.trim(),
      );
      setAutoPairRes(res);
      onNotify(res.message, !res.ok);
      if (res.ok) {
        await handleConnectHost();
      }
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  const handleSubmitPin = async () => {
    setBusy("pin");
    try {
      const res = await api.submitHostPin(
        target.trim(),
        port,
        username.trim(),
        password,
        manualPin.trim(),
        clientName.trim(),
      );
      onNotify(res.message);
      setManualPin("");
      await handleConnectHost();
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  const handleInitCreds = async () => {
    setBusy("creds");
    try {
      const res = await api.initOrUpdateHostCredentials(
        target.trim(),
        port,
        username.trim(),
        password,
        newUser.trim(),
        newPass,
      );
      onNotify(res.message);
      setUsername(newUser.trim());
      setPassword(newPass);
      setNewPass("");
      await handleConnectHost();
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  const handleToggleRemote = async (allow: boolean) => {
    setBusy("remote");
    try {
      const res = await api.setHostRemoteApiAccess(
        target.trim(),
        port,
        username.trim(),
        password,
        allow,
      );
      onNotify(res.message);
      await handleConnectHost();
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  const handleRestartApi = async () => {
    setBusy("restart");
    try {
      const res = await api.restartHostViaApi(target.trim(), port, username.trim(), password);
      onNotify(res.message);
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  const handleUnpair = async (uuid: string) => {
    setBusy(`unpair-${uuid}`);
    try {
      const res = await api.unpairHostClient(
        target.trim(),
        port,
        username.trim(),
        password,
        uuid,
      );
      onNotify(res.message);
      await handleConnectHost();
    } catch (e) {
      onNotify(String(e), true);
    } finally {
      setBusy(null);
    }
  };

  const quickTargets = [
    { label: lang === "zh" ? "本机 (127.0.0.1)" : "Local (127.0.0.1)", ip: "127.0.0.1" },
    ...config.hosts.map((h) => ({ label: `${h.name} (${h.ip})`, ip: h.ip })),
    ...(snapshot?.tailscale.peers ?? [])
      .filter((p) => !config.hosts.some((h) => h.ip === p.ip))
      .slice(0, 4)
      .map((p) => ({ label: `${p.hostName} (${p.ip})`, ip: p.ip })),
  ];

  return (
    <div>
      <div className="page-header">
        <div>
          <h1 className="page-title">{t.consoleTitle}</h1>
          <p className="page-sub">{t.consoleSub}</p>
        </div>
      </div>

      {/* 1. In-App Tailscale Login */}
      <div className="card" style={{ marginBottom: 18 }}>
        <div className="card-header">
          <h3 className="card-title">
            <KeyRound size={16} />
            {t.tsAuthSection}
          </h3>
          <span
            className={`badge ${
              snapshot?.tailscale.backendState === "Running" ? "ok" : "warn"
            }`}
          >
            {snapshot?.tailscale.backendState || "Unknown"}
            {snapshot?.tailscale.selfIp ? ` · ${snapshot.tailscale.selfIp}` : ""}
          </span>
        </div>

        <div className="btn-row">
          <input
            className="input mono"
            style={{ flex: 1, minWidth: 240 }}
            type="password"
            placeholder={t.tsAuthKeyPlaceholder}
            value={authKey}
            onChange={(e) => setAuthKey(e.target.value)}
          />
          <button
            className="btn btn-primary"
            disabled={tsBusy || !authKey.trim()}
            onClick={handleTsAuthKey}
          >
            <Zap size={14} />
            {t.tsAuthKeyBtn}
          </button>
          <button className="btn" disabled={tsBusy} onClick={handleTsWebView}>
            <Globe size={14} />
            {t.tsWebviewBtn}
          </button>
        </div>
      </div>

      {/* 2. Native Apollo / Sunshine API Console */}
      <div className="card" style={{ marginBottom: 18 }}>
        <div className="card-header">
          <h3 className="card-title">
            <ShieldCheck size={16} />
            {t.hostApiSection}
          </h3>
          {consoleState && (
            <span
              className={`badge ${
                consoleState.authenticated ? "ok" : consoleState.reachable ? "warn" : "error"
              }`}
            >
              {consoleState.authenticated
                ? `${consoleState.hostName || target} OK`
                : consoleState.reachable
                  ? lang === "zh"
                    ? "需登录/授权"
                    : "Auth Required"
                  : lang === "zh"
                    ? "不可达"
                    : "Unreachable"}
            </span>
          )}
        </div>

        <div className="btn-row">
          {quickTargets.map((qt) => (
            <button
              key={qt.ip}
              className={`btn btn-sm ${target === qt.ip ? "btn-primary" : ""}`}
              onClick={() => setTarget(qt.ip)}
            >
              {qt.label}
            </button>
          ))}
        </div>

        <div className="field-grid">
          <div className="field">
            <label>{t.targetHost}</label>
            <input
              className="input mono"
              value={target}
              onChange={(e) => setTarget(e.target.value)}
            />
          </div>
          <div className="field">
            <label>{t.apiPort}</label>
            <input
              className="input mono"
              type="number"
              value={port}
              onChange={(e) => setPort(Number(e.target.value) || 47990)}
            />
          </div>
          <div className="field">
            <label>{t.apiUser}</label>
            <input
              className="input"
              value={username}
              onChange={(e) => setUsername(e.target.value)}
            />
          </div>
          <div className="field">
            <label>{t.apiPass}</label>
            <input
              className="input"
              type="password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
            />
          </div>
        </div>

        <div className="btn-row">
          <button
            className="btn btn-primary"
            disabled={busy !== null || !target.trim()}
            onClick={handleConnectHost}
          >
            <Link2 size={14} />
            {t.connectHostApi}
          </button>
          {consoleState?.authenticated && (
            <>
              <button
                className="btn"
                disabled={busy !== null}
                onClick={() =>
                  handleToggleRemote(consoleState.originWebUiAllowed !== "wan")
                }
              >
                <Globe size={14} />
                {consoleState.originWebUiAllowed === "wan"
                  ? t.restrictLocalApi
                  : t.allowTailscaleApi}
              </button>
              <button
                className="btn"
                disabled={busy !== null}
                onClick={handleRestartApi}
              >
                <RefreshCw size={14} />
                {lang === "zh" ? "重启主机服务" : "Restart Host"}
              </button>
            </>
          )}
        </div>

        {consoleState && (
          <div
            className={`diag-item ${
              consoleState.authenticated ? "ok" : consoleState.reachable ? "warn" : "error"
            }`}
          >
            <div className="diag-detail">
              {consoleState.message}
              {consoleState.originWebUiAllowed && (
                <span className="mono">
                  {" "}
                  [origin_web_ui_allowed = {consoleState.originWebUiAllowed}]
                </span>
              )}
            </div>
          </div>
        )}
      </div>

      {/* 3. Auto-Pair + Manual PIN + Credentials Grid */}
      <div className="grid-2">
        {/* Zero-Browser Auto-Pair */}
        <div className="card">
          <h3 className="card-title">
            <Zap size={16} />
            {t.autoPairTitle}
          </h3>
          <p className="muted" style={{ margin: 0, fontSize: 12.5 }}>
            {t.autoPairDesc}
          </p>
          <div className="field">
            <label>{lang === "zh" ? "本机客户端显示名" : "This Client Name"}</label>
            <input
              className="input"
              value={clientName}
              onChange={(e) => setClientName(e.target.value)}
            />
          </div>
          <div className="btn-row">
            <button
              className="btn btn-primary"
              disabled={busy !== null || !target.trim() || target === "127.0.0.1"}
              onClick={handleAutoPair}
            >
              <Zap size={14} />
              {t.runAutoPair} ({target})
            </button>
          </div>
          {target === "127.0.0.1" && (
            <small className="muted">
              {lang === "zh"
                ? "提示：选择上方远程主机 IP（如 Windows 的 100.x.x.x）即可从本机一键自动配对。"
                : "Tip: Pick a remote host Tailscale IP above to auto-pair from this device."}
            </small>
          )}
          {autoPairRes && (
            <div className={`diag-item ${autoPairRes.ok ? "ok" : "warn"}`}>
              <div>
                <div className="diag-title">
                  PIN <span className="mono">{autoPairRes.pin}</span> — {autoPairRes.message}
                </div>
                {autoPairRes.moonlightOutput && (
                  <div className="diag-detail mono">{autoPairRes.moonlightOutput}</div>
                )}
              </div>
            </div>
          )}

          <div className="divider" />
          <h3 className="card-title">{t.manualPinTitle}</h3>
          <div className="btn-row">
            <input
              className="input mono"
              style={{ maxWidth: 140 }}
              maxLength={4}
              placeholder="1234"
              value={manualPin}
              onChange={(e) => setManualPin(e.target.value.replace(/\D/g, ""))}
            />
            <button
              className="btn"
              disabled={busy !== null || manualPin.length !== 4}
              onClick={handleSubmitPin}
            >
              <CheckCircle2 size={14} />
              {t.submitPinBtn}
            </button>
          </div>
        </div>

        {/* Initial Setup / Password Management */}
        <div className="card">
          <h3 className="card-title">
            <Lock size={16} />
            {t.initCredsTitle}
          </h3>
          <p className="muted" style={{ margin: 0, fontSize: 12.5 }}>
            {t.initCredsDesc}
          </p>
          <div className="field-grid">
            <div className="field">
              <label>{lang === "zh" ? "新管理员用户名" : "New Username"}</label>
              <input
                className="input"
                value={newUser}
                onChange={(e) => setNewUser(e.target.value)}
              />
            </div>
            <div className="field">
              <label>{lang === "zh" ? "新密码" : "New Password"}</label>
              <input
                className="input"
                type="password"
                value={newPass}
                onChange={(e) => setNewPass(e.target.value)}
              />
            </div>
          </div>
          <div className="btn-row">
            <button
              className="btn btn-primary"
              disabled={busy !== null || !newUser.trim() || !newPass}
              onClick={handleInitCreds}
            >
              {t.updateCredsBtn}
            </button>
          </div>
          <small className="muted">
            {lang === "zh"
              ? "在主机本机（127.0.0.1）上运行时，若尚未初始化或忘记密码，会自动回退调用 apollo/sunshine --creds 完成重置。"
              : "On localhost (127.0.0.1), falls back to local `apollo/sunshine --creds` CLI if initial setup or reset is needed."}
          </small>
        </div>
      </div>

      {/* 4. Host Apps & Paired Clients (Live from Host API) */}
      {consoleState?.authenticated && (
        <div className="grid-2">
          <div className="card">
            <h3 className="card-title">
              {t.hostApps} ({consoleState.apps.length})
            </h3>
            {consoleState.apps.length === 0 ? (
              <span className="muted">—</span>
            ) : (
              <div className="diag-list">
                {consoleState.apps.map((app, i) => (
                  <div key={i} className="peer-row">
                    <div>
                      <strong>{app.name}</strong>
                      {app.outputName && (
                        <div className="stat-meta mono">Output: {app.outputName}</div>
                      )}
                    </div>
                    {target !== "127.0.0.1" && (
                      <button
                        className="btn btn-sm btn-primary"
                        onClick={() =>
                          onStream({
                            ip: target,
                            appName: app.name,
                            width: 2560,
                            height: 1600,
                            fps: 120,
                            bitrateKbps: 45000,
                            videoCodec: "HEVC",
                            displayMode: "fullscreen",
                          })
                        }
                      >
                        <Play size={12} />
                        {t.streamNow}
                      </button>
                    )}
                  </div>
                ))}
              </div>
            )}
          </div>

          <div className="card">
            <h3 className="card-title">
              {t.pairedClients} ({consoleState.clients.length})
            </h3>
            {consoleState.clients.length === 0 ? (
              <span className="muted">
                {lang === "zh" ? "暂无已配对客户端" : "No paired clients yet"}
              </span>
            ) : (
              <div className="diag-list">
                {consoleState.clients.map((c) => (
                  <div key={c.uuid || c.name} className="peer-row">
                    <div>
                      <strong>{c.name}</strong>
                      <div className="stat-meta mono">{c.uuid}</div>
                    </div>
                    <button
                      className="btn btn-sm btn-danger"
                      disabled={busy !== null}
                      onClick={() => handleUnpair(c.uuid)}
                    >
                      <Trash2 size={12} />
                      {t.unpair}
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
