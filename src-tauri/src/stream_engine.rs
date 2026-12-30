use crate::host_api::submit_host_pin;
use crate::models::ActionResult;
use crate::tsnet_manager::TsnetManager;
use crate::utils::validate_host_target;
use base64::Engine as _;
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use moonlight_common::{
    crypto::{rustcrypto, Certificate, PrivateKey},
    proto::stream::{
        audio::stream::AudioStreamEvent,
        control::{input_batcher::ClientInputEvent, stream::ControlStreamEvent},
        video::stream::VideoStreamEvent,
    },
    tokio::{MoonlightClient, MoonlightStreamEvent},
    types::{
        app::AppId,
        audio::AudioConfig,
        connection::{EncryptionFlags, MoonlightStreamSettings, StreamingConfig},
        control::{
            packet::ControlPacket, ActiveGamepads, KeyAction, KeyCode, KeyFlags, KeyModifiers,
            MouseButton, MouseButtonAction,
        },
        http::{pair::PairPin, DEFAULT_HTTP_PORT},
        video::{ColorRange, ColorSpace, FrameType, VideoCapabilities, VideoFormat, VideoFormats},
    },
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use tokio::net::TcpListener;
use tokio::sync::{oneshot, Mutex};
use tokio_tungstenite::tungstenite::Message;

const WS_MSG_VIDEO: u8 = 0x01;
const WS_MSG_AUDIO: u8 = 0x02;
const WS_MSG_STATS: u8 = 0x03;

const WS_IN_MOUSE_ABS: u8 = 0x10;
const WS_IN_MOUSE_REL: u8 = 0x11;
const WS_IN_MOUSE_BTN: u8 = 0x12;
const WS_IN_SCROLL_V: u8 = 0x13;
const WS_IN_SCROLL_H: u8 = 0x14;
const WS_IN_KEY: u8 = 0x15;
const WS_IN_REQ_IDR: u8 = 0x16;
const WS_IN_DISCONNECT: u8 = 0x17;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredIdentity {
    unique_id: String,
    client_cert_b64: String,
    client_key_b64: String,
    server_cert_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinAppEntry {
    pub id: u32,
    pub title: String,
    pub is_hdr_supported: bool,
    pub cover_data_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinStreamStartRequest {
    pub target_ip: String,
    pub app_id: u32,
    pub app_title: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub codec: String,
    pub use_tsnet: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinStreamSession {
    pub ws_url: String,
    pub target_ip: String,
    pub app_title: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub codec: String,
    pub audio_sample_rate: u32,
    pub audio_channels: u32,
    pub routed_via_tsnet: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinPairResult {
    pub ok: bool,
    pub pin: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PairPinEvent {
    target_ip: String,
    pin: String,
}

struct ActiveStreamHandle {
    stop_tx: Option<oneshot::Sender<()>>,
}

pub struct StreamEngine {
    active: Mutex<Option<ActiveStreamHandle>>,
}

impl StreamEngine {
    pub fn new() -> Self {
        Self {
            active: Mutex::new(None),
        }
    }

    pub async fn stop_active(&self) {
        let mut guard = self.active.lock().await;
        if let Some(mut handle) = guard.take() {
            if let Some(tx) = handle.stop_tx.take() {
                let _ = tx.send(());
            }
        }
    }
}

fn safe_host_key(target: &str) -> String {
    target
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn identity_file_path(app: &AppHandle, target_ip: &str) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed resolving app data dir: {}", e))?
        .join("identities");
    fs::create_dir_all(&dir).map_err(|e| format!("Failed creating identities dir: {}", e))?;
    Ok(dir.join(format!("{}.json", safe_host_key(target_ip))))
}

pub fn is_host_paired(app: &AppHandle, target_ip: &str) -> bool {
    identity_file_path(app, target_ip)
        .map(|p| p.is_file())
        .unwrap_or(false)
}

pub fn list_paired_host_keys(app: &AppHandle) -> Vec<String> {
    let Ok(dir) = app.path().app_data_dir().map(|d| d.join("identities")) else {
        return Vec::new();
    };
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            name.strip_suffix(".json").map(|s| s.to_string())
        })
        .collect()
}

pub fn unpair_local_host(app: &AppHandle, target_ip: &str) -> Result<ActionResult, String> {
    let path = identity_file_path(app, target_ip)?;
    if path.is_file() {
        fs::remove_file(&path).map_err(|e| format!("Failed deleting identity: {}", e))?;
    }
    Ok(ActionResult {
        ok: true,
        message: format!("Cleared local pairing certificate for {}", target_ip),
        output: None,
    })
}

fn load_identity(
    app: &AppHandle,
    target_ip: &str,
) -> Option<(String, Certificate, PrivateKey, Certificate)> {
    let path = identity_file_path(app, target_ip).ok()?;
    let raw = fs::read_to_string(path).ok()?;
    let stored: StoredIdentity = serde_json::from_str(&raw).ok()?;
    let b64 = base64::engine::general_purpose::STANDARD;
    let client_cert = Certificate {
        der: Bytes::from(b64.decode(stored.client_cert_b64).ok()?),
    };
    let client_key = PrivateKey {
        der: Bytes::from(b64.decode(stored.client_key_b64).ok()?),
    };
    let server_cert = Certificate {
        der: Bytes::from(b64.decode(stored.server_cert_b64).ok()?),
    };
    Some((stored.unique_id, client_cert, client_key, server_cert))
}

fn save_identity(
    app: &AppHandle,
    target_ip: &str,
    unique_id: &str,
    client_cert: &Certificate,
    client_key: &PrivateKey,
    server_cert: &Certificate,
) -> Result<(), String> {
    let path = identity_file_path(app, target_ip)?;
    let b64 = base64::engine::general_purpose::STANDARD;
    let stored = StoredIdentity {
        unique_id: unique_id.to_string(),
        client_cert_b64: b64.encode(&client_cert.der),
        client_key_b64: b64.encode(&client_key.der),
        server_cert_b64: b64.encode(&server_cert.der),
    };
    let json = serde_json::to_string_pretty(&stored)
        .map_err(|e| format!("Failed serializing identity: {}", e))?;
    fs::write(path, json).map_err(|e| format!("Failed saving identity: {}", e))
}

/// Decides whether to route through the built-in `tsnet` loopback tunnel or connect directly.
async fn resolve_connect_address(
    app: &AppHandle,
    tsnet: &TsnetManager,
    target_ip: &str,
    prefer_tsnet: bool,
) -> Result<(String, bool), String> {
    let target = validate_host_target(target_ip)?;
    let is_tailnet_ip = target.starts_with("100.");
    if prefer_tsnet && is_tailnet_ip {
        let st = tsnet.status(app).await;
        if st.backend_state == "Running" {
            let tunnel = tsnet.open_tunnel(app, &target).await?;
            if tunnel.ok {
                return Ok((tunnel.local_ip, true));
            }
        }
    }
    Ok((target, false))
}

fn generate_pin_digits() -> ([u8; 4], String) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() ^ (d.as_secs() as u32))
        .unwrap_or(4829);
    let n = 1000 + (nanos % 9000);
    let d0 = ((n / 1000) % 10) as u8;
    let d1 = ((n / 100) % 10) as u8;
    let d2 = ((n / 10) % 10) as u8;
    let d3 = (n % 10) as u8;
    ([d0, d1, d2, d3], format!("{}{}{}{}", d0, d1, d2, d3))
}

fn generate_unique_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0x0123_4567_89ab_cdef);
    format!("{:016x}", (nanos as u64) | 0x0100_0000_0000_0001)
}

pub async fn pair_host_builtin(
    app: AppHandle,
    tsnet: &TsnetManager,
    target_ip: String,
    use_tsnet: bool,
    auto_api_creds: Option<(u16, String, String, String)>,
) -> Result<BuiltinPairResult, String> {
    let target = validate_host_target(&target_ip)?;
    let (connect_addr, via_tsnet) = resolve_connect_address(&app, tsnet, &target, use_tsnet).await?;

    let unique_id = generate_unique_id();
    let mut client = MoonlightClient::new(
        connect_addr.clone(),
        DEFAULT_HTTP_PORT,
        Some(unique_id.clone()),
        #[allow(deprecated)]
        &rustcrypto::CRYPTO_PROVIDER,
    )
    .map_err(|e| format!("Failed creating Moonlight client: {:?}", e))?;

    #[allow(deprecated)]
    let (cert, key) = rustcrypto::CRYPTO_PROVIDER
        .certificate_provider
        .generate_new_client_certificate()
        .map_err(|e| format!("Failed generating client certificate: {:?}", e))?;

    let ([d0, d1, d2, d3], pin_str) = generate_pin_digits();
    let pair_pin = PairPin::new(d0, d1, d2, d3)
        .ok_or_else(|| "Invalid generated PIN digits".to_string())?;

    // Notify UI immediately with the 4-digit PIN (for manual pairing modal display)
    let _ = app.emit(
        "pair-pin",
        PairPinEvent {
            target_ip: target.clone(),
            pin: pin_str.clone(),
        },
    );

    let device_name = auto_api_creds
        .as_ref()
        .map(|(_, _, _, n)| n.clone())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "TailStream".to_string());

    // If admin credentials are provided, automatically submit the PIN to Apollo/Sunshine HTTPS API!
    let api_task = auto_api_creds.map(|(api_port, user, pass, cname)| {
        let api_target = connect_addr.clone();
        let pin_for_api = pin_str.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(900)).await;
            let res = submit_host_pin(
                api_target.clone(),
                api_port,
                user.clone(),
                pass.clone(),
                pin_for_api.clone(),
                cname.clone(),
            )
            .await;
            if res.is_err() {
                tokio::time::sleep(Duration::from_millis(1200)).await;
                submit_host_pin(api_target, api_port, user, pass, pin_for_api, cname).await
            } else {
                res
            }
        })
    });

    let pair_res = tokio::time::timeout(
        Duration::from_secs(60),
        client.pair(cert.clone(), key.clone(), device_name, pair_pin),
    )
    .await;

    if let Some(handle) = api_task {
        let _ = handle.await;
    }

    match pair_res {
        Ok(Ok(())) => {
            let (_, _, server_cert) = client
                .identity()
                .ok_or_else(|| "Pairing succeeded but identity missing".to_string())?;
            save_identity(&app, &target, &unique_id, &cert, &key, &server_cert)?;
            Ok(BuiltinPairResult {
                ok: true,
                pin: pin_str,
                message: format!(
                    "Paired natively with {} ({})",
                    target,
                    if via_tsnet { "via built-in tsnet" } else { "direct" }
                ),
            })
        }
        Ok(Err(e)) => Err(format!("Native pairing failed: {:?}", e)),
        Err(_) => Err("Pairing timed out after 60s (PIN not confirmed on host)".to_string()),
    }
}

pub async fn list_apps_builtin(
    app: &AppHandle,
    tsnet: &TsnetManager,
    target_ip: &str,
    use_tsnet: bool,
) -> Result<Vec<BuiltinAppEntry>, String> {
    let target = validate_host_target(target_ip)?;
    let (unique_id, cert, key, server_cert) = load_identity(app, &target)
        .ok_or_else(|| "This host is not paired with TailStream yet".to_string())?;

    let (connect_addr, _) = resolve_connect_address(app, tsnet, &target, use_tsnet).await?;
    let mut client = MoonlightClient::new(
        connect_addr,
        DEFAULT_HTTP_PORT,
        Some(unique_id),
        #[allow(deprecated)]
        &rustcrypto::CRYPTO_PROVIDER,
    )
    .map_err(|e| format!("Failed creating Moonlight client: {:?}", e))?;
    client
        .set_identity(cert, key, server_cert)
        .map_err(|e| format!("Failed setting client identity: {:?}", e))?;

    let apps = tokio::time::timeout(Duration::from_secs(12), client.app_list())
        .await
        .map_err(|_| "Timed out fetching host app list".to_string())?
        .map_err(|e| format!("Failed fetching app list: {:?}", e))?;

    let b64 = base64::engine::general_purpose::STANDARD;
    let mut entries = Vec::with_capacity(apps.len());
    for a in apps {
        let cover_data_url = match tokio::time::timeout(
            Duration::from_secs(3),
            client.request_app_image(a.id),
        )
        .await
        {
            Ok(Ok(bytes)) if !bytes.is_empty() => {
                Some(format!("data:image/png;base64,{}", b64.encode(&bytes)))
            }
            _ => None,
        };
        entries.push(BuiltinAppEntry {
            id: a.id.0,
            title: a.title,
            is_hdr_supported: a.is_hdr_supported,
            cover_data_url,
        });
    }
    Ok(entries)
}

pub async fn start_builtin_stream(
    app: AppHandle,
    tsnet: &TsnetManager,
    engine: &StreamEngine,
    req: BuiltinStreamStartRequest,
) -> Result<BuiltinStreamSession, String> {
    engine.stop_active().await;

    let target = validate_host_target(&req.target_ip)?;
    let (unique_id, cert, key, server_cert) = load_identity(&app, &target)
        .ok_or_else(|| "Host is not paired yet. Pair inside TailStream first.".to_string())?;

    let (connect_addr, via_tsnet) =
        resolve_connect_address(&app, tsnet, &target, req.use_tsnet).await?;

    let mut client = MoonlightClient::new(
        connect_addr,
        DEFAULT_HTTP_PORT,
        Some(unique_id),
        #[allow(deprecated)]
        &rustcrypto::CRYPTO_PROVIDER,
    )
    .map_err(|e| format!("Failed creating Moonlight client: {:?}", e))?;
    client
        .set_identity(cert, key, server_cert)
        .map_err(|e| format!("Failed setting identity: {:?}", e))?;

    let want_hevc = req.codec.eq_ignore_ascii_case("HEVC") || req.codec.eq_ignore_ascii_case("H265");
    let formats = if want_hevc {
        VideoFormats::H265 | VideoFormats::H264
    } else {
        VideoFormats::H264
    };

    let width = req.width.clamp(640, 3840);
    let height = req.height.clamp(480, 2160);
    let fps = req.fps.clamp(30, 144);
    let bitrate = req.bitrate_kbps.clamp(2000, 150_000);

    let mut settings = MoonlightStreamSettings {
        width,
        height,
        fps,
        fps_x100: fps * 100,
        bitrate,
        packet_size: 1024,
        encryption_flags: EncryptionFlags::all(),
        streaming_remotely: StreamingConfig::Auto,
        sops: true,
        hdr: false,
        supported_video_formats: formats,
        color_space: ColorSpace::Rec709,
        color_range: ColorRange::Limited,
        local_audio_play_mode: false,
        audio_config: AudioConfig::STEREO,
        gamepads_attached: ActiveGamepads::empty(),
        gamepads_persist_after_disconnect: false,
        enable_mic: false,
    };

    let info = tokio::time::timeout(Duration::from_secs(10), client.server_info())
        .await
        .map_err(|_| "Timed out querying host server info".to_string())?
        .map_err(|e| format!("Failed querying host server info: {:?}", e))?;

    settings
        .adjust_for_server(
            info.app_version,
            &info.gfe_version,
            info.server_codec_mode_support,
        )
        .map_err(|e| format!("Host rejected stream settings: {:?}", e))?;

    let mut stream = tokio::time::timeout(
        Duration::from_secs(20),
        client.start_stream(settings, VideoCapabilities::default(), AppId(req.app_id)),
    )
    .await
    .map_err(|_| "Timed out starting stream handshake (check host firewall / UDP ports)".to_string())?
    .map_err(|e| format!("Failed starting stream: {:?}", e))?;

    let video_setup = stream.video_setup();
    let audio_setup = stream.audio_setup();
    let codec_str = match video_setup.format {
        VideoFormat::H265
        | VideoFormat::H265Main10
        | VideoFormat::H265Rext8_444
        | VideoFormat::H265Rext10_444 => "HEVC".to_string(),
        VideoFormat::Av1Main8
        | VideoFormat::Av1Main10
        | VideoFormat::Av1High8_444
        | VideoFormat::Av1High10_444 => "AV1".to_string(),
        _ => "H264".to_string(),
    };

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("Failed binding local stream WebSocket: {}", e))?;
    let ws_port = listener
        .local_addr()
        .map_err(|e| format!("Failed reading WS local addr: {}", e))?
        .port();
    let ws_url = format!("ws://127.0.0.1:{}", ws_port);

    let (stop_tx, mut stop_rx) = oneshot::channel::<()>();
    {
        let mut guard = engine.active.lock().await;
        *guard = Some(ActiveStreamHandle {
            stop_tx: Some(stop_tx),
        });
    }

    let codec_for_stats = codec_str.clone();
    tokio::spawn(async move {
        // Accept single WebView viewer connection (wait up to 15s)
        let accept_res = tokio::time::timeout(Duration::from_secs(15), listener.accept()).await;
        let Ok(Ok((tcp, _))) = accept_res else {
            let _ = stream.disconnect();
            return;
        };
        let _ = tcp.set_nodelay(true);
        let Ok(ws_stream) = tokio_tungstenite::accept_async(tcp).await else {
            let _ = stream.disconnect();
            return;
        };

        let (mut ws_sink, mut ws_rx) = ws_stream.split();
        let mut stats_tick = tokio::time::interval(Duration::from_secs(1));
        let mut frame_count_sec: u32 = 0;
        let mut bytes_sec: u64 = 0;
        let mut last_host_latency_ms: f64 = 0.0;
        let start_instant = Instant::now();

        loop {
            if !stream.is_alive() {
                break;
            }
            tokio::select! {
                _ = &mut stop_rx => {
                    let _ = stream.disconnect();
                    break;
                }
                _ = stats_tick.tick() => {
                    let kbps = (bytes_sec * 8) / 1000;
                    let stats = json!({
                        "fps": frame_count_sec,
                        "kbps": kbps,
                        "hostLatencyMs": (last_host_latency_ms * 10.0).round() / 10.0,
                        "codec": codec_for_stats,
                        "uptimeSec": start_instant.elapsed().as_secs(),
                    }).to_string();
                    let mut pkt = Vec::with_capacity(1 + stats.len());
                    pkt.push(WS_MSG_STATS);
                    pkt.extend_from_slice(stats.as_bytes());
                    if ws_sink.send(Message::Binary(pkt.into())).await.is_err() {
                        let _ = stream.disconnect();
                        break;
                    }
                    frame_count_sec = 0;
                    bytes_sec = 0;
                }
                ws_msg = ws_rx.next() => {
                    match ws_msg {
                        Some(Ok(Message::Binary(data))) => {
                            if handle_ws_input_packet(&mut stream, &data) {
                                let _ = stream.disconnect();
                                break;
                            }
                        }
                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => {
                            let _ = stream.disconnect();
                            break;
                        }
                        _ => {}
                    }
                }
                ev = stream.drive() => {
                    let Ok(event) = ev else {
                        break;
                    };
                    match event {
                        MoonlightStreamEvent::Video(VideoStreamEvent::OnFrame(frame)) => {
                            frame_count_sec += 1;
                            if let Some(hl) = frame.metadata.host_processing_latency {
                                last_host_latency_ms = hl.as_secs_f64() * 1000.0;
                            }
                            let is_key = frame.parsed_frame_type == FrameType::Idr;
                            let total_payload: usize = frame.buffers.iter().map(|b| b.data.len()).sum();
                            bytes_sec += total_payload as u64;

                            let mut pkt = Vec::with_capacity(10 + total_payload);
                            pkt.push(WS_MSG_VIDEO);
                            pkt.push(if is_key { 1 } else { 0 });
                            let ts_us = frame.metadata.timestamp.as_micros() as u64;
                            pkt.extend_from_slice(&ts_us.to_le_bytes());
                            for buf in &frame.buffers {
                                pkt.extend_from_slice(&buf.data);
                            }
                            if ws_sink.send(Message::Binary(pkt.into())).await.is_err() {
                                let _ = stream.disconnect();
                                break;
                            }
                        }
                        MoonlightStreamEvent::Audio(AudioStreamEvent::OnFrame(frame)) => {
                            let raw: &[u8] = frame.buffer.as_ref();
                            let mut pkt = Vec::with_capacity(9 + raw.len());
                            pkt.push(WS_MSG_AUDIO);
                            let ts_us = start_instant.elapsed().as_micros() as u64;
                            pkt.extend_from_slice(&ts_us.to_le_bytes());
                            pkt.extend_from_slice(raw);
                            if ws_sink.send(Message::Binary(pkt.into())).await.is_err() {
                                let _ = stream.disconnect();
                                break;
                            }
                        }
                        MoonlightStreamEvent::Video(VideoStreamEvent::SignalIdr) => {
                            let _ = stream.send_raw(ControlPacket::RequestIdr);
                        }
                        MoonlightStreamEvent::Control(ControlStreamEvent::Disconnect) => {
                            break;
                        }
                        _ => {}
                    }
                }
            }
        }
        let _ = ws_sink.close().await;
    });

    Ok(BuiltinStreamSession {
        ws_url,
        target_ip: target,
        app_title: req.app_title,
        width: video_setup.width,
        height: video_setup.height,
        fps: video_setup.redraw_rate,
        codec: codec_str,
        audio_sample_rate: audio_setup.sample_rate,
        audio_channels: audio_setup.channel_count,
        routed_via_tsnet: via_tsnet,
    })
}

/// Returns `true` if disconnect was requested.
fn handle_ws_input_packet(
    stream: &mut moonlight_common::tokio::MoonlightStream,
    data: &[u8],
) -> bool {
    if data.is_empty() {
        return false;
    }
    match data[0] {
        WS_IN_MOUSE_ABS if data.len() >= 9 => {
            let x = i16::from_le_bytes([data[1], data[2]]);
            let y = i16::from_le_bytes([data[3], data[4]]);
            let w = i16::from_le_bytes([data[5], data[6]]);
            let h = i16::from_le_bytes([data[7], data[8]]);
            let _ = stream.send_input(ClientInputEvent::MouseMoveAbsolute {
                x,
                y,
                reference_width: w.max(1),
                reference_height: h.max(1),
            });
        }
        WS_IN_MOUSE_REL if data.len() >= 5 => {
            let dx = i16::from_le_bytes([data[1], data[2]]);
            let dy = i16::from_le_bytes([data[3], data[4]]);
            let _ = stream.send_input(ClientInputEvent::MouseMoveRelative {
                delta_x: dx,
                delta_y: dy,
            });
        }
        WS_IN_MOUSE_BTN if data.len() >= 3 => {
            let action = if data[1] == 1 {
                MouseButtonAction::Press
            } else {
                MouseButtonAction::Release
            };
            let button = match data[2] {
                0 => MouseButton::Left,
                1 => MouseButton::Middle,
                2 => MouseButton::Right,
                3 => MouseButton::X1,
                4 => MouseButton::X2,
                _ => return false,
            };
            let _ = stream.send_input(ClientInputEvent::MouseButton { action, button });
        }
        WS_IN_SCROLL_V if data.len() >= 3 => {
            let scroll_y = i16::from_le_bytes([data[1], data[2]]);
            let _ = stream.send_input(ClientInputEvent::MouseScrollVertical { scroll_y });
        }
        WS_IN_SCROLL_H if data.len() >= 3 => {
            let scroll_x = i16::from_le_bytes([data[1], data[2]]);
            let _ = stream.send_input(ClientInputEvent::MouseScrollHorizontal { scroll_x });
        }
        WS_IN_KEY if data.len() >= 5 => {
            let action = if data[1] == 1 {
                KeyAction::Down
            } else {
                KeyAction::Up
            };
            let vk = i16::from_le_bytes([data[2], data[3]]);
            let mods = KeyModifiers::from_bits_truncate(data[4] as i8);
            let _ = stream.send_input(ClientInputEvent::Keyboard {
                action,
                flags: KeyFlags::empty(),
                key_code: KeyCode(vk),
                modifiers: mods,
            });
        }
        WS_IN_REQ_IDR => {
            let _ = stream.send_raw(ControlPacket::RequestIdr);
        }
        WS_IN_DISCONNECT => return true,
        _ => {}
    }
    false
}
