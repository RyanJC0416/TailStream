// Built-in WebCodecs H.264/HEVC Video + Opus Audio Decoder for TailStream
// Works natively in both macOS WKWebView (VideoToolbox) and Windows WebView2 (Chromium DXVA/D3D11).

export interface StreamStats {
  fps: number;
  kbps: number;
  hostLatencyMs: number;
  networkRttMs?: number;
  networkJitterMs?: number;
  videoRecoveryRequests?: number;
  codec: string;
  uptimeSec: number;
  decodedFrames: number;
  droppedFrames: number;
}

// Fast WebGL GPU zero-copy VideoFrame presenter (fallback to 2D canvas only if WebGL unavailable).
// Renders directly on VideoDecoder.output without macOS WKWebView's 60Hz requestAnimationFrame cap!
class VideoFramePresenter {
  private canvas: HTMLCanvasElement;
  private gl: WebGLRenderingContext | null = null;
  private tex: WebGLTexture | null = null;
  private program: WebGLProgram | null = null;
  private buffer: WebGLBuffer | null = null;
  private ctx2d: CanvasRenderingContext2D | null = null;
  private vpW = 0;
  private vpH = 0;
  private onFrameSizeCb?: (w: number, h: number) => void;

  constructor(canvas: HTMLCanvasElement, onFrameSize?: (w: number, h: number) => void) {
    this.canvas = canvas;
    this.onFrameSizeCb = onFrameSize;
    const gl =
      (canvas.getContext("webgl2", {
        alpha: false,
        antialias: false,
        depth: false,
        stencil: false,
        preserveDrawingBuffer: false,
        powerPreference: "high-performance",
      }) as WebGLRenderingContext | null) ||
      (canvas.getContext("webgl", {
        alpha: false,
        antialias: false,
        depth: false,
        stencil: false,
        preserveDrawingBuffer: false,
        powerPreference: "high-performance",
      }) as WebGLRenderingContext | null);

    if (gl && this.initWebGL(gl)) {
      this.gl = gl;
    } else {
      this.ctx2d = canvas.getContext("2d", { alpha: false });
    }
  }

  private initWebGL(gl: WebGLRenderingContext): boolean {
    const vsSrc = `
      attribute vec2 aPos;
      varying vec2 vUv;
      void main() {
        vUv = vec2(aPos.x * 0.5 + 0.5, 0.5 - aPos.y * 0.5);
        gl_Position = vec4(aPos, 0.0, 1.0);
      }
    `;
    const fsSrc = `
      precision mediump float;
      varying vec2 vUv;
      uniform sampler2D uTex;
      void main() {
        gl_FragColor = texture2D(uTex, vUv);
      }
    `;
    const compile = (type: number, src: string) => {
      const sh = gl.createShader(type);
      if (!sh) return null;
      gl.shaderSource(sh, src);
      gl.compileShader(sh);
      if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
        gl.deleteShader(sh);
        return null;
      }
      return sh;
    };
    const vs = compile(gl.VERTEX_SHADER, vsSrc);
    const fs = compile(gl.FRAGMENT_SHADER, fsSrc);
    if (!vs || !fs) return false;

    const prog = gl.createProgram();
    if (!prog) return false;
    gl.attachShader(prog, vs);
    gl.attachShader(prog, fs);
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) return false;
    gl.useProgram(prog);

    // Single oversized triangle covering [-1, 1] clip space (faster than 2-triangle quad)
    const vbo = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    const loc = gl.getAttribLocation(prog, "aPos");
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);

    const tex = gl.createTexture();
    if (!tex) return false;
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.viewport(0, 0, this.canvas.width || 1, this.canvas.height || 1);
    this.vpW = this.canvas.width || 0;
    this.vpH = this.canvas.height || 0;
    this.tex = tex;
    this.program = prog;
    this.buffer = vbo;
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    return true;
  }

  public present(frame: VideoFrame) {
    const w = frame.displayWidth || frame.codedWidth;
    const h = frame.displayHeight || frame.codedHeight;
    if (w <= 0 || h <= 0) return;
    const sizeChanged = this.canvas.width !== w || this.canvas.height !== h || this.vpW !== w || this.vpH !== h;
    if (sizeChanged) {
      if (this.canvas.width !== w) this.canvas.width = w;
      if (this.canvas.height !== h) this.canvas.height = h;
      if (this.gl) {
        this.gl.viewport(0, 0, w, h);
      }
      this.vpW = w;
      this.vpH = h;
      this.onFrameSizeCb?.(w, h);
    }
    if (this.gl && this.tex) {
      this.gl.bindTexture(this.gl.TEXTURE_2D, this.tex);
      this.gl.texImage2D(
        this.gl.TEXTURE_2D,
        0,
        this.gl.RGBA,
        this.gl.RGBA,
        this.gl.UNSIGNED_BYTE,
        frame,
      );
      this.gl.drawArrays(this.gl.TRIANGLES, 0, 3);
    } else if (this.ctx2d) {
      this.ctx2d.drawImage(frame, 0, 0);
    }
  }

  public close() {
    const gl = this.gl;
    if (gl) {
      if (this.tex) gl.deleteTexture(this.tex);
      if (this.buffer) gl.deleteBuffer(this.buffer);
      if (this.program) gl.deleteProgram(this.program);
    }
    this.tex = null;
    this.buffer = null;
    this.program = null;
    this.gl = null;
    this.ctx2d = null;
  }
}

export class BuiltinVideoDecoder {
  private presenter: VideoFramePresenter;
  private decoder: VideoDecoder | null = null;
  private codecFamily: "H264" | "HEVC" | "AV1";
  private configured = false;
  private closed = false;
  private waitingForKey = true;
  private width: number;
  private height: number;
  public decodedFrames = 0;
  public droppedFrames = 0;
  private renderedThisWindow = 0;
  public renderedFps = 0;
  private lastFpsMark = performance.now();
  private onErrorCb: (msg: string) => void;
  private onRequestIdrCb: () => void;

  constructor(
    canvas: HTMLCanvasElement,
    width: number,
    height: number,
    codec: string,
    onError: (msg: string) => void,
    onRequestIdr: () => void,
    onFrameSize?: (w: number, h: number) => void,
    private onFirstFrame?: () => void,
  ) {
    this.presenter = new VideoFramePresenter(canvas, onFrameSize);
    this.width = width;
    this.height = height;
    this.codecFamily = codec === "HEVC" ? "HEVC" : codec === "AV1" ? "AV1" : "H264";
    this.onErrorCb = onError;
    this.onRequestIdrCb = onRequestIdr;
    this.initDecoder();
  }

  private initDecoder() {
    if (typeof VideoDecoder === "undefined") {
      this.onErrorCb("WebCodecs VideoDecoder is not available in this WebView");
      return;
    }
    this.decoder = new VideoDecoder({
      output: (frame: VideoFrame) => {
        if (this.closed) { frame.close(); return; }
        this.decodedFrames++;
        try {
          this.presenter.present(frame);
        } catch (err) {
          this.droppedFrames++;
          this.onErrorCb(String(err));
          return;
        } finally {
          frame.close();
        }
        if (this.onFirstFrame) {
          this.onFirstFrame();
          this.onFirstFrame = undefined;
        }
        this.renderedThisWindow++;
        const now = performance.now();
        const dt = now - this.lastFpsMark;
        if (dt >= 500) {
          this.renderedFps = Math.round((this.renderedThisWindow * 1000) / dt);
          this.renderedThisWindow = 0;
          this.lastFpsMark = now;
        }
      },
      error: (err: DOMException) => {
        this.configured = false;
        this.waitingForKey = true;
        this.onErrorCb(`VideoDecoder error: ${err.message}`);
        this.onRequestIdrCb();
      },
    });
  }

  /** Receives pre-built avcC config directly from Rust (only sent when SPS/PPS changes). */
  public configureAvcc(codec: string, description: Uint8Array) {
    if (!this.decoder || this.decoder.state === "closed") return;
    try {
      this.decoder.configure({
        codec,
        description,
        codedWidth: this.width,
        codedHeight: this.height,
        hardwareAcceleration: "prefer-hardware",
        optimizeForLatency: true,
      });
      this.configured = true;
      this.waitingForKey = true;
    } catch (e) {
      this.onErrorCb(`H.264 configure failed: ${String(e)}`);
    }
  }

  /** Zero-copy fast path: receives Rust-packed AVCC H.264 or Annex-B HEVC/AV1 directly. */
  public submit(data: Uint8Array, isKey: boolean, timestampUs: number) {
    if (!this.decoder || this.decoder.state === "closed" || data.byteLength === 0) return;

    if (this.codecFamily !== "H264" && !this.configured) {
      const codecStr =
        this.codecFamily === "HEVC" ? "hev1.1.6.L153.B0" : "av01.0.08M.08";
      try {
        this.decoder.configure({
          codec: codecStr,
          codedWidth: this.width,
          codedHeight: this.height,
          hardwareAcceleration: "prefer-hardware",
          optimizeForLatency: true,
        });
        this.configured = true;
        this.waitingForKey = true;
      } catch (e) {
        this.onErrorCb(`${this.codecFamily} configure failed: ${String(e)}`);
        return;
      }
    }

    if (!this.configured) return;
    if (this.waitingForKey) {
      if (!isKey) {
        this.droppedFrames++;
        return;
      }
      this.waitingForKey = false;
    }

    if (!isKey && this.decoder.decodeQueueSize > 16) {
      this.droppedFrames++;
      this.waitingForKey = true;
      this.onRequestIdrCb();
      return;
    }

    try {
      this.decoder.decode(
        new EncodedVideoChunk({
          type: isKey ? "key" : "delta",
          timestamp: timestampUs,
          data,
        }),
      );
    } catch {
      this.waitingForKey = true;
      this.onRequestIdrCb();
    }
  }

  public get decodeQueueSize() { return this.decoder?.decodeQueueSize ?? 0; }

  public close() {
    if (this.closed) return;
    this.closed = true;
    try {
      if (this.decoder && this.decoder.state !== "closed") {
        this.decoder.close();
      }
    } catch {
      // ignore
    }
    this.decoder = null;
    this.presenter.close();
  }
}

export class BuiltinOpusPlayer {
  private ctx: AudioContext | null = null;
  private gain: GainNode | null = null;
  private decoder: AudioDecoder | null = null;
  private nextTime = 0;
  private muted = false;

  constructor(sampleRate: number, channels: number) {
    if (typeof AudioDecoder === "undefined" || typeof AudioContext === "undefined") {
      return;
    }
    try {
      this.ctx = new AudioContext({
        sampleRate: sampleRate || 48000,
        latencyHint: "interactive",
      });
      this.gain = this.ctx.createGain();
      this.gain.connect(this.ctx.destination);

      this.decoder = new AudioDecoder({
        output: (audioData: AudioData) => {
          this.playAudioData(audioData);
          audioData.close();
        },
        error: () => {
          // Swallow transient Opus packet errors cleanly
        },
      });

      this.decoder.configure({
        codec: "opus",
        sampleRate: sampleRate || 48000,
        numberOfChannels: channels || 2,
      });
    } catch {
      this.close();
    }
  }

  public resume() {
    if (this.ctx && this.ctx.state === "suspended") {
      void this.ctx.resume();
    }
  }

  public setMuted(muted: boolean) {
    this.muted = muted;
    if (this.gain && this.ctx) {
      this.gain.gain.setValueAtTime(muted ? 0 : 1, this.ctx.currentTime);
    }
  }

  public submit(opusBytes: Uint8Array, timestampUs: number) {
    if (!this.decoder || this.decoder.state !== "configured" || this.muted) return;
    if (this.decoder.decodeQueueSize > 8) return;
    try {
      this.decoder.decode(
        new EncodedAudioChunk({
          type: "key",
          timestamp: timestampUs,
          data: opusBytes,
        }),
      );
    } catch {
      // ignore malformed packet
    }
  }

  private playAudioData(data: AudioData) {
    if (!this.ctx || !this.gain || this.muted) return;
    const ch = data.numberOfChannels;
    const frames = data.numberOfFrames;
    const sr = data.sampleRate;
    const buf = this.ctx.createBuffer(ch, frames, sr);

    const isPlanar = data.format?.includes("planar") ?? false;
    if (isPlanar && data.format === "f32-planar") {
      for (let c = 0; c < ch; c++) {
        const channelArr = new Float32Array(frames);
        data.copyTo(channelArr, { planeIndex: c, format: "f32-planar" });
        buf.copyToChannel(channelArr, c);
      }
    } else {
      const interleaved = new Float32Array(frames * ch);
      try {
        data.copyTo(interleaved, { planeIndex: 0, format: "f32" });
        for (let c = 0; c < ch; c++) {
          const out = buf.getChannelData(c);
          for (let i = 0; i < frames; i++) {
            out[i] = interleaved[i * ch + c];
          }
        }
      } catch {
        return;
      }
    }

    const now = this.ctx.currentTime;
    if (this.nextTime < now || this.nextTime - now > 0.14) {
      this.nextTime = now + 0.025;
    }
    const src = this.ctx.createBufferSource();
    src.buffer = buf;
    src.connect(this.gain);
    src.start(this.nextTime);
    this.nextTime += buf.duration;
  }

  public close() {
    try {
      if (this.decoder && this.decoder.state !== "closed") {
        this.decoder.close();
      }
    } catch {
      // ignore
    }
    this.decoder = null;
    try {
      void this.ctx?.close();
    } catch {
      // ignore
    }
    this.ctx = null;
    this.gain = null;
  }
}
