# Changelog

## 2.1.2

- Windows main-window close now hides to the system tray, keeping the private Tailnet and host service online. Restore the window by clicking the tray icon; only explicit Exit stops the host.

## 2.1.1 (unpublished QA tag)

- Host Mode now automatically includes Ferry-compatible macOS Screen Sharing and Windows RDP over the private embedded Tailnet, without a separate switch. Existing system authentication is preserved.
- Restored macOS high-performance Screen Sharing audio, video and virtual displays through isolated, bidirectional UDP forwarding.
- Separate per-session Moonlight port groups allow a computer to be both a host and a client without collisions. Improved Apollo/Sunshine pairing compatibility and host lifecycle.
- Select a conservative streaming profile based on actual Tailscale path latency and jitter; keep LAN high-refresh settings, avoid disruptive automatic window renegotiation over WAN, and show control-channel RTT rather than host encode time.
- Fix false keyframe recovery on intentionally slow/static host capture, bound recovery timing, and retry once when the initial connection produces no frames. Improve keyboard focus and keycode fallback on Windows.
- Real-machine smoke testing covered Mac and Windows streaming, 5G hotspot Mac-to-Windows streaming, and iPhone Ferry connections to both hosts. WAN performance remains dependent on network latency and jitter.
- Release installers: macOS Apple Silicon DMG, Windows x64 NSIS EXE and MSI.

## 2.1.0

- Improved remote connection lifecycle, route cleanup, stream switching, and cancellation handling.
- Lower-latency media transport with bounded queues, keyframe recovery and immediate first-frame display.
- More reliable self-device and phone filtering, app selection, and device discovery.
- Reuse and hide the stream WebView on macOS to avoid a native window-destruction race; gracefully shut down the app and sidecar.
- Added persistent, bounded connection and stream diagnostics (no credentials, screen content or input events).
- Release targets: macOS Apple Silicon and Windows x64. Both platforms run Go, frontend and Rust regression tests before installers are published.

Windows runtime behavior requires real-machine acceptance testing.
