# TailStream

Cross-platform desktop app (**macOS & Windows**, built with **Tauri v2 + Rust + React**) for one-click deployment, in-app authentication/pairing, network diagnostics, and streaming management across **Tailscale + Moonlight + Apollo / Sunshine**.

## Core Features

1. **Bidirectional Win / Mac One-Click Deployment**
   - Choose device role: **Client**, **Host**, or **Dual (Host + Client)** on either Windows or macOS.
   - Choose Host engine: **Apollo** (Windows recommended — bundles **SudoVDA** virtual display so turning off physical monitors never freezes Moonlight) or **Sunshine** (Windows + optional VDD, or macOS via Homebrew `LizardByte/homebrew`).
   - Automatic Windows Host tuning: backs up & disables legacy Sunshine before installing Apollo, adds Private+Public inbound Firewall rules (`TCP 47984/47989/47990/48010`, `UDP 47998-48000/48002/48010`), and disables AC Sleep/Hibernate (`powercfg`).
2. **In-App Integrated Auth & Pairing (Zero External Web)**
   - **Tailscale In-App Login**: AuthKey silent login (`tskey-auth-...`) or embedded TailStream WebView login window.
   - **Native Apollo / Sunshine HTTPS API Console**: create/change admin password (with local `--creds` fallback), toggle Tailscale remote API access, view & unpair clients, browse host apps, restart host — all natively inside TailStream without browser self-signed TLS warnings.
   - **Zero-Browser One-Click Auto-Pair**: generates a 4-digit PIN, launches `Moonlight --pin <PIN> pair <host>`, and submits the PIN to the host `/api/pin` endpoint automatically.
3. **Full-Stack Diagnostics & Rescue Kit**
   - Detects **Ferry built-in tsnet vs official Tailscale** conflicts on macOS.
   - Detects **Proxy TUN (`198.18.x` / `64/2`)** route hijacking and provides 1-click copyable Clash/Mihomo/Surge coexistence rules.
   - Hop-by-hop `tailscale ping` (**Direct P2P** vs **DERP Relay**) and concurrent TCP port probing (`47984`, `47989`, `47990`, `48010`).
   - 1-click **Force-Kill Frozen Moonlight**, Host service restart, and macOS/Windows permission & headless display guides.
4. **Multi-Host Manager & Bilingual UI (中文 / English)**
   - Auto-discovers Tailscale tailnet peers, saves per-host resolution/FPS/bitrate/codec presets (including MacBook Pro 16:10 `2560×1600@120Hz`), queries paired host apps via `Moonlight list`, and launches streams in 1 click.

## Local Development & Packaging

```bash
# Install dependencies
npm install

# Run Rust backend tests & frontend TypeScript check
npm run build
cd src-tauri && cargo test

# Start desktop dev mode
npm run tauri dev

# Build native installer (.app / .dmg on macOS; .exe / .msi on Windows)
npm run tauri build
```

Push a `v*` tag to GitHub (or trigger **Release (macOS & Windows)** in GitHub Actions) to produce both macOS (`aarch64` + `x86_64` `.dmg`) and Windows (`x64` `.exe` / `.msi`) installers automatically.
