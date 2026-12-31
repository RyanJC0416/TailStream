use crate::models::{PingHop, PingResult, PortProbeResult, PortStatus};
use crate::utils::{find_tailscale_bin, run_cmd, validate_host_target};
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio::net::{lookup_host, TcpStream};

pub fn parse_latency_ms(token: &str) -> Option<f64> {
    let t = token.trim().trim_end_matches(|c: char| c == ',' || c == '.');
    if let Some(v) = t.strip_suffix("ms") {
        return v.parse::<f64>().ok();
    }
    if let Some(v) = t.strip_suffix("µs").or_else(|| t.strip_suffix("us")) {
        return v.parse::<f64>().ok().map(|u| u / 1000.0);
    }
    if let Some(v) = t.strip_suffix('s') {
        return v.parse::<f64>().ok().map(|s| s * 1000.0);
    }
    None
}

pub fn parse_tailscale_ping_output(target: &str, raw: &str) -> PingResult {
    let mut hops = Vec::new();
    let mut direct_seen = false;
    let mut latencies = Vec::new();

    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("pong from") {
            let mut mode = "direct".to_string();
            let mut via = String::new();
            let mut latency_ms = None;

            if let Some(via_idx) = line.find("via ") {
                let after_via = &line[via_idx + 4..];
                if let Some(in_idx) = after_via.find(" in ") {
                    via = after_via[..in_idx].trim().to_string();
                    latency_ms = parse_latency_ms(&after_via[in_idx + 4..]);
                } else {
                    via = after_via.trim().to_string();
                }
            }

            if via.starts_with("DERP(") || via.contains("DERP") {
                mode = "derp".to_string();
            } else if !via.is_empty() {
                direct_seen = true;
            }

            if let Some(ms) = latency_ms {
                latencies.push(ms);
            }

            hops.push(PingHop {
                line: line.to_string(),
                mode,
                via,
                latency_ms,
            });
        } else if line.to_ascii_lowercase().contains("timed out")
            || line.to_ascii_lowercase().contains("error")
            || line.to_ascii_lowercase().contains("stopped")
        {
            hops.push(PingHop {
                line: line.to_string(),
                mode: "error".to_string(),
                via: String::new(),
                latency_ms: None,
            });
        }
    }

    let ok = hops.iter().any(|h| h.mode == "direct" || h.mode == "derp");
    let avg_latency_ms = if latencies.is_empty() {
        None
    } else {
        Some((latencies.iter().sum::<f64>() / latencies.len() as f64 * 100.0).round() / 100.0)
    };

    let summary = if direct_seen {
        format!(
            "Direct P2P ({})",
            avg_latency_ms
                .map(|v| format!("{:.1} ms", v))
                .unwrap_or_else(|| "ok".to_string())
        )
    } else if ok {
        let relay = hops
            .iter()
            .find(|h| h.mode == "derp")
            .map(|h| h.via.clone())
            .unwrap_or_else(|| "DERP".to_string());
        format!(
            "Relayed via {} ({})",
            relay,
            avg_latency_ms
                .map(|v| format!("{:.1} ms", v))
                .unwrap_or_else(|| "ok".to_string())
        )
    } else {
        "Unreachable or Tailscale stopped".to_string()
    };

    PingResult {
        target: target.to_string(),
        ok,
        is_direct: direct_seen,
        summary,
        avg_latency_ms,
        hops,
        raw_output: raw.trim().to_string(),
    }
}

pub async fn tailscale_ping(target: &str, count: u32) -> Result<PingResult, String> {
    let target = validate_host_target(target)?;
    let bin = find_tailscale_bin()
        .ok_or_else(|| "Official Tailscale CLI not found on this machine".to_string())?;
    let count_str = count.clamp(1, 10).to_string();

    let out = run_cmd(&bin, &["ping", "-c", &count_str, &target], 20).await?;
    let combined = out.combined();
    Ok(parse_tailscale_ping_output(&target, &combined))
}

async fn probe_single_port(target: String, port: u16, label: &'static str) -> PortStatus {
    let addr_str = format!("{}:{}", target, port);
    let start = Instant::now();
    let resolved: Option<SocketAddr> = match lookup_host(&addr_str).await {
        Ok(mut iter) => iter.next(),
        Err(_) => None,
    };

    if let Some(addr) = resolved {
        match tokio::time::timeout(Duration::from_millis(2200), TcpStream::connect(addr)).await {
            Ok(Ok(_stream)) => {
                return PortStatus {
                    port,
                    label: label.to_string(),
                    open: true,
                    latency_ms: Some(start.elapsed().as_millis() as u64),
                };
            }
            _ => {}
        }
    }

    PortStatus {
        port,
        label: label.to_string(),
        open: false,
        latency_ms: None,
    }
}

pub async fn probe_streaming_ports_offset(target: &str, offset: u16) -> Result<PortProbeResult, String> {
    let target = validate_host_target(target)?;
    let specs: [(u16, &'static str); 4] = [
        (47984, "HTTPS Control"),
        (47989, "HTTP Discovery"),
        (47990, "Apollo/Sunshine Web UI"),
        (48010, "RTSP Handshake"),
    ];

    if specs.iter().any(|(port, _)| port.checked_add(offset).is_none()) { return Err("Tunnel port overflow".into()); }
    let mut handles = Vec::with_capacity(specs.len());
    for (port, label) in specs {
        let t = target.clone();
        handles.push(tokio::spawn(async move {
            let mut status = probe_single_port(t, port + offset, label).await;
            status.port = port;
            status
        }));
    }

    let mut ports = Vec::with_capacity(specs.len());
    for h in handles {
        if let Ok(status) = h.await {
            ports.push(status);
        }
    }
    let reachable_count = ports.iter().filter(|p| p.open).count();

    Ok(PortProbeResult {
        target,
        ports,
        reachable_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_direct_and_derp_tailscale_ping() {
        let direct_sample = "\
pong from win-pc (100.101.2.3) via DERP(hkg) in 38ms
pong from win-pc (100.101.2.3) via 192.168.20.88:41641 in 2.4ms
pong from win-pc (100.101.2.3) via 192.168.20.88:41641 in 800µs
";
        let res = parse_tailscale_ping_output("100.101.2.3", direct_sample);
        assert!(res.ok);
        assert!(res.is_direct);
        assert_eq!(res.hops.len(), 3);
        assert_eq!(res.hops[0].mode, "derp");
        assert_eq!(res.hops[1].mode, "direct");
        assert_eq!(res.hops[2].latency_ms, Some(0.8));

        let derp_only = "pong from win-pc (100.101.2.3) via DERP(tok) in 64ms\n";
        let res2 = parse_tailscale_ping_output("100.101.2.3", derp_only);
        assert!(res2.ok);
        assert!(!res2.is_direct);
        assert!(res2.summary.contains("DERP(tok)"));

        let stopped = "Tailscale is stopped.\n";
        let res3 = parse_tailscale_ping_output("100.101.2.3", stopped);
        assert!(!res3.ok);
        assert!(!res3.is_direct);
    }
}
