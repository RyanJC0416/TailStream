Upstream: https://github.com/MrCreativ3001/moonlight-common-rust/tree/fd36743f0bf056366c975a81da7d44276ad5d98a/crates/tokio

GPL-3.0-or-later, original license included. TailStream patch: optional transport-only loopback port offset for simultaneous local host and built-in tsnet client. Protocol port values remain unchanged.

The upstream UDP driver test uses the concrete loopback address instead of the wildcard bind address, which is not a valid destination on macOS.
