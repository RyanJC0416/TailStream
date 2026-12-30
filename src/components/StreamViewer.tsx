import { useEffect, useRef, useState } from "react";
import {
  ArrowLeft,
  Crosshair,
  Keyboard,
  Maximize2,
  Minimize2,
  MousePointer2,
  RefreshCw,
  Volume2,
  VolumeX,
  Wifi,
} from "lucide-react";
import { domCodeToVk, eventModifiersMask } from "../streaming/keycodes";
import { BuiltinOpusPlayer, BuiltinVideoDecoder, StreamStats } from "../streaming/webcodecs";
import { BuiltinStreamSession, Language } from "../types";

const WS_MSG_VIDEO = 0x01;
const WS_MSG_AUDIO = 0x02;
const WS_MSG_STATS = 0x03;

const WS_IN_MOUSE_ABS = 0x10;
const WS_IN_MOUSE_REL = 0x11;
const WS_IN_MOUSE_BTN = 0x12;
const WS_IN_SCROLL_V = 0x13;
const WS_IN_SCROLL_H = 0x14;
const WS_IN_KEY = 0x15;
const WS_IN_REQ_IDR = 0x16;
const WS_IN_DISCONNECT = 0x17;

interface Props {
  session: BuiltinStreamSession;
  hostLabel: string;
  lang: Language;
  isMacClient: boolean;
  onExit: () => void;
}

export function StreamViewer({ session, hostLabel, lang, isMacClient, onExit }: Props) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const wsRef = useRef<WebSocket | null>(null);
  const audioRef = useRef<BuiltinOpusPlayer | null>(null);
  const videoRef = useRef<BuiltinVideoDecoder | null>(null);

  const [status, setStatus] = useState<"connecting" | "live" | "closed">("connecting");
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [muted, setMuted] = useState(false);
  const [relativeMouse, setRelativeMouse] = useState(false);
  const [swapCmdToCtrl, setSwapCmdToCtrl] = useState(isMacClient);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [hudPinned, setHudPinned] = useState(true);
  const [stats, setStats] = useState<StreamStats>({
    fps: 0,
    kbps: 0,
    hostLatencyMs: 0,
    codec: session.codec,
    uptimeSec: 0,
    decodedFrames: 0,
    droppedFrames: 0,
  });

  const relMouseRef = useRef(relativeMouse);
  relMouseRef.current = relativeMouse;
  const swapCmdRef = useRef(swapCmdToCtrl);
  swapCmdRef.current = swapCmdToCtrl;

  const sendBinary = (buf: ArrayBuffer) => {
    const ws = wsRef.current;
    if (ws && ws.readyState === WebSocket.OPEN) {
      ws.send(buf);
    }
  };

  const requestIdr = () => {
    const b = new Uint8Array([WS_IN_REQ_IDR]);
    sendBinary(b.buffer);
  };

  const disconnectNow = () => {
    try {
      sendBinary(new Uint8Array([WS_IN_DISCONNECT]).buffer);
      wsRef.current?.close();
    } catch {
      // ignore
    }
    if (document.fullscreenElement) {
      void document.exitFullscreen();
    }
    if (document.pointerLockElement) {
      document.exitPointerLock();
    }
    onExit();
  };

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;

    const audio = new BuiltinOpusPlayer(session.audioSampleRate, session.audioChannels);
    audioRef.current = audio;

    const video = new BuiltinVideoDecoder(
      canvas,
      session.width,
      session.height,
      session.codec,
      (msg) => setErrorMsg(msg),
      () => requestIdr(),
    );
    videoRef.current = video;

    const ws = new WebSocket(session.wsUrl);
    ws.binaryType = "arraybuffer";
    wsRef.current = ws;

    ws.onopen = () => {
      setStatus("live");
      setErrorMsg(null);
      requestIdr();
    };

    ws.onmessage = (ev: MessageEvent) => {
      if (!(ev.data instanceof ArrayBuffer)) return;
      const bytes = new Uint8Array(ev.data);
      if (bytes.length < 2) return;
      const view = new DataView(ev.data);
      const kind = bytes[0];

      if (kind === WS_MSG_VIDEO && bytes.length > 10) {
        const isKey = (bytes[1] & 1) === 1;
        const tsLow = view.getUint32(2, true);
        const tsHigh = view.getUint32(6, true);
        const tsUs = tsHigh * 4294967296 + tsLow;
        video.submit(bytes.subarray(10), isKey, tsUs);
      } else if (kind === WS_MSG_AUDIO && bytes.length > 9) {
        const tsLow = view.getUint32(1, true);
        const tsHigh = view.getUint32(5, true);
        const tsUs = tsHigh * 4294967296 + tsLow;
        audio.submit(bytes.subarray(9), tsUs);
      } else if (kind === WS_MSG_STATS) {
        try {
          const text = new TextDecoder().decode(bytes.subarray(1));
          const parsed = JSON.parse(text);
          setStats({
            fps: parsed.fps ?? 0,
            kbps: parsed.kbps ?? 0,
            hostLatencyMs: parsed.hostLatencyMs ?? 0,
            codec: parsed.codec ?? session.codec,
            uptimeSec: parsed.uptimeSec ?? 0,
            decodedFrames: video.decodedFrames,
            droppedFrames: video.droppedFrames,
          });
        } catch {
          // ignore malformed stats
        }
      }
    };

    ws.onerror = () => {
      setErrorMsg(lang === "zh" ? "本地媒体连接中断" : "Local media socket error");
    };

    ws.onclose = () => {
      setStatus("closed");
    };

    // Keyboard listeners attached to window while viewing remote desktop
    const onKeyDown = (e: KeyboardEvent) => {
      // Emergency exit combo: Ctrl + Alt/Option + Shift + Q
      if (e.ctrlKey && e.altKey && e.shiftKey && e.code === "KeyQ") {
        e.preventDefault();
        disconnectNow();
        return;
      }
      // Toggle mouse mode combo: Ctrl + Alt/Option + Shift + M
      if (e.ctrlKey && e.altKey && e.shiftKey && e.code === "KeyM") {
        e.preventDefault();
        setRelativeMouse((prev) => !prev);
        return;
      }
      const vk = domCodeToVk(e.code, swapCmdRef.current);
      if (vk === null) return;
      e.preventDefault();
      const buf = new ArrayBuffer(5);
      const dv = new DataView(buf);
      dv.setUint8(0, WS_IN_KEY);
      dv.setUint8(1, 1);
      dv.setInt16(2, vk, true);
      dv.setUint8(4, eventModifiersMask(e, swapCmdRef.current));
      sendBinary(buf);
    };

    const onKeyUp = (e: KeyboardEvent) => {
      const vk = domCodeToVk(e.code, swapCmdRef.current);
      if (vk === null) return;
      e.preventDefault();
      const buf = new ArrayBuffer(5);
      const dv = new DataView(buf);
      dv.setUint8(0, WS_IN_KEY);
      dv.setUint8(1, 0);
      dv.setInt16(2, vk, true);
      dv.setUint8(4, eventModifiersMask(e, swapCmdRef.current));
      sendBinary(buf);
    };

    const onFsChange = () => setIsFullscreen(Boolean(document.fullscreenElement));
    const onPlChange = () => {
      if (!document.pointerLockElement && relMouseRef.current) {
        setRelativeMouse(false);
      }
    };

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    document.addEventListener("fullscreenchange", onFsChange);
    document.addEventListener("pointerlockchange", onPlChange);

    // Auto-collapse HUD after 4 seconds so the desktop stays uncluttered
    const hudTimer = setTimeout(() => setHudPinned(false), 4500);

    return () => {
      clearTimeout(hudTimer);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      document.removeEventListener("fullscreenchange", onFsChange);
      document.removeEventListener("pointerlockchange", onPlChange);
      try {
        ws.close();
      } catch {
        // ignore
      }
      video.close();
      audio.close();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session.wsUrl]);

  const toggleMute = () => {
    const next = !muted;
    setMuted(next);
    audioRef.current?.setMuted(next);
  };

  const toggleFullscreen = async () => {
    const el = containerRef.current;
    if (!el) return;
    if (document.fullscreenElement) {
      await document.exitFullscreen();
    } else {
      await el.requestFullscreen();
    }
  };

  const toggleMouseMode = () => {
    const canvas = canvasRef.current;
    if (!relativeMouse) {
      setRelativeMouse(true);
      canvas?.requestPointerLock?.();
    } else {
      setRelativeMouse(false);
      if (document.pointerLockElement) {
        document.exitPointerLock();
      }
    }
  };

  const handleMouseMove = (e: React.MouseEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    if (relativeMouse || document.pointerLockElement === canvas) {
      const buf = new ArrayBuffer(5);
      const dv = new DataView(buf);
      dv.setUint8(0, WS_IN_MOUSE_REL);
      dv.setInt16(1, Math.max(-32767, Math.min(32767, Math.round(e.movementX))), true);
      dv.setInt16(3, Math.max(-32767, Math.min(32767, Math.round(e.movementY))), true);
      sendBinary(buf);
      return;
    }

    const rect = canvas.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const normX = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    const normY = Math.max(0, Math.min(1, (e.clientY - rect.top) / rect.height));
    const x = Math.round(normX * session.width);
    const y = Math.round(normY * session.height);

    const buf = new ArrayBuffer(9);
    const dv = new DataView(buf);
    dv.setUint8(0, WS_IN_MOUSE_ABS);
    dv.setInt16(1, x, true);
    dv.setInt16(3, y, true);
    dv.setInt16(5, session.width, true);
    dv.setInt16(7, session.height, true);
    sendBinary(buf);
  };

  const handleMouseBtn = (e: React.MouseEvent<HTMLCanvasElement>, down: boolean) => {
    e.preventDefault();
    audioRef.current?.resume();
    if (relativeMouse && document.pointerLockElement !== canvasRef.current) {
      canvasRef.current?.requestPointerLock?.();
    }
    const buf = new ArrayBuffer(3);
    const dv = new DataView(buf);
    dv.setUint8(0, WS_IN_MOUSE_BTN);
    dv.setUint8(1, down ? 1 : 0);
    dv.setUint8(2, e.button);
    sendBinary(buf);
  };

  const handleWheel = (e: React.WheelEvent<HTMLCanvasElement>) => {
    e.preventDefault();
    if (Math.abs(e.deltaY) > 0) {
      const amount = Math.max(-360, Math.min(360, Math.round(-e.deltaY * 1.2)));
      const buf = new ArrayBuffer(3);
      const dv = new DataView(buf);
      dv.setUint8(0, WS_IN_SCROLL_V);
      dv.setInt16(1, amount, true);
      sendBinary(buf);
    }
    if (Math.abs(e.deltaX) > 0) {
      const amount = Math.max(-360, Math.min(360, Math.round(e.deltaX * 1.2)));
      const buf = new ArrayBuffer(3);
      const dv = new DataView(buf);
      dv.setUint8(0, WS_IN_SCROLL_H);
      dv.setInt16(1, amount, true);
      sendBinary(buf);
    }
  };

  return (
    <div ref={containerRef} className="stream-viewport">
      {/* Top hover zone + floating UU/ToDesk style control capsule */}
      <div
        className={`stream-hud-wrap ${hudPinned ? "pinned" : ""}`}
        onMouseEnter={() => setHudPinned(true)}
        onMouseLeave={() => setHudPinned(false)}
      >
        <div className="stream-hud-pill">
          <button className="hud-btn danger" onClick={disconnectNow}>
            <ArrowLeft size={14} />
            {lang === "zh" ? "断开" : "Exit"}
          </button>

          <div className="hud-sep" />

          <div className="hud-meta">
            <strong>{hostLabel}</strong>
            <span className="mono">
              {session.appTitle} · {session.width}×{session.height} · {stats.fps} fps ·{" "}
              {(stats.kbps / 1000).toFixed(1)} Mbps · {stats.hostLatencyMs} ms · {stats.codec}
            </span>
          </div>

          <span className={`badge ${session.routedViaTsnet ? "ok" : "info"}`}>
            <Wifi size={11} />
            {session.routedViaTsnet ? "Built-in tsnet" : "Direct"}
          </span>

          <div className="hud-sep" />

          <button
            className={`hud-btn ${relativeMouse ? "active" : ""}`}
            onClick={toggleMouseMode}
            title={lang === "zh" ? "切换鼠标模式 (Ctrl+Opt+Shift+M)" : "Toggle Mouse Mode"}
          >
            {relativeMouse ? <Crosshair size={14} /> : <MousePointer2 size={14} />}
            {relativeMouse
              ? lang === "zh"
                ? "游戏锁鼠"
                : "Relative"
              : lang === "zh"
                ? "办公绝对"
                : "Desktop"}
          </button>

          {isMacClient && (
            <button
              className={`hud-btn ${swapCmdToCtrl ? "active" : ""}`}
              onClick={() => setSwapCmdToCtrl((v) => !v)}
              title="Map macOS Cmd to Windows Ctrl"
            >
              <Keyboard size={14} />
              ⌘→Ctrl
            </button>
          )}

          <button className="hud-btn" onClick={toggleMute} title="Audio">
            {muted ? <VolumeX size={14} /> : <Volume2 size={14} />}
          </button>

          <button
            className="hud-btn"
            onClick={requestIdr}
            title={lang === "zh" ? "刷新关键帧（解决花屏）" : "Request Keyframe"}
          >
            <RefreshCw size={14} />
          </button>

          <button className="hud-btn" onClick={toggleFullscreen} title="Fullscreen">
            {isFullscreen ? <Minimize2 size={14} /> : <Maximize2 size={14} />}
          </button>
        </div>
      </div>

      {/* Main Hardware-Decoded Remote Desktop Canvas */}
      <canvas
        ref={canvasRef}
        className="stream-canvas"
        width={session.width}
        height={session.height}
        onMouseMove={handleMouseMove}
        onMouseDown={(e) => handleMouseBtn(e, true)}
        onMouseUp={(e) => handleMouseBtn(e, false)}
        onWheel={handleWheel}
        onContextMenu={(e) => e.preventDefault()}
      />

      {/* Connecting / Error Overlay */}
      {(status !== "live" || stats.decodedFrames === 0 || errorMsg) && (
        <div className="stream-overlay-banner">
          {status === "closed" ? (
            <div>
              <strong>{lang === "zh" ? "远程会话已结束" : "Stream session ended"}</strong>
              <div style={{ marginTop: 10 }}>
                <button className="btn btn-primary btn-sm" onClick={disconnectNow}>
                  {lang === "zh" ? "返回设备列表" : "Back to Devices"}
                </button>
              </div>
            </div>
          ) : errorMsg ? (
            <div>
              <strong>{errorMsg}</strong>
              <div className="btn-row" style={{ marginTop: 10, justifyContent: "center" }}>
                <button className="btn btn-primary btn-sm" onClick={requestIdr}>
                  {lang === "zh" ? "重新请求画面" : "Retry Keyframe"}
                </button>
                <button className="btn btn-sm" onClick={disconnectNow}>
                  {lang === "zh" ? "返回" : "Back"}
                </button>
              </div>
            </div>
          ) : (
            <span>
              {lang === "zh"
                ? `正在连接 ${hostLabel} (${session.appTitle}) 并等待首个硬解关键帧...`
                : `Connecting to ${hostLabel} (${session.appTitle}) — waiting for first keyframe...`}
            </span>
          )}
        </div>
      )}
    </div>
  );
}
