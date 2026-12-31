import { useEffect, useRef, useState } from "react";
import {
  ArrowLeft,
  ChevronDown,
  Crosshair,
  Keyboard,
  Maximize2,
  Minimize2,
  MonitorSmartphone,
  MousePointer2,
  Pin,
  PinOff,
  RefreshCw,
  ShieldAlert,
  Volume2,
  VolumeX,
} from "lucide-react";
import { api } from "../api";
import { domCodeToVk, eventModifiersMask, keyboardEventCode } from "../streaming/keycodes";
import { BuiltinOpusPlayer, BuiltinVideoDecoder, StreamStats } from "../streaming/webcodecs";
import { BuiltinStreamSession, EscHoldEvent, Language } from "../types";

const WS_MSG_VIDEO = 0x01;
const WS_MSG_AUDIO = 0x02;
const WS_MSG_STATS = 0x03;
const WS_MSG_H264_CONFIG = 0x04;

const WS_IN_MOUSE_ABS = 0x10;
const WS_IN_MOUSE_REL = 0x11;
const WS_IN_MOUSE_BTN = 0x12;
const WS_IN_SCROLL_V = 0x13;
const WS_IN_SCROLL_H = 0x14;
const WS_IN_KEY = 0x15;
const WS_IN_REQ_IDR = 0x16;

interface Props {
  session: BuiltinStreamSession;
  hostLabel: string;
  lang: Language;
  isMacClient: boolean;
  adaptiveResolution?: boolean;
  onExit: (quitRemoteApp: boolean) => Promise<void> | void;
}

function computeAdaptiveWindowSize(cssW: number, cssH: number, dpr: number): { w: number; h: number } {
  const scale = Math.min(2, Math.max(1, dpr || 1));
  let w = Math.round(cssW * scale);
  let h = Math.round(cssH * scale);
  if (w > 2560) {
    h = Math.round((h * 2560) / w);
    w = 2560;
  }
  if (h > 2160) {
    w = Math.round((w * 2160) / h);
    h = 2160;
  }
  return {
    w: Math.max(800, Math.floor(w / 8) * 8),
    h: Math.max(600, Math.floor(h / 8) * 8),
  };
}

export function StreamViewer({
  session: initialSession,
  hostLabel,
  lang,
  isMacClient,
  adaptiveResolution = false,
  onExit,
}: Props) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const wsRef = useRef<WebSocket | null>(null);
  const audioRef = useRef<BuiltinOpusPlayer | null>(null);
  const videoRef = useRef<BuiltinVideoDecoder | null>(null);

  const [session, setSession] = useState<BuiltinStreamSession>(initialSession);
  const [autoFitWindow, setAutoFitWindow] = useState<boolean>(adaptiveResolution && !initialSession.networkLimited);
  const [resizingTo, setResizingTo] = useState<string | null>(null);
  const [retryingStartup, setRetryingStartup] = useState(false);
  const startupRetryAttemptedRef = useRef(false);
  const [viewportSize, setViewportSize] = useState<{ w: number; h: number }>(() => ({
    w: Math.max(1, window.innerWidth),
    h: Math.max(1, window.innerHeight),
  }));
  const [frameSize, setFrameSize] = useState<{ w: number; h: number }>(() => ({
    w: Math.max(1, initialSession.width),
    h: Math.max(1, initialSession.height),
  }));
  const [status, setStatus] = useState<"connecting" | "live" | "closed">("connecting");
  const [viewerFirstFrameMs, setViewerFirstFrameMs] = useState<number | null>(null);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [muted, setMuted] = useState(false);
  const [relativeMouse, setRelativeMouse] = useState(false);
  const [swapCmdToCtrl, setSwapCmdToCtrl] = useState(isMacClient);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [hudOpen, setHudOpen] = useState(true);
  const [hudPinned, setHudPinned] = useState(false);
  const [mouseToast, setMouseToast] = useState<string | null>(null);
  const [needAxPerm, setNeedAxPerm] = useState(false);
  const [permDetail, setPermDetail] = useState<string>("");
  const [tapMode, setTapMode] = useState<string>("none");
  const [escHold, setEscHold] = useState<EscHoldEvent | null>(null);
  const promptedAxOnceRef = useRef(false);
  const [showExitModal, setShowExitModal] = useState(false);
  const [exitingMode, setExitingMode] = useState<"quit" | "disconnect" | null>(null);
  const hudHideTimerRef = useRef<number | null>(null);
  const mouseToastTimerRef = useRef<number | null>(null);
  const showExitModalRef = useRef(false);
  showExitModalRef.current = showExitModal;
  const exitingRef = useRef(false);
  exitingRef.current = exitingMode !== null;
  const resizingRef = useRef(false);
  resizingRef.current = resizingTo !== null || retryingStartup;
  const autoFitRef = useRef(autoFitWindow);
  autoFitRef.current = autoFitWindow;
  const sessionSizeRef = useRef({ w: session.width, h: session.height });
  sessionSizeRef.current = { w: session.width, h: session.height };
  const frameSizeRef = useRef(frameSize);
  frameSizeRef.current = frameSize;
  const resizeDebounceRef = useRef<number | null>(null);

  useEffect(() => {
    void api.builtinSetSwapCmd(swapCmdToCtrl).catch(() => {});
  }, [swapCmdToCtrl]);

  const resizeStreamToWindow = async (force = false) => {
    if (resizingRef.current || exitingRef.current) return;
    const target = computeAdaptiveWindowSize(
      window.innerWidth,
      window.innerHeight,
      window.devicePixelRatio || 1,
    );
    const cur = sessionSizeRef.current;
    if ((target.w === cur.w && target.h === cur.h) ||
        (!force && Math.abs(target.w - cur.w) < 64 && Math.abs(target.h - cur.h) < 64)) {
      return;
    }
    resizingRef.current = true;
    setResizingTo(`${target.w}×${target.h}`);
    setErrorMsg(null);
    try {
      const next = await api.builtinResizeStream(target.w, target.h);
      setSession(next);
      setStatus("connecting");
      showMouseToast(
        lang === "zh"
          ? `已适配窗口分辨率 (${next.width}×${next.height})`
          : `Adapted to ${next.width}×${next.height}`,
      );
    } catch (e) {
      setErrorMsg(String(e));
      if (wsRef.current?.readyState !== WebSocket.OPEN) setStatus("closed");
    } finally {
      resizingRef.current = false;
      setResizingTo(null);
    }
  };

  // Ferry-style live window resize / fullscreen adaptation:
  // 1) Immediately track viewport CSS dimensions so the canvas ALWAYS stays exact aspect-fit (zero stretching!).
  // 2) After dragging settles (750ms), re-negotiate Apollo Virtual Display to match the window size.
  useEffect(() => {
    const syncViewport = () => {
      setViewportSize({
        w: Math.max(1, window.innerWidth),
        h: Math.max(1, window.innerHeight),
      });
    };
    syncViewport();
    const onResize = () => {
      syncViewport();
      if (!autoFitRef.current || resizingRef.current || exitingRef.current) return;
      if (resizeDebounceRef.current !== null) {
        window.clearTimeout(resizeDebounceRef.current);
      }
      resizeDebounceRef.current = window.setTimeout(() => {
        resizeDebounceRef.current = null;
        if (autoFitRef.current && !resizingRef.current && !exitingRef.current) {
          void resizeStreamToWindow(false);
        }
      }, 750);
    };
    window.addEventListener("resize", onResize);
    return () => {
      window.removeEventListener("resize", onResize);
      if (resizeDebounceRef.current !== null) {
        window.clearTimeout(resizeDebounceRef.current);
      }
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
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

  const showMouseToast = (msg: string) => {
    setMouseToast(msg);
    if (mouseToastTimerRef.current !== null) {
      window.clearTimeout(mouseToastTimerRef.current);
    }
    mouseToastTimerRef.current = window.setTimeout(() => {
      setMouseToast(null);
      mouseToastTimerRef.current = null;
    }, 3200);
  };

  const applyMouseMode = async (lockGameMouse: boolean) => {
    setEscHold(null);
    const canvas = canvasRef.current;
    if (lockGameMouse) {
      // On macOS, the FIRST time entering Game Mode without Accessibility permission,
      // trigger the native system authorization dialog on the main thread BEFORE hiding/locking the cursor
      // so TailStream auto-registers into System Settings -> Accessibility without manual Finder search!
      if (isMacClient && !promptedAxOnceRef.current) {
        try {
          const perm = await api.checkMacosInputPermissions();
          if (!perm.accessibility || !perm.inputMonitoring) {
            promptedAxOnceRef.current = true;
            setNeedAxPerm(true);
            setPermDetail(`ax=${perm.accessibility} post=${perm.postEvent} listen=${perm.inputMonitoring}`);
            await api.openAccessibilitySettings();
            showMouseToast(
              lang === "zh"
                ? !perm.accessibility
                  ? "已向 macOS 申请「辅助功能」，授权后即可拦截截屏/Snipaste（暂不授权可再点一次「游戏锁鼠」）"
                  : "已授权辅助功能，还需在刚打开的「输入监控」中勾选 TailStream 才能拦截截屏/Snipaste（暂不授权可再点一次）"
                : "Requested missing macOS Accessibility / Input Monitoring permission",
            );
            return;
          }
        } catch {
          // ignore
        }
      }
      setRelativeMouse(true);
      setHudOpen(false);
      setHudPinned(false);
      let sysCaptured = false;
      let axNeeded = false;
      let activeTapMode = "none";
      let detail = "";
      try {
        const res = await api.builtinSetMouseLock(true);
        sysCaptured = res.sysKeysCaptured;
        axNeeded = res.accessibilityNeeded;
        activeTapMode = res.tapMode || "none";
        detail = res.permDetail || "";
      } catch {
        // Fallback for non-Tauri dev previews
      }
      setNeedAxPerm(axNeeded);
      setTapMode(activeTapMode);
      setPermDetail(detail);
      // On Windows/WebView2, Pointer Lock also activates raw relative movementX/Y;
      // on macOS WKWebView, Rust CoreGraphics handles cursor lock + 250Hz CGGetLastMouseDelta natively.
      if (!isMacClient) {
        try {
          canvas?.requestPointerLock?.();
        } catch {
          // ignore
        }
      }
      showMouseToast(
        lang === "zh"
          ? isMacClient
            ? sysCaptured
              ? `游戏模式全键盘独占 (${activeTapMode.toUpperCase()} 全拦截：截屏/Snipaste/微信/Cmd+Tab 均不跳出) · 长按 Esc 3 秒释放`
              : axNeeded
                ? "未获「辅助功能」权限（更新包后需重新开关勾选 TailStream），截屏/Snipaste 仍会穿透"
                : "游戏鼠标已锁定在窗口内 · 长按 Esc 3 秒（或 Ctrl+Option+M）释放"
            : "游戏模式已锁定（已拦截 Alt+Tab / Win 键）· 长按 Esc 3 秒释放"
          : isMacClient
            ? sysCaptured
              ? `Game Mode Full Keyboard Capture (${activeTapMode.toUpperCase()}) — Hold Esc 3s`
              : "Mouse & Cmd+Tab locked — Re-grant Accessibility to block Screenshots/Snipaste"
            : "Game Mode Locked (Alt+Tab/Win captured) — Hold Esc 3s to release",
      );
    } else {
      setRelativeMouse(false);
      try {
        await api.builtinSetMouseLock(false);
      } catch {
        // ignore
      }
      if (document.pointerLockElement) {
        document.exitPointerLock();
      }
      showMouseToast(
        lang === "zh"
          ? "已切换为办公鼠标（光标可自由移出窗口）"
          : "Desktop Mouse mode (cursor unlocked)",
      );
    }
  };

  const openExitDialog = () => {
    if (exitingRef.current) return;
    if (relMouseRef.current) {
      void applyMouseMode(false);
    }
    setShowExitModal(true);
  };

  const performGracefulExit = async (quitRemoteApp: boolean) => {
    if (exitingRef.current) return;
    exitingRef.current = true;
    setShowExitModal(true);
    setExitingMode(quitRemoteApp ? "quit" : "disconnect");
    void api.builtinSetMouseLock(false).catch(() => {});
    if (document.fullscreenElement) {
      void document.exitFullscreen().catch(() => {});
    }
    if (document.pointerLockElement) {
      document.exitPointerLock();
    }
    // IMPORTANT: Do NOT abruptly close the WebSocket before Rust runs graceful_disconnect_stream()
    // + /cancel — let builtinStopStream(quitRemoteApp) orchestrate ENet flush & Apollo cleanup cleanly!
    try {
      await onExit(quitRemoteApp);
    } catch (e) {
      exitingRef.current = false;
      setExitingMode(null);
      setErrorMsg(String(e));
    }
  };

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    let disposed = false;
    const viewerStarted = performance.now();
    let lastMetricsAt = viewerStarted;
    let firstFrameElapsed: number | undefined;

    setViewerFirstFrameMs(null);
    setStatus("connecting");
    setFrameSize({ w: Math.max(1, session.width), h: Math.max(1, session.height) });
    setStats((prev) => ({
      ...prev,
      fps: 0,
      codec: session.codec,
      decodedFrames: 0,
      droppedFrames: 0,
    }));

    const audio = new BuiltinOpusPlayer(session.audioSampleRate, session.audioChannels);
    audioRef.current = audio;

    const video = new BuiltinVideoDecoder(
      canvas,
      session.width,
      session.height,
      session.codec,
      (msg) => setErrorMsg(msg),
      () => requestIdr(),
      (w, h) => {
        if (disposed) return;
        setFrameSize((prev) => (prev.w === w && prev.h === h ? prev : { w, h }));
      },
      () => {
        if (disposed) return;
        firstFrameElapsed = Math.round(performance.now() - viewerStarted);
        setViewerFirstFrameMs(firstFrameElapsed);
        setErrorMsg(null);
        if (session.sessionId !== undefined) {
          void api.builtinRecordViewerMetrics({ sessionId: session.sessionId, firstFrameMs: firstFrameElapsed,
            renderedFps: 0, decodedFrames: 1, droppedFrames: 0, decodeQueue: 0 }).catch(() => {});
        }
        // Clear the initial overlay immediately; do not wait for the next
        // once-per-second diagnostic packet to acknowledge the first frame.
        setStats((prev) => ({ ...prev, decodedFrames: Math.max(prev.decodedFrames, 1) }));
      },
    );
    videoRef.current = video;

    const ws = new WebSocket(session.wsUrl);
    ws.binaryType = "arraybuffer";
    wsRef.current = ws;

    ws.onopen = () => {
      if (disposed) return;
      setStatus("live");
      setErrorMsg(null);
      requestIdr();
    };

    // Some host engines accept RTSP/ENet while their first capture session
    // never produces media. Request an IDR first, then do one clean restart
    // instead of keeping the viewer black indefinitely.
    const idrTimer = window.setTimeout(() => {
      if (!disposed && firstFrameElapsed === undefined && !exitingRef.current &&
          !resizingRef.current && ws.readyState === WebSocket.OPEN) requestIdr();
    }, 4000);
    const firstFrameTimer = window.setTimeout(async () => {
      if (disposed || firstFrameElapsed !== undefined || exitingRef.current) return;
      if (showExitModalRef.current || resizingRef.current || startupRetryAttemptedRef.current ||
          ws.readyState !== WebSocket.OPEN) {
        setErrorMsg(lang === "zh"
          ? "主机已连接但未返回视频首帧，请刷新关键帧或断开重连。"
          : "Connected, but the host has not sent a video frame. Retry a keyframe or reconnect.");
        return;
      }
      startupRetryAttemptedRef.current = true;
      resizingRef.current = true;
      setRetryingStartup(true);
      setErrorMsg(null);
      try {
        // Existing lifecycle-serialized reconnect path: same target/app and
        // same resolution; gracefully cleans up the failed session first.
        const next = await api.builtinResizeStream(session.width, session.height);
        if (!disposed) setSession(next);
      } catch (e) {
        if (!disposed) {
          setErrorMsg(String(e));
          if (ws.readyState !== WebSocket.OPEN) setStatus("closed");
        }
      } finally {
        if (!disposed) {
          resizingRef.current = false;
          setRetryingStartup(false);
        }
      }
    }, 10000);

    ws.onmessage = (ev: MessageEvent) => {
      if (disposed || !(ev.data instanceof ArrayBuffer)) return;
      const bytes = new Uint8Array(ev.data);
      if (bytes.length < 2) return;
      const view = new DataView(ev.data);
      const kind = bytes[0];

      if (kind === WS_MSG_H264_CONFIG && bytes.length > 3) {
        const codecLen = bytes[1];
        if (bytes.length > 2 + codecLen) {
          const codec = new TextDecoder().decode(bytes.subarray(2, 2 + codecLen));
          const desc = bytes.subarray(2 + codecLen);
          video.configureAvcc(codec, desc);
        }
      } else if (kind === WS_MSG_VIDEO && bytes.length > 10) {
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
          if (session.sessionId !== undefined && performance.now() - lastMetricsAt >= 5000) {
            lastMetricsAt = performance.now();
            void api.builtinRecordViewerMetrics({
              sessionId: session.sessionId, firstFrameMs: firstFrameElapsed,
              renderedFps: video.renderedFps, decodedFrames: video.decodedFrames,
              droppedFrames: video.droppedFrames + (parsed.droppedVideoFrames ?? 0),
              decodeQueue: video.decodeQueueSize,
            }).catch(() => {});
          }
          setStats({
            fps: video.renderedFps,
            kbps: parsed.kbps ?? 0,
            hostLatencyMs: parsed.hostLatencyMs ?? 0,
            networkRttMs: parsed.networkRttMs ?? undefined,
            networkJitterMs: parsed.networkJitterMs ?? undefined,
            videoRecoveryRequests: parsed.videoRecoveryRequests ?? 0,
            codec: parsed.codec ?? session.codec,
            uptimeSec: parsed.uptimeSec ?? 0,
            decodedFrames: video.decodedFrames,
            droppedFrames: video.droppedFrames + (parsed.droppedVideoFrames ?? 0),
          });
        } catch {
          // ignore malformed stats
        }
      }
    };

    ws.onerror = () => {
      if (disposed || resizingRef.current) return;
      setErrorMsg(lang === "zh" ? "本地媒体连接中断" : "Local media socket error");
    };

    ws.onclose = () => {
      if (disposed || resizingRef.current) return;
      setStatus("closed");
    };

    // Keyboard listeners attached to window while viewing remote desktop
    const onKeyDown = (e: KeyboardEvent) => {
      const code = keyboardEventCode(e);
      if (showExitModalRef.current) {
        if (code === "Escape" && !exitingRef.current) {
          e.preventDefault();
          setShowExitModal(false);
        }
        return;
      }
      // Emergency exit combo: Ctrl + Alt/Option + Shift + Q -> open confirmation modal
      if (e.ctrlKey && e.altKey && e.shiftKey && code === "KeyQ") {
        e.preventDefault();
        openExitDialog();
        return;
      }
      // Toggle Office / Game Mouse Lock: Ctrl + Opt/Alt + M (or + Shift + M / + Shift + Z)
      if (
        e.ctrlKey &&
        e.altKey &&
        !e.metaKey &&
        (code === "KeyM" || (e.shiftKey && code === "KeyZ"))
      ) {
        e.preventDefault();
        void applyMouseMode(!relMouseRef.current);
        return;
      }
      // Native 250Hz OS hardware polling in Rust handles 3s hold-Esc unlock (immune to WKWebView/IME);
      // suppress key-repeat spam of Esc while locked so games don't flicker menus during a 3s hold.
      if (code === "Escape" && relMouseRef.current && e.repeat) {
        e.preventDefault();
        return;
      }

      const vk = domCodeToVk(code, swapCmdRef.current);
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
      const code = keyboardEventCode(e);
      if (showExitModalRef.current) return;
      const vk = domCodeToVk(code, swapCmdRef.current);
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
      if (!isMacClient && !document.pointerLockElement && relMouseRef.current) {
        void applyMouseMode(false);
      }
    };

    let unlistenMouseLock: (() => void) | null = null;
    void api.onStreamMouseLock((locked) => {
      const wasLocked = relMouseRef.current;
      setRelativeMouse(locked);
      if (!locked) {
        setEscHold(null);
        if (document.pointerLockElement) {
          document.exitPointerLock();
        }
        if (wasLocked) {
          showMouseToast(
            lang === "zh"
              ? "已切换为办公鼠标（光标已释放）"
              : "Desktop Mouse mode (cursor unlocked)",
          );
        }
      }
    }).then((fn) => {
      if (disposed) fn(); else unlistenMouseLock = fn;
    });

    let unlistenEscHold: (() => void) | null = null;
    void api.onStreamEscHold((ev) => {
      setEscHold(ev.holding ? ev : null);
    }).then((fn) => {
      if (disposed) fn(); else unlistenEscHold = fn;
    });

    let unlistenCloseReq: (() => void) | null = null;
    void api.onStreamCloseRequested(() => {
      openExitDialog();
    }).then((fn) => {
      if (disposed) fn(); else unlistenCloseReq = fn;
    });

    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("keyup", onKeyUp, true);
    document.addEventListener("fullscreenchange", onFsChange);
    document.addEventListener("pointerlockchange", onPlChange);

    // Auto-collapse toolbar to the slim top handle after 3.5s so Windows tabs stay clickable
    const hudTimer = window.setTimeout(() => setHudOpen(false), 3500);

    return () => {
      disposed = true;
      window.clearTimeout(idrTimer);
      window.clearTimeout(firstFrameTimer);
      window.clearTimeout(hudTimer);
      if (hudHideTimerRef.current !== null) {
        window.clearTimeout(hudHideTimerRef.current);
      }
      if (mouseToastTimerRef.current !== null) {
        window.clearTimeout(mouseToastTimerRef.current);
      }
      unlistenMouseLock?.();
      unlistenEscHold?.();
      unlistenCloseReq?.();
      void api.builtinSetMouseLock(false).catch(() => {});
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("keyup", onKeyUp, true);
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
    // Use Tauri native OS window fullscreen (same as macOS green button) instead of HTML5
    // el.requestFullscreen(), which hijacks Esc and conflicts with Game Mouse Lock!
    try {
      const next = await api.builtinToggleStreamFullscreen();
      setIsFullscreen(next);
    } catch {
      const el = containerRef.current;
      if (!el) return;
      if (document.fullscreenElement) {
        await document.exitFullscreen();
      } else {
        await el.requestFullscreen();
      }
    }
  };

  const handleMouseMove = (e: React.MouseEvent<HTMLCanvasElement>) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    if (relativeMouse || document.pointerLockElement === canvas) {
      // On macOS, Rust CoreGraphics polls CGGetLastMouseDelta at 250Hz directly while locked
      if (isMacClient) return;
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

    // Because <canvas> CSS box is sized directly to exact aspect-preserving (cssW × cssH)
    // matching actual decoded VideoFrame dimensions, rect IS the exact rendered video frame (zero stretch/offset!).
    const normX = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    const normY = Math.max(0, Math.min(1, (e.clientY - rect.top) / rect.height));
    const refW = Math.max(1, frameSizeRef.current.w || session.width);
    const refH = Math.max(1, frameSizeRef.current.h || session.height);
    const x = Math.round(normX * refW);
    const y = Math.round(normY * refH);

    const buf = new ArrayBuffer(9);
    const dv = new DataView(buf);
    dv.setUint8(0, WS_IN_MOUSE_ABS);
    dv.setInt16(1, x, true);
    dv.setInt16(3, y, true);
    dv.setInt16(5, refW, true);
    dv.setInt16(7, refH, true);
    sendBinary(buf);
  };

  const handleMouseBtn = (e: React.MouseEvent<HTMLCanvasElement>, down: boolean) => {
    // Preventing the default click also prevents WebView2 from focusing an unfocusable canvas.
    if (down) e.currentTarget.focus({ preventScroll: true });
    e.preventDefault();
    audioRef.current?.resume();
    if (relativeMouse && !isMacClient && document.pointerLockElement !== canvasRef.current) {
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

  const openHud = () => {
    if (hudHideTimerRef.current !== null) {
      window.clearTimeout(hudHideTimerRef.current);
      hudHideTimerRef.current = null;
    }
    setHudOpen(true);
  };

  const scheduleHideHud = () => {
    if (hudPinned) return;
    if (hudHideTimerRef.current !== null) {
      window.clearTimeout(hudHideTimerRef.current);
    }
    hudHideTimerRef.current = window.setTimeout(() => {
      setHudOpen(false);
      hudHideTimerRef.current = null;
    }, 650);
  };

  const hudExpanded = hudOpen || hudPinned;
  // Compute exact aspect-preserving CSS dimensions for <canvas> (immune to WKWebView WebGL object-fit bugs)
  const fitScale = Math.min(
    viewportSize.w / Math.max(1, frameSize.w),
    viewportSize.h / Math.max(1, frameSize.h),
  );
  const canvasCssW = Math.max(1, Math.round(frameSize.w * fitScale));
  const canvasCssH = Math.max(1, Math.round(frameSize.h * fitScale));

  return (
    <div ref={containerRef} className="stream-viewport">
      {/* Top-center non-blocking dock: slim pull-tab when idle, single-row glass capsule on hover */}
      <div className="stream-hud-dock">
        {hudExpanded ? (
          <div
            className="stream-hud-pill"
            onMouseEnter={openHud}
            onMouseLeave={scheduleHideHud}
          >
            <button
              type="button"
              className="hud-btn danger"
              onClick={openExitDialog}
              title={lang === "zh" ? "断开远程控制 (Ctrl+Opt+Shift+Q)" : "Disconnect (Ctrl+Alt+Shift+Q)"}
            >
              <ArrowLeft size={13} />
              <span>{lang === "zh" ? "断开" : "Exit"}</span>
            </button>

            <div className="hud-sep" />

            <div className="hud-meta">
              <strong className="hud-host">{hostLabel}</strong>
              <span className="hud-stats mono" title={session.connectTimings
                ? `Route ${session.connectTimings.routeMs} ms · Server info ${session.connectTimings.serverInfoMs} ms · Handshake ${session.connectTimings.handshakeMs} ms · Cleanup ${session.connectTimings.previousCleanupMs} ms · Backend total ${session.connectTimings.totalMs} ms · Viewer first frame ${viewerFirstFrameMs ?? "…"} ms · Dropped ${stats.droppedFrames} · RTT ${stats.networkRttMs?.toFixed(0) ?? "?"}ms · Jitter ${stats.networkJitterMs?.toFixed(0) ?? "?"}ms · Recovery ${stats.videoRecoveryRequests ?? 0} · Target ${session.effectiveBitrateKbps ? session.effectiveBitrateKbps / 1000 : "?"}Mbps`
                : undefined}>
                {session.appTitle} · {frameSize.w}×{frameSize.h} · {stats.fps}fps ·{" "}
                {(stats.kbps / 1000).toFixed(1)}Mbps · {stats.networkRttMs != null ? `RTT ${Math.round(stats.networkRttMs)}ms` : `Host ${stats.hostLatencyMs}ms`} · {stats.codec}
              </span>
            </div>

            <span className={`hud-net-pill ${session.routedViaTsnet ? "ok" : "info"}`}>
              <span className="hud-net-dot" />
              {session.routedViaTsnet ? "tsnet" : "Direct"}
            </span>

            <div className="hud-sep" />

            <div className="hud-seg" role="group" aria-label="Mouse mode">
              <button
                type="button"
                className={`hud-seg-btn ${!relativeMouse ? "active" : ""}`}
                onClick={() => void applyMouseMode(false)}
                title={lang === "zh" ? "办公鼠标：光标自由进出窗口，绝对坐标精准点击" : "Desktop Mouse: free cursor"}
              >
                <MousePointer2 size={12} />
                <span>{lang === "zh" ? "办公" : "Office"}</span>
              </button>
              <button
                type="button"
                className={`hud-seg-btn ${relativeMouse ? "active" : ""}`}
                onClick={() => void applyMouseMode(true)}
                title={
                  lang === "zh"
                    ? isMacClient
                      ? "游戏锁鼠：光标锁定在窗口内不能移出（长按 Esc 3 秒或按 Ctrl+Option+M 解锁）"
                      : "游戏锁鼠：光标锁定在窗口内不能移出（长按 Esc 3 秒或按 Ctrl+Alt+M 解锁）"
                    : "Game Mouse: locks cursor inside window (Hold Esc 3s to release)"
                }
              >
                <Crosshair size={12} />
                <span>{lang === "zh" ? "游戏锁鼠" : "Game Lock"}</span>
              </button>
            </div>

            {isMacClient && needAxPerm && (
              <button
                type="button"
                className="hud-btn active"
                onClick={() => {
                  void applyMouseMode(false);
                  void api.openAccessibilitySettings();
                }}
                title="授予「辅助功能 / 输入监控」后即可同时拦截截图(⌘⇧3/4/5)、Spotlight 和切桌面"
              >
                <ShieldAlert size={13} />
                <span>{lang === "zh" ? "授权防截图/Spotlight" : "Allow Full Key Capture"}</span>
              </button>
            )}

            <button
              type="button"
              className={`hud-btn ${autoFitWindow ? "active" : ""}`}
              disabled={resizingTo !== null}
              onClick={() => {
                const target = computeAdaptiveWindowSize(
                  window.innerWidth,
                  window.innerHeight,
                  window.devicePixelRatio || 1,
                );
                const differs =
                  Math.abs(target.w - session.width) >= 64 ||
                  Math.abs(target.h - session.height) >= 64;
                if (!autoFitWindow) {
                  setAutoFitWindow(true);
                  if (differs) void resizeStreamToWindow(true);
                } else if (differs) {
                  void resizeStreamToWindow(true);
                } else {
                  setAutoFitWindow(false);
                }
              }}
              title={
                lang === "zh"
                  ? "Ferry 同款：拖动窗口或全屏时自动适配 Windows 虚拟显示器分辨率（零黑边）"
                  : "Auto-adapt host Virtual Display resolution to window size"
              }
            >
              <MonitorSmartphone size={13} />
              <span>
                {resizingTo
                  ? resizingTo
                  : lang === "zh"
                    ? "适配窗口"
                    : "Fit Window"}
              </span>
            </button>

            {isMacClient && (
              <button
                type="button"
                className={`hud-btn ${swapCmdToCtrl ? "active" : ""}`}
                onClick={() => setSwapCmdToCtrl((v) => !v)}
                title="Map macOS Cmd to Windows Ctrl"
              >
                <Keyboard size={13} />
                <span>⌘→Ctrl</span>
              </button>
            )}

            <button
              type="button"
              className="hud-btn icon-only"
              onClick={toggleMute}
              title={muted ? (lang === "zh" ? "取消静音" : "Unmute") : (lang === "zh" ? "静音" : "Mute")}
            >
              {muted ? <VolumeX size={14} /> : <Volume2 size={14} />}
            </button>

            <button
              type="button"
              className="hud-btn icon-only"
              onClick={requestIdr}
              title={lang === "zh" ? "刷新画面关键帧" : "Request Keyframe"}
            >
              <RefreshCw size={13} />
            </button>

            <button
              type="button"
              className="hud-btn icon-only"
              onClick={toggleFullscreen}
              title={isFullscreen ? (lang === "zh" ? "退出全屏" : "Exit Fullscreen") : (lang === "zh" ? "全屏显示" : "Fullscreen")}
            >
              {isFullscreen ? <Minimize2 size={13} /> : <Maximize2 size={13} />}
            </button>

            <button
              type="button"
              className={`hud-btn icon-only ${hudPinned ? "active" : ""}`}
              onClick={() => setHudPinned((v) => !v)}
              title={hudPinned ? (lang === "zh" ? "取消固定工具条" : "Unpin toolbar") : (lang === "zh" ? "固定工具条" : "Pin toolbar")}
            >
              {hudPinned ? <PinOff size={13} /> : <Pin size={13} />}
            </button>
          </div>
        ) : (
          <button
            type="button"
            className="stream-hud-handle"
            onMouseEnter={openHud}
            onClick={openHud}
            title={lang === "zh" ? "展开远程控制工具条" : "Show stream toolbar"}
          >
            <span className="hud-net-dot" />
            <span>{hostLabel}</span>
            <span className="mono" style={{ opacity: 0.78 }}>
              {relativeMouse
                ? lang === "zh"
                  ? needAxPerm
                    ? "游戏锁鼠(未授权全键拦截) · "
                    : tapMode !== "none"
                      ? `全键独占(${tapMode.toUpperCase()}) · `
                      : "游戏锁鼠 · "
                  : needAxPerm
                    ? "Locked (No AX) · "
                    : "Locked · "
                : ""}
              {stats.fps}fps · {stats.networkRttMs != null ? `RTT ${Math.round(stats.networkRttMs)}ms` : `Host ${stats.hostLatencyMs}ms`}
            </span>
            <ChevronDown size={12} />
          </button>
        )}
      </div>

      {/* Hold-Esc live progress hint (driven by native OS key-state polling) & toast */}
      {escHold && escHold.holding ? (
        <div className="stream-mouse-toast esc-hold">
          <span>
            {lang === "zh"
              ? `继续按住 Esc 释放游戏鼠标（还剩 ${Math.max(0, (escHold.targetMs - escHold.elapsedMs) / 1000).toFixed(1)} 秒）`
              : `Hold Esc to release mouse (${Math.max(0, (escHold.targetMs - escHold.elapsedMs) / 1000).toFixed(1)}s)`}
          </span>
          <div className="esc-hold-track">
            <div
              className="esc-hold-fill"
              style={{
                width: `${Math.min(100, Math.max(0, (escHold.elapsedMs / Math.max(1, escHold.targetMs)) * 100))}%`,
              }}
            />
          </div>
        </div>
      ) : (
        <>
          {mouseToast && <div className="stream-mouse-toast">{mouseToast}</div>}
          {isMacClient && needAxPerm && (
            <button
              type="button"
              className="stream-perm-pill"
              onClick={() => {
                if (relativeMouse) {
                  void applyMouseMode(false);
                }
                void api.openAccessibilitySettings();
              }}
            >
              <ShieldAlert size={13} />
              <span>
                {lang === "zh"
                  ? relativeMouse
                    ? `未获完整键盘监听权限 (${permDetail || "需辅助功能+输入监控"})，Snipaste / 截屏仍会穿透 · 长按 Esc 3 秒解锁后点此授权`
                    : `点此授权缺失权限 (${permDetail || "辅助功能 + 输入监控"}) → 彻底拦截截屏 / Snipaste / 微信热键`
                  : `Grant Accessibility + Input Monitoring (${permDetail}) to capture Screenshots / Snipaste`}
              </span>
            </button>
          )}
        </>
      )}

      {/* Main Hardware-Decoded Remote Desktop Canvas (fresh key per wsUrl prevents stale WebGL viewport) */}
      <canvas
        key={session.wsUrl}
        ref={canvasRef}
        tabIndex={0}
        aria-label="Remote desktop"
        className={`stream-canvas ${relativeMouse ? "locked-cursor" : ""}`}
        width={frameSize.w}
        height={frameSize.h}
        style={{ width: `${canvasCssW}px`, height: `${canvasCssH}px` }}
        onMouseMove={handleMouseMove}
        onMouseDown={(e) => handleMouseBtn(e, true)}
        onMouseUp={(e) => handleMouseBtn(e, false)}
        onWheel={handleWheel}
        onContextMenu={(e) => e.preventDefault()}
      />

      {/* Ferry-style resize veil during live Virtual Display renegotiation */}
      {resizingTo && !showExitModal && <div className="stream-resize-veil" />}

      {/* Connecting / Resizing / Error Overlay */}
      {!showExitModal && (retryingStartup || resizingTo || status !== "live" || stats.decodedFrames === 0 || errorMsg) && (
        <div className="stream-overlay-banner">
          {retryingStartup ? (
            <span>{lang === "zh" ? "主机未返回首帧，正在自动重连一次..." : "No first frame; reconnecting once..."}</span>
          ) : resizingTo ? (
            <span>
              {lang === "zh"
                ? `正在将远程虚拟显示器适配到 ${resizingTo}，请稍候 1–2 秒...`
                : `Adapting remote Virtual Display to ${resizingTo}...`}
            </span>
          ) : status === "closed" ? (
            <div>
              <strong>{lang === "zh" ? "远程会话已结束" : "Stream session ended"}</strong>
              <div style={{ marginTop: 10 }}>
                <button
                  className="btn btn-primary btn-sm"
                  onClick={() => void performGracefulExit(true)}
                >
                  {lang === "zh" ? "关闭联机窗口" : "Close Stream Window"}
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
                <button className="btn btn-sm" onClick={() => void performGracefulExit(true)}>
                  {lang === "zh" ? "关闭窗口" : "Close"}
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

      {/* Synchronous Graceful Exit Confirmation Modal (prevents abrupt close from wedging Apollo :47984) */}
      {showExitModal && (
        <div className="modal-backdrop" style={{ zIndex: 1020 }}>
          <div className="modal-box" style={{ maxWidth: 440 }}>
            <div className="card-header">
              <h3 className="card-title">
                {lang === "zh" ? "退出远程桌面" : "Leave Remote Desktop"}
              </h3>
            </div>
            <div className="stat-meta mono">
              {hostLabel} · {session.appTitle}
            </div>

            {exitingMode ? (
              <div className="exit-wait-box">
                <div className="exit-spinner" />
                <div>
                  <div style={{ fontWeight: 600, marginBottom: 2 }}>
                    {exitingMode === "quit"
                      ? lang === "zh"
                        ? "正在正常退出并关闭 Windows 虚拟显示器..."
                        : "Gracefully quitting app & removing Virtual Display..."
                      : lang === "zh"
                        ? "正在优雅断开串流连接..."
                        : "Gracefully disconnecting stream..."}
                  </div>
                  <div className="stat-meta">
                    {lang === "zh"
                      ? "请等待 1–2 秒完成主机端正常收尾，避免下次连接超时"
                      : "Waiting for host cleanup so the next connection stays healthy"}
                  </div>
                </div>
              </div>
            ) : (
              <>
                <p className="muted" style={{ margin: 0, fontSize: 12.5, lineHeight: 1.55 }}>
                  {lang === "zh"
                    ? "点击下方按钮将同步完成 ENet 断开握手并通知主机端正常收尾；选「退出并关闭虚拟显示器」会立刻回收 Windows 虚拟屏，同时保留 TailStream 主窗口。"
                    : "Gracefully flushes disconnect handshake before closing this window. TailStream main window stays open."}
                </p>
                <div style={{ display: "flex", flexDirection: "column", gap: 8, marginTop: 4 }}>
                  <button
                    type="button"
                    className="btn btn-primary"
                    style={{ width: "100%", padding: "10px 14px" }}
                    onClick={() => void performGracefulExit(true)}
                  >
                    {lang === "zh"
                      ? "退出并关闭 Windows 虚拟显示器（推荐）"
                      : "Quit & Remove Virtual Display (Recommended)"}
                  </button>
                  <button
                    type="button"
                    className="btn"
                    style={{ width: "100%" }}
                    onClick={() => void performGracefulExit(false)}
                  >
                    {lang === "zh"
                      ? "仅断开画面（保留远程应用继续运行）"
                      : "Disconnect Only (Keep Remote App Running)"}
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm"
                    style={{ width: "100%", background: "transparent" }}
                    onClick={() => setShowExitModal(false)}
                  >
                    {lang === "zh" ? "取消，继续远程控制" : "Cancel"}
                  </button>
                </div>
              </>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
