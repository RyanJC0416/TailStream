# TailStream v2.1 — All-in-One Remote Desktop & Streaming App

An all-in-one cross-platform remote desktop & game streaming desktop app (**macOS Apple Silicon & Windows x64**) inspired by **UU远程 / ToDesk / Ferry**, powered natively under the hood by **Tailscale (`tsnet`) + Moonlight (`moonlight-common-rust` + WebCodecs) + Apollo / Sunshine**.

## What's Built-In (Zero External Tailscale / Moonlight / Browser Required)

1. **Built-in Tailscale Mesh (`tsnet-core`)**:
   - Bundled Go `tsnet` engine runs silently inside TailStream with zero OS VPN / proxy TUN conflicts.
   - Sign in natively inside TailStream (embedded WebView or `tskey-auth-...` AuthKey).
   - Automatic userspace TCP/UDP tunneling on Client & built-in Host Bridge on Host.
2. **Built-in Moonlight Protocol Client & WebCodecs Player**:
   - Pure-Rust `moonlight-common` (`tokio` + `rustcrypto`) handles native RSA certificate pairing, app + cover-art fetching, RTSP/ENet/RTP media streaming, and full mouse/keyboard input.
   - Renders remote desktop directly inside TailStream via hardware-accelerated **WebCodecs (`VideoDecoder` H.264 `avcC` / HEVC + `AudioDecoder` Opus)** with a floating UU/ToDesk-style HUD (`Desktop Absolute` vs `Game Relative Pointer Lock`, `⌘→Ctrl` toggle, live FPS/Mbps/ms stats, fullscreen, keyframe refresh).
3. **Ferry-Style Device Wall & Host Mode**:
   - Opens straight to **My Devices**: click **Pair** (zero-browser auto-pair or 4-digit PIN modal) → click **Connect Desktop** → full-window remote control.
   - **Host Mode** hero switch turns any Windows or macOS machine into a controllable host: bridges ports onto built-in `tsnet`, deploys **Apollo (with SudoVDA virtual display for monitor-off streaming)** or **Sunshine**, configures Windows Firewall & AC power, and approves incoming 4-digit PINs natively in-app.
4. **Network Doctor & Rescue Kit**:
   - Direct P2P vs DERP latency ping, TCP port probe, proxy TUN bypass rules (Clash/Mihomo/Surge), headless monitor-off display topology guide, and service restart tools.

## Local Build

```bash
# 1. Build built-in tsnet sidecar (example: macOS Apple Silicon)
cd tsnet-core
CGO_ENABLED=0 GOOS=darwin GOARCH=arm64 go build -ldflags="-s -w" -o ../src-tauri/binaries/tailstream-tsnet-aarch64-apple-darwin .
cd ..

# 2. Frontend check + Rust tests + native installer
npm install
npm run build
cd src-tauri && cargo test && cd ..
npm run tauri build
```
