# Changelog

## 2.1.0

- Improved remote connection lifecycle, route cleanup, stream switching, and cancellation handling.
- Lower-latency media transport with bounded queues, keyframe recovery and immediate first-frame display.
- More reliable self-device and phone filtering, app selection, and device discovery.
- Reuse and hide the stream WebView on macOS to avoid a native window-destruction race; gracefully shut down the app and sidecar.
- Added persistent, bounded connection and stream diagnostics (no credentials, screen content or input events).
- Release targets: macOS Apple Silicon and Windows x64. Both platforms run Go, frontend and Rust regression tests before installers are published.

Windows runtime behavior requires real-machine acceptance testing.
