// Built-in WebCodecs H.264/HEVC Video + Opus Audio Decoder for TailStream
// Works natively in both macOS WKWebView (VideoToolbox) and Windows WebView2 (Chromium DXVA/D3D11).

export interface StreamStats {
  fps: number;
  kbps: number;
  hostLatencyMs: number;
  codec: string;
  uptimeSec: number;
  decodedFrames: number;
  droppedFrames: number;
}

function splitAnnexBNalus(data: Uint8Array): Uint8Array[] {
  const nalus: Uint8Array[] = [];
  const len = data.length;
  let i = 0;
  let start = -1;

  while (i < len) {
    let scLen = 0;
    if (i + 3 < len && data[i] === 0 && data[i + 1] === 0 && data[i + 2] === 0 && data[i + 3] === 1) {
      scLen = 4;
    } else if (i + 2 < len && data[i] === 0 && data[i + 1] === 0 && data[i + 2] === 1) {
      scLen = 3;
    }
    if (scLen > 0) {
      if (start >= 0 && i > start) {
        nalus.push(data.subarray(start, i));
      }
      i += scLen;
      start = i;
    } else {
      i++;
    }
  }
  if (start >= 0 && start < len) {
    nalus.push(data.subarray(start, len));
  }
  return nalus;
}

function buildAvcC(sps: Uint8Array, pps: Uint8Array): { codec: string; description: Uint8Array } {
  const profile = sps[1] ?? 0x64;
  const compat = sps[2] ?? 0x00;
  const level = sps[3] ?? 0x33;
  const hex = (b: number) => b.toString(16).padStart(2, "0");
  const codec = `avc1.${hex(profile)}${hex(compat)}${hex(level)}`;

  const desc = new Uint8Array(11 + sps.length + pps.length);
  let off = 0;
  desc[off++] = 1; // configurationVersion
  desc[off++] = profile;
  desc[off++] = compat;
  desc[off++] = level;
  desc[off++] = 0xff; // 4-byte lengthSizeMinusOne
  desc[off++] = 0xe1; // numOfSPS = 1
  desc[off++] = (sps.length >> 8) & 0xff;
  desc[off++] = sps.length & 0xff;
  desc.set(sps, off);
  off += sps.length;
  desc[off++] = 1; // numOfPPS = 1
  desc[off++] = (pps.length >> 8) & 0xff;
  desc[off++] = pps.length & 0xff;
  desc.set(pps, off);

  return { codec, description: desc };
}

function nalusToAvccPayload(nalus: Uint8Array[]): Uint8Array {
  let total = 0;
  for (const n of nalus) total += 4 + n.length;
  const out = new Uint8Array(total);
  const view = new DataView(out.buffer);
  let off = 0;
  for (const n of nalus) {
    view.setUint32(off, n.length, false);
    off += 4;
    out.set(n, off);
    off += n.length;
  }
  return out;
}

export class BuiltinVideoDecoder {
  private canvas: HTMLCanvasElement;
  private ctx: CanvasRenderingContext2D | null;
  private decoder: VideoDecoder | null = null;
  private codecFamily: "H264" | "HEVC" | "AV1";
  private configured = false;
  private waitingForKey = true;
  private lastSps: Uint8Array | null = null;
  private lastPps: Uint8Array | null = null;
  private width: number;
  private height: number;
  public decodedFrames = 0;
  public droppedFrames = 0;
  private onErrorCb: (msg: string) => void;
  private onRequestIdrCb: () => void;

  constructor(
    canvas: HTMLCanvasElement,
    width: number,
    height: number,
    codec: string,
    onError: (msg: string) => void,
    onRequestIdr: () => void,
  ) {
    this.canvas = canvas;
    this.ctx = canvas.getContext("2d", { alpha: false, desynchronized: true });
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
        this.decodedFrames++;
        if (this.canvas.width !== frame.displayWidth || this.canvas.height !== frame.displayHeight) {
          this.canvas.width = frame.displayWidth;
          this.canvas.height = frame.displayHeight;
        }
        this.ctx?.drawImage(frame, 0, 0);
        frame.close();
      },
      error: (err: DOMException) => {
        this.configured = false;
        this.waitingForKey = true;
        this.onErrorCb(`VideoDecoder error: ${err.message}`);
        this.onRequestIdrCb();
      },
    });
  }

  public submit(data: Uint8Array, isKey: boolean, timestampUs: number) {
    if (!this.decoder || this.decoder.state === "closed") return;

    if (this.codecFamily === "H264") {
      const nalus = splitAnnexBNalus(data);
      const sliceNalus: Uint8Array[] = [];
      let spsUpdated = false;

      for (const n of nalus) {
        if (n.length === 0) continue;
        const nalType = n[0] & 0x1f;
        if (nalType === 7) {
          this.lastSps = new Uint8Array(n);
          spsUpdated = true;
        } else if (nalType === 8) {
          this.lastPps = new Uint8Array(n);
          spsUpdated = true;
        } else if (nalType !== 9) {
          sliceNalus.push(n);
        }
      }

      if ((!this.configured || spsUpdated) && this.lastSps && this.lastPps) {
        const { codec, description } = buildAvcC(this.lastSps, this.lastPps);
        try {
          this.decoder.configure({
            codec,
            description,
            codedWidth: this.width,
            codedHeight: this.height,
            optimizeForLatency: true,
          });
          this.configured = true;
          this.waitingForKey = true;
        } catch (e) {
          this.onErrorCb(`H.264 configure failed: ${String(e)}`);
          return;
        }
      }

      if (!this.configured || sliceNalus.length === 0) return;
      if (this.waitingForKey) {
        if (!isKey) {
          this.droppedFrames++;
          return;
        }
        this.waitingForKey = false;
      }

      // Drop non-key frames if decoder queue backs up to keep latency razor-low
      if (!isKey && this.decoder.decodeQueueSize > 3) {
        this.droppedFrames++;
        return;
      }

      const payload = nalusToAvccPayload(sliceNalus);
      try {
        this.decoder.decode(
          new EncodedVideoChunk({
            type: isKey ? "key" : "delta",
            timestamp: timestampUs,
            data: payload,
          }),
        );
      } catch {
        this.waitingForKey = true;
        this.onRequestIdrCb();
      }
      return;
    }

    // HEVC / AV1 in-band Annex-B / OBU direct decode path
    if (!this.configured) {
      const codecStr =
        this.codecFamily === "HEVC" ? "hev1.1.6.L153.B0" : "av01.0.08M.08";
      try {
        this.decoder.configure({
          codec: codecStr,
          codedWidth: this.width,
          codedHeight: this.height,
          optimizeForLatency: true,
        });
        this.configured = true;
        this.waitingForKey = true;
      } catch (e) {
        this.onErrorCb(`${this.codecFamily} configure failed: ${String(e)}`);
        return;
      }
    }

    if (this.waitingForKey) {
      if (!isKey) {
        this.droppedFrames++;
        return;
      }
      this.waitingForKey = false;
    }
    if (!isKey && this.decoder.decodeQueueSize > 3) {
      this.droppedFrames++;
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

  public close() {
    try {
      if (this.decoder && this.decoder.state !== "closed") {
        this.decoder.close();
      }
    } catch {
      // ignore
    }
    this.decoder = null;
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
