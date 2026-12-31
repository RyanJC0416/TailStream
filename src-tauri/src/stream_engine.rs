use crate::host_api::{grant_apollo_client_permissions, submit_host_pin};
use crate::models::{ActionResult, PingResult};
use crate::telemetry;
use crate::tsnet_manager::TsnetManager;
use crate::utils::{is_tailnet_ipv4, validate_host_target};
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
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use tokio::net::TcpListener;
use tokio::sync::{oneshot, Mutex};
use tokio_tungstenite::tungstenite::{
    handshake::server::{ErrorResponse, Request, Response},
    Message,
};

const WS_MSG_VIDEO: u8 = 0x01;
const WS_MSG_AUDIO: u8 = 0x02;
const WS_MSG_STATS: u8 = 0x03;
const WS_MSG_H264_CONFIG: u8 = 0x04;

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
    #[serde(default)]
    pub network_limited: bool,
    #[serde(default)]
    pub effective_bitrate_kbps: u32,
    #[serde(default)]
    pub connect_timings: ConnectTimings,
    #[serde(default)]
    pub session_id: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ConnectTimings {
    pub previous_cleanup_ms: u64,
    pub route_ms: u64,
    pub server_info_ms: u64,
    pub handshake_ms: u64,
    pub total_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinPairResult {
    pub ok: bool,
    pub pin: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveStreamWindowInfo {
    pub session: BuiltinStreamSession,
    pub host_label: String,
    pub lang: String,
    pub is_mac_client: bool,
    #[serde(default)]
    pub adaptive_resolution: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct EscHoldEvent {
    holding: bool,
    elapsed_ms: u32,
    target_ms: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MouseLockResult {
    pub locked: bool,
    pub sys_keys_captured: bool,
    pub accessibility_needed: bool,
    pub tap_mode: String,
    pub perm_detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MacInputPermissions {
    pub accessibility: bool,
    pub post_event: bool,
    pub input_monitoring: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PairPinEvent {
    target_ip: String,
    pin: String,
}

#[cfg(target_os = "macos")]
mod macos_cursor {
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread::JoinHandle;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        pub fn CGMainDisplayID() -> u32;
        pub fn CGDisplayHideCursor(display: u32) -> i32;
        pub fn CGDisplayShowCursor(display: u32) -> i32;
        pub fn CGGetLastMouseDelta(delta_x: *mut i32, delta_y: *mut i32);
        pub fn CGAssociateMouseAndMouseCursorPosition(connected: i32) -> i32;
        pub fn CGEventSourceKeyState(state_id: i32, key: u16) -> bool;
        fn CGPreflightListenEventAccess() -> bool;
        fn CGRequestListenEventAccess() -> bool;
        fn CGPreflightPostEventAccess() -> bool;
        fn CGRequestPostEventAccess() -> bool;
        fn CGEventTapCreate(
            tap: u32,
            place: u32,
            options: u32,
            events_of_interest: u64,
            callback: extern "C" fn(*mut c_void, u32, *mut c_void, *mut c_void) -> *mut c_void,
            user_info: *mut c_void,
        ) -> *mut c_void;
        fn CGEventTapEnable(tap: *mut c_void, enable: bool);
        fn CGEventGetFlags(event: *mut c_void) -> u64;
        fn CGEventGetIntegerValueField(event: *mut c_void, field: u32) -> i64;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFRunLoopCommonModes: *const c_void;
        static kCFBooleanTrue: *const c_void;
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;
        fn CFDictionaryCreate(
            allocator: *const c_void,
            keys: *const *const c_void,
            values: *const *const c_void,
            num_values: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> *mut c_void;
        fn CFMachPortCreateRunLoopSource(
            allocator: *const c_void,
            port: *mut c_void,
            order: isize,
        ) -> *mut c_void;
        fn CFMachPortInvalidate(port: *mut c_void);
        fn CFRunLoopGetCurrent() -> *mut c_void;
        fn CFRunLoopAddSource(rl: *mut c_void, source: *mut c_void, mode: *const c_void);
        fn CFRunLoopRun();
        fn CFRunLoopStop(rl: *mut c_void);
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        static kAXTrustedCheckOptionPrompt: *const c_void;
        fn AXIsProcessTrusted() -> u8;
        fn AXIsProcessTrustedWithOptions(options: *const c_void) -> u8;
    }

    pub fn check_input_permissions() -> (bool, bool, bool) {
        unsafe {
            (
                AXIsProcessTrusted() != 0,
                CGPreflightPostEventAccess(),
                CGPreflightListenEventAccess(),
            )
        }
    }

    /// MUST be called on the macOS AppKit main thread so TCC displays the native system
    /// authorization prompt AND automatically inserts TailStream into Accessibility & Input Monitoring!
    pub fn prompt_accessibility_and_input_monitoring() -> bool {
        unsafe {
            let key = kAXTrustedCheckOptionPrompt;
            let val = kCFBooleanTrue;
            let dict = CFDictionaryCreate(
                null_mut(),
                &key as *const *const c_void,
                &val as *const *const c_void,
                1,
                &kCFTypeDictionaryKeyCallBacks as *const c_void,
                &kCFTypeDictionaryValueCallBacks as *const c_void,
            );
            let trusted = AXIsProcessTrustedWithOptions(dict) != 0;
            if !dict.is_null() {
                CFRelease(dict);
            }
            if !CGPreflightPostEventAccess() {
                let _ = CGRequestPostEventAccess();
            }
            if !CGPreflightListenEventAccess() {
                let _ = CGRequestListenEventAccess();
            }
            trusted
        }
    }

    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const i8) -> *mut c_void;
        fn sel_registerName(name: *const i8) -> *mut c_void;
        fn objc_msgSend();
    }

    const PRES_AUTO_HIDE_DOCK: u64 = 1 << 0;
    const PRES_HIDE_DOCK: u64 = 1 << 1;
    const PRES_AUTO_HIDE_MENUBAR: u64 = 1 << 2;
    const PRES_HIDE_MENUBAR: u64 = 1 << 3;
    const PRES_DISABLE_PROCESS_SWITCHING: u64 = 1 << 5;
    const PRES_DISABLE_HIDE_APP: u64 = 1 << 8;
    const PRES_FULLSCREEN: u64 = 1 << 10;
    const PRES_DISABLE_CURSOR_ASSIST: u64 = 1 << 12;

    fn shared_ns_app() -> *mut c_void {
        unsafe {
            let cls = objc_getClass(b"NSApplication\0".as_ptr() as *const i8);
            let sel = sel_registerName(b"sharedApplication\0".as_ptr() as *const i8);
            let f: extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const ());
            f(cls, sel)
        }
    }

    fn get_presentation_options() -> u64 {
        unsafe {
            let app = shared_ns_app();
            if app.is_null() {
                return 0;
            }
            let sel = sel_registerName(b"presentationOptions\0".as_ptr() as *const i8);
            let f: extern "C" fn(*mut c_void, *mut c_void) -> u64 =
                std::mem::transmute(objc_msgSend as *const ());
            f(app, sel)
        }
    }

    fn set_presentation_options(opts: u64) {
        unsafe {
            let app = shared_ns_app();
            if app.is_null() {
                return;
            }
            let sel = sel_registerName(b"setPresentationOptions:\0".as_ptr() as *const i8);
            let f: extern "C" fn(*mut c_void, *mut c_void, u64) =
                std::mem::transmute(objc_msgSend as *const ());
            f(app, sel, opts);
        }
    }

    /// Disables macOS Cmd+Tab process switching & Cmd+H at the WindowServer/AppKit level
    /// (requires ZERO Accessibility/Input Monitoring permissions!).
    pub fn apply_game_presentation_options() {
        let cur = get_presentation_options();
        let opts = if (cur & PRES_FULLSCREEN) != 0 {
            PRES_FULLSCREEN
                | PRES_AUTO_HIDE_DOCK
                | PRES_AUTO_HIDE_MENUBAR
                | PRES_DISABLE_PROCESS_SWITCHING
                | PRES_DISABLE_HIDE_APP
                | PRES_DISABLE_CURSOR_ASSIST
        } else {
            PRES_HIDE_DOCK
                | PRES_HIDE_MENUBAR
                | PRES_DISABLE_PROCESS_SWITCHING
                | PRES_DISABLE_HIDE_APP
                | PRES_DISABLE_CURSOR_ASSIST
        };
        set_presentation_options(opts);
    }

    pub fn restore_default_presentation_options() {
        let cur = get_presentation_options();
        let opts = if (cur & PRES_FULLSCREEN) != 0 {
            PRES_FULLSCREEN | PRES_AUTO_HIDE_DOCK | PRES_AUTO_HIDE_MENUBAR
        } else {
            0
        };
        set_presentation_options(opts);
    }

    const K_CG_EVENT_SOURCE_STATE_COMBINED_SESSION: i32 = 0;
    const K_VK_ESCAPE: u16 = 53;

    const K_CG_HID_EVENT_TAP: u32 = 0;
    const K_CG_SESSION_EVENT_TAP: u32 = 1;
    const K_CG_HEAD_INSERT_EVENT_TAP: u32 = 0;
    const K_CG_EVENT_TAP_OPTION_DEFAULT: u32 = 0;
    const K_CG_EVENT_KEY_DOWN: u32 = 10;
    const K_CG_EVENT_KEY_UP: u32 = 11;
    const K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
    const K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;
    const K_CG_KEYBOARD_EVENT_KEYCODE: u32 = 9;

    const NX_SHIFTMASK: u64 = 0x0002_0000;
    const NX_CONTROLMASK: u64 = 0x0004_0000;
    const NX_ALTERNATEMASK: u64 = 0x0008_0000;
    const NX_COMMANDMASK: u64 = 0x0010_0000;

    /// Complete macOS virtual keycode (Carbon/CGKeyCode) -> Windows VK_* map so Game Mode's
    /// full-keyboard HID capture forwards EVERY key straight to Windows at zero JS latency
    /// while completely blocking macOS / Snipaste (Opt+A / F1) / WeChat / Screenshot hotkeys.
    pub fn mac_keycode_to_win_vk(kc: i64) -> Option<i16> {
        let vk = match kc {
            0 => 0x41,   // A
            1 => 0x53,   // S
            2 => 0x44,   // D
            3 => 0x46,   // F
            4 => 0x48,   // H
            5 => 0x47,   // G
            6 => 0x5A,   // Z
            7 => 0x58,   // X
            8 => 0x43,   // C
            9 => 0x56,   // V
            10 => 0xC0,  // ISO Section -> `
            11 => 0x42,  // B
            12 => 0x51,  // Q
            13 => 0x57,  // W
            14 => 0x45,  // E
            15 => 0x52,  // R
            16 => 0x59,  // Y
            17 => 0x54,  // T
            18 => 0x31,  // 1
            19 => 0x32,  // 2
            20 => 0x33,  // 3
            21 => 0x34,  // 4
            22 => 0x36,  // 6
            23 => 0x35,  // 5
            24 => 0xBB,  // =
            25 => 0x39,  // 9
            26 => 0x37,  // 7
            27 => 0xBD,  // -
            28 => 0x38,  // 8
            29 => 0x30,  // 0
            30 => 0xDD,  // ]
            31 => 0x4F,  // O
            32 => 0x55,  // U
            33 => 0xDB,  // [
            34 => 0x49,  // I
            35 => 0x50,  // P
            36 => 0x0D,  // Return
            37 => 0x4C,  // L
            38 => 0x4A,  // J
            39 => 0xDE,  // '
            40 => 0x4B,  // K
            41 => 0xBA,  // ;
            42 => 0xDC,  // \
            43 => 0xBC,  // ,
            44 => 0xBF,  // /
            45 => 0x4E,  // N
            46 => 0x4D,  // M
            47 => 0xBE,  // .
            48 => 0x09,  // Tab
            49 => 0x20,  // Space
            50 => 0xC0,  // `
            51 => 0x08,  // Backspace
            53 => 0x1B,  // Escape
            65 => 0x6E,  // Numpad .
            67 => 0x6A,  // Numpad *
            69 => 0x6B,  // Numpad +
            71 => 0x90,  // Clear / NumLock
            75 => 0x6F,  // Numpad /
            76 => 0x0D,  // Numpad Enter
            78 => 0x6D,  // Numpad -
            81 => 0xBB,  // Numpad =
            82 => 0x60,  // Numpad 0
            83 => 0x61,  // Numpad 1
            84 => 0x62,  // Numpad 2
            85 => 0x63,  // Numpad 3
            86 => 0x64,  // Numpad 4
            87 => 0x65,  // Numpad 5
            88 => 0x66,  // Numpad 6
            89 => 0x67,  // Numpad 7
            91 => 0x68,  // Numpad 8
            92 => 0x69,  // Numpad 9
            96 => 0x74,  // F5
            97 => 0x75,  // F6
            98 => 0x76,  // F7
            99 | 160 => 0x72, // F3
            100 => 0x77, // F8
            101 => 0x78, // F9
            103 => 0x7A, // F11
            105 => 0x2C, // F13 / PrintScreen
            107 => 0x91, // F14 / ScrollLock
            109 => 0x79, // F10
            111 => 0x7B, // F12
            113 => 0x13, // F15 / Pause
            114 => 0x2D, // Help / Insert
            115 => 0x24, // Home
            116 => 0x21, // PageUp
            117 => 0x2E, // Forward Delete
            118 | 131 => 0x73, // F4
            119 => 0x23, // End
            120 => 0x71, // F2
            121 => 0x22, // PageDown
            122 => 0x70, // F1
            123 => 0x25, // Left
            124 => 0x27, // Right
            125 => 0x28, // Down
            126 => 0x26, // Up
            _ => return None,
        };
        Some(vk)
    }

    /// True full-keyboard capture for Game Mode (same approach as Moonlight-Qt / Parsec):
    /// swallows ALL KeyDown/KeyUp events from macOS & background hotkey apps (Snipaste Opt+A/F1,
    /// WeChat Ctrl+Cmd+A, macOS Screenshots Cmd+Shift+3/4/5, Spotlight, Spaces, IME) EXCEPT
    /// bare Esc (for 3s hold unlock & pause menu) and TailStream's explicit unlock/exit chords.
    pub fn should_swallow_macos_hotkey(keycode: i64, flags: u64) -> bool {
        // Never block Esc (needed for 3s hold unlock & game pause menus)
        if keycode == 53 {
            return false;
        }
        let has_cmd = (flags & NX_COMMANDMASK) != 0;
        let has_ctrl = (flags & NX_CONTROLMASK) != 0;
        let has_opt = (flags & NX_ALTERNATEMASK) != 0;

        // Never block our explicit unlock/exit chords (Ctrl+Opt+M, Ctrl+Opt+Shift+Q/Z)
        if has_ctrl && has_opt && !has_cmd && matches!(keycode, 46 | 12 | 6) {
            return false;
        }

        // Capture EVERY other KeyDown/KeyUp in Game Mode and route directly to Windows
        true
    }

    struct TapContext {
        locked: Arc<AtomicBool>,
        swap_cmd_to_ctrl: Arc<AtomicBool>,
        tap_port: AtomicUsize,
        key_tx: tokio::sync::mpsc::UnboundedSender<(bool, i16, u8)>,
    }

    extern "C" fn tap_callback(
        _proxy: *mut c_void,
        event_type: u32,
        event: *mut c_void,
        user_info: *mut c_void,
    ) -> *mut c_void {
        if user_info.is_null() {
            return event;
        }
        let ctx = unsafe { &*(user_info as *const TapContext) };
        if event_type == K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT
            || event_type == K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT
        {
            let port = ctx.tap_port.load(Ordering::SeqCst) as *mut c_void;
            if !port.is_null() && ctx.locked.load(Ordering::Relaxed) {
                unsafe { CGEventTapEnable(port, true) };
            }
            return event;
        }
        if !ctx.locked.load(Ordering::Relaxed) {
            return event;
        }
        if event_type == K_CG_EVENT_KEY_DOWN || event_type == K_CG_EVENT_KEY_UP {
            let keycode = unsafe { CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) };
            let flags = unsafe { CGEventGetFlags(event) };
            if should_swallow_macos_hotkey(keycode, flags) {
                // Forward captured keys straight to Windows (zero WKWebView latency) while keeping macOS
                // & background hotkey apps (Snipaste, WeChat, Screenshots, Spotlight) completely isolated!
                let is_down = event_type == K_CG_EVENT_KEY_DOWN;
                let has_cmd = (flags & NX_COMMANDMASK) != 0;
                let has_shift = (flags & NX_SHIFTMASK) != 0;
                // Do not accidentally send macOS app-switcher/quit/screenshot chords to Windows
                let suppress_remote_forward = (has_cmd && matches!(keycode, 48 | 4 | 12 | 49))
                    || (has_cmd && has_shift && matches!(keycode, 20 | 21 | 22 | 23));
                if !suppress_remote_forward {
                    if let Some(vk) = mac_keycode_to_win_vk(keycode) {
                        let swap = ctx.swap_cmd_to_ctrl.load(Ordering::Relaxed);
                        let mut mods: u8 = 0;
                        if has_shift {
                            mods |= 0x01;
                        }
                        if (flags & NX_CONTROLMASK) != 0 || (swap && has_cmd) {
                            mods |= 0x02;
                        }
                        if (flags & NX_ALTERNATEMASK) != 0 {
                            mods |= 0x04;
                        }
                        if !swap && has_cmd {
                            mods |= 0x08;
                        }
                        let _ = ctx.key_tx.send((is_down, vk, mods));
                    }
                }
                return null_mut();
            }
        }
        event
    }

    pub struct SystemKeyTapHandle {
        pub mode: &'static str,
        run_loop_ptr: usize,
        join: Option<JoinHandle<()>>,
    }

    impl SystemKeyTapHandle {
        pub fn start(
            locked: Arc<AtomicBool>,
            swap_cmd_to_ctrl: Arc<AtomicBool>,
            key_tx: tokio::sync::mpsc::UnboundedSender<(bool, i16, u8)>,
        ) -> Option<Self> {
            let (tx, rx) = mpsc::sync_channel::<Option<(usize, &'static str)>>(1);
            let join = std::thread::spawn(move || {
                let ctx = Box::new(TapContext {
                    locked,
                    swap_cmd_to_ctrl,
                    tap_port: AtomicUsize::new(0),
                    key_tx,
                });
                let ctx_ptr = Box::into_raw(ctx);
                let mask: u64 = (1u64 << K_CG_EVENT_KEY_DOWN) | (1u64 << K_CG_EVENT_KEY_UP);
                // Prefer kCGHIDEventTap FIRST so we sit BEFORE macOS Screenshot (Cmd+Shift+3/4/5),
                // Spotlight, and third-party hotkey daemons (Snipaste Opt+A/F1, WeChat Ctrl+Cmd+A);
                // fall back to kCGSessionEventTap if HID tap is unavailable.
                let mut mode = "hid";
                let mut tap = unsafe {
                    CGEventTapCreate(
                        K_CG_HID_EVENT_TAP,
                        K_CG_HEAD_INSERT_EVENT_TAP,
                        K_CG_EVENT_TAP_OPTION_DEFAULT,
                        mask,
                        tap_callback,
                        ctx_ptr as *mut c_void,
                    )
                };
                if tap.is_null() {
                    mode = "session";
                    tap = unsafe {
                        CGEventTapCreate(
                            K_CG_SESSION_EVENT_TAP,
                            K_CG_HEAD_INSERT_EVENT_TAP,
                            K_CG_EVENT_TAP_OPTION_DEFAULT,
                            mask,
                            tap_callback,
                            ctx_ptr as *mut c_void,
                        )
                    };
                }
                if tap.is_null() {
                    let _ = tx.send(None);
                    unsafe { drop(Box::from_raw(ctx_ptr)) };
                    return;
                }
                unsafe {
                    (*ctx_ptr).tap_port.store(tap as usize, Ordering::SeqCst);
                    let source = CFMachPortCreateRunLoopSource(null_mut(), tap, 0);
                    let rl = CFRunLoopGetCurrent();
                    CFRunLoopAddSource(rl, source, kCFRunLoopCommonModes);
                    CGEventTapEnable(tap, true);
                    let _ = tx.send(Some((rl as usize, mode)));
                    CFRunLoopRun();
                    CGEventTapEnable(tap, false);
                    CFMachPortInvalidate(tap);
                    CFRelease(source);
                    CFRelease(tap);
                    drop(Box::from_raw(ctx_ptr));
                }
            });

            match rx.recv_timeout(std::time::Duration::from_millis(800)) {
                Ok(Some((rl_ptr, mode))) => Some(Self {
                    mode,
                    run_loop_ptr: rl_ptr,
                    join: Some(join),
                }),
                _ => {
                    let _ = join.join();
                    None
                }
            }
        }

        pub fn stop(mut self) {
            self.stop_inner();
        }

        fn stop_inner(&mut self) {
            if self.run_loop_ptr != 0 {
                let rl = self.run_loop_ptr as *mut c_void;
                self.run_loop_ptr = 0;
                unsafe {
                    CFRunLoopStop(rl);
                }
            }
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }

    impl Drop for SystemKeyTapHandle {
        fn drop(&mut self) {
            self.stop_inner();
        }
    }

    pub fn is_escape_down() -> bool {
        unsafe { CGEventSourceKeyState(K_CG_EVENT_SOURCE_STATE_COMBINED_SESSION, K_VK_ESCAPE) }
    }

    pub fn drain_delta() -> (i32, i32) {
        let mut dx: i32 = 0;
        let mut dy: i32 = 0;
        unsafe {
            CGGetLastMouseDelta(&mut dx, &mut dy);
        }
        (dx, dy)
    }

    pub fn lock_cursor() {
        let _ = drain_delta();
        apply_game_presentation_options();
        unsafe {
            CGAssociateMouseAndMouseCursorPosition(0);
            CGDisplayHideCursor(CGMainDisplayID());
        }
    }

    pub fn unlock_cursor() {
        unsafe {
            CGAssociateMouseAndMouseCursorPosition(1);
            CGDisplayShowCursor(CGMainDisplayID());
        }
        restore_default_presentation_options();
    }
}

#[cfg(target_os = "windows")]
mod win_cursor {
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread::JoinHandle;

    #[repr(C)]
    struct KbdLlHookStruct {
        vk_code: u32,
        scan_code: u32,
        flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[repr(C)]
    struct Msg {
        hwnd: *mut c_void,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
        l_private: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetAsyncKeyState(vkey: i32) -> i16;
        fn SetWindowsHookExW(
            id_hook: i32,
            lpfn: extern "system" fn(i32, usize, isize) -> isize,
            hmod: *mut c_void,
            dw_thread_id: u32,
        ) -> *mut c_void;
        fn CallNextHookEx(hhk: *mut c_void, code: i32, w_param: usize, l_param: isize) -> isize;
        fn UnhookWindowsHookEx(hhk: *mut c_void) -> i32;
        fn GetMessageW(lp_msg: *mut Msg, hwnd: *mut c_void, min: u32, max: u32) -> i32;
        fn PostThreadMessageW(id_thread: u32, msg: u32, w_param: usize, l_param: isize) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    const WH_KEYBOARD_LL: i32 = 13;
    const WM_QUIT: u32 = 0x0012;
    const LLKHF_ALTDOWN: u32 = 0x20;

    static WIN_LOCKED: AtomicBool = AtomicBool::new(false);

    extern "system" fn ll_kbd_proc(code: i32, w_param: usize, l_param: isize) -> isize {
        if code >= 0 && WIN_LOCKED.load(Ordering::Relaxed) && l_param != 0 {
            let kb = unsafe { &*(l_param as *const KbdLlHookStruct) };
            let alt_down = (kb.flags & LLKHF_ALTDOWN) != 0;
            let vk = kb.vk_code;
            // Swallow Windows system escape keys (Win keys, Alt+Tab, Alt+Esc) while locked
            if vk == 0x5B || vk == 0x5C || (alt_down && (vk == 0x09 || vk == 0x1B)) {
                return 1;
            }
        }
        unsafe { CallNextHookEx(null_mut(), code, w_param, l_param) }
    }

    pub struct SystemKeyTapHandle {
        thread_id: u32,
        join: Option<JoinHandle<()>>,
    }

    impl SystemKeyTapHandle {
        pub fn start(_locked: Arc<AtomicBool>) -> Option<Self> {
            WIN_LOCKED.store(true, Ordering::SeqCst);
            let (tx, rx) = mpsc::sync_channel::<Option<u32>>(1);
            let join = std::thread::spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, ll_kbd_proc, null_mut(), 0);
                if hook.is_null() {
                    let _ = tx.send(None);
                    return;
                }
                let _ = tx.send(Some(tid));
                let mut msg = std::mem::zeroed::<Msg>();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {}
                let _ = UnhookWindowsHookEx(hook);
            });
            match rx.recv_timeout(std::time::Duration::from_millis(800)) {
                Ok(Some(tid)) => Some(Self {
                    thread_id: tid,
                    join: Some(join),
                }),
                _ => {
                    WIN_LOCKED.store(false, Ordering::SeqCst);
                    let _ = join.join();
                    None
                }
            }
        }

        pub fn stop(mut self) {
            self.stop_inner();
        }

        fn stop_inner(&mut self) {
            WIN_LOCKED.store(false, Ordering::SeqCst);
            if self.thread_id != 0 {
                let tid = self.thread_id;
                self.thread_id = 0;
                unsafe {
                    let _ = PostThreadMessageW(tid, WM_QUIT, 0, 0);
                }
            }
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }

    impl Drop for SystemKeyTapHandle {
        fn drop(&mut self) {
            self.stop_inner();
        }
    }

    pub fn is_escape_down() -> bool {
        unsafe { (GetAsyncKeyState(0x1B) as u16 & 0x8000) != 0 }
    }
}

fn is_physical_escape_down() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos_cursor::is_escape_down()
    }
    #[cfg(target_os = "windows")]
    {
        win_cursor::is_escape_down()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        false
    }
}

const ESC_HOLD_HINT_MS: u32 = 200;
const ESC_HOLD_UNLOCK_MS: u32 = 3000;

#[derive(Debug, Default)]
struct EscHoldTracker {
    down_since: Option<Instant>,
    last_emit: Option<Instant>,
    hint_visible: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum EscHoldAction {
    None,
    EmitHint { holding: bool, elapsed_ms: u32 },
    UnlockNow,
}

impl EscHoldTracker {
    fn reset(&mut self) -> EscHoldAction {
        self.down_since = None;
        self.last_emit = None;
        if self.hint_visible {
            self.hint_visible = false;
            EscHoldAction::EmitHint {
                holding: false,
                elapsed_ms: 0,
            }
        } else {
            EscHoldAction::None
        }
    }

    fn update(&mut self, locked: bool, esc_down: bool, now: Instant) -> EscHoldAction {
        if !locked || !esc_down {
            return self.reset();
        }
        let since = *self.down_since.get_or_insert(now);
        let elapsed_ms = now.saturating_duration_since(since).as_millis() as u32;
        if elapsed_ms >= ESC_HOLD_UNLOCK_MS {
            self.down_since = None;
            self.last_emit = None;
            self.hint_visible = false;
            return EscHoldAction::UnlockNow;
        }
        if elapsed_ms >= ESC_HOLD_HINT_MS {
            let should_emit = !self.hint_visible
                || self
                    .last_emit
                    .map(|t| now.saturating_duration_since(t) >= Duration::from_millis(60))
                    .unwrap_or(true);
            if should_emit {
                self.hint_visible = true;
                self.last_emit = Some(now);
                return EscHoldAction::EmitHint {
                    holding: true,
                    elapsed_ms,
                };
            }
        }
        EscHoldAction::None
    }
}

struct ActiveStreamHandle {
    stop_tx: Option<oneshot::Sender<()>>,
    done_rx: Option<oneshot::Receiver<()>>,
    connect_addr: String,
    port_offset: u16,
    unique_id: String,
    client_cert: Certificate,
    client_key: PrivateKey,
    server_cert: Certificate,
}

pub struct StreamEngine {
    lifecycle: Mutex<()>,
    generation: Arc<AtomicU64>,
    active: Mutex<Option<ActiveStreamHandle>>,
    window_meta: Mutex<Option<ActiveStreamWindowInfo>>,
    last_request: Mutex<Option<BuiltinStreamStartRequest>>,
    stream_active: Arc<AtomicBool>,
    mouse_locked: Arc<AtomicBool>,
    swap_cmd_to_ctrl: Arc<AtomicBool>,
    tap_key_tx: std::sync::Mutex<Option<tokio::sync::mpsc::UnboundedSender<(bool, i16, u8)>>>,
    #[cfg(target_os = "macos")]
    key_tap: std::sync::Mutex<Option<macos_cursor::SystemKeyTapHandle>>,
    #[cfg(target_os = "windows")]
    key_tap: std::sync::Mutex<Option<win_cursor::SystemKeyTapHandle>>,
}

impl StreamEngine {
    pub fn new() -> Self {
        Self {
            lifecycle: Mutex::new(()),
            generation: Arc::new(AtomicU64::new(0)),
            active: Mutex::new(None),
            window_meta: Mutex::new(None),
            last_request: Mutex::new(None),
            stream_active: Arc::new(AtomicBool::new(false)),
            mouse_locked: Arc::new(AtomicBool::new(false)),
            swap_cmd_to_ctrl: Arc::new(AtomicBool::new(cfg!(target_os = "macos"))),
            tap_key_tx: std::sync::Mutex::new(None),
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            key_tap: std::sync::Mutex::new(None),
        }
    }

    // All loopback tunnel operations must be serialized: tsnet has only one
    // client tunnel, and switching its target would disrupt an active stream.
    pub fn try_host_operation(&self) -> Result<tokio::sync::MutexGuard<'_, ()>, String> {
        let guard = self.lifecycle.try_lock()
            .map_err(|_| "Another host operation is in progress; please retry".to_string())?;
        // Even after a worker ends, its handle may still need /cancel on
        // the original route. Never repoint the tunnel before that cleanup.
        let pending_cleanup = self.active.try_lock()
            .map_err(|_| "Stream cleanup is in progress; please retry".to_string())?.is_some();
        if self.has_active_stream() || pending_cleanup {
            return Err("Disconnect the active stream before changing host routes".to_string());
        }
        Ok(guard)
    }

    pub fn set_swap_cmd_to_ctrl(&self, swap: bool) {
        self.swap_cmd_to_ctrl.store(swap, Ordering::Relaxed);
    }

    pub fn check_macos_input_permissions() -> MacInputPermissions {
        #[cfg(target_os = "macos")]
        {
            let (accessibility, post_event, input_monitoring) =
                macos_cursor::check_input_permissions();
            MacInputPermissions {
                accessibility,
                post_event,
                input_monitoring,
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            MacInputPermissions {
                accessibility: true,
                post_event: true,
                input_monitoring: true,
            }
        }
    }

    pub fn prompt_macos_input_permissions() -> bool {
        #[cfg(target_os = "macos")]
        {
            macos_cursor::prompt_accessibility_and_input_monitoring()
        }
        #[cfg(not(target_os = "macos"))]
        {
            true
        }
    }

    pub fn current_generation(&self) -> u64 { self.generation.load(Ordering::SeqCst) }

    pub fn has_active_stream(&self) -> bool {
        self.stream_active.load(Ordering::SeqCst)
    }

    pub async fn set_window_meta(&self, meta: Option<ActiveStreamWindowInfo>) {
        let mut guard = self.window_meta.lock().await;
        *guard = meta;
    }

    pub async fn get_window_meta(&self) -> Option<ActiveStreamWindowInfo> {
        let guard = self.window_meta.lock().await;
        guard.clone()
    }

    pub fn mouse_lock_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.mouse_locked)
    }

    fn stop_key_tap(&self) {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let Ok(mut guard) = self.key_tap.lock() {
            if let Some(handle) = guard.take() {
                handle.stop();
            }
        }
    }

    /// True OS-level game mode lock: confines cursor inside the stream window AND installs
    /// an OS-level system shortcut interceptor (blocking Cmd+Tab / Alt+Tab / Win / Spaces).
    pub fn set_mouse_lock(&self, app: &AppHandle, locked: bool) -> Result<MouseLockResult, String> {
        if locked && !self.has_active_stream() {
            return Err("No active stream to capture input".to_string());
        }
        let was_locked = self.mouse_locked.swap(locked, Ordering::SeqCst);
        if was_locked == locked {
            #[cfg(target_os = "macos")]
            let tap_mode = self
                .key_tap
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|t| t.mode.to_string()))
                .unwrap_or_else(|| "none".to_string());
            #[cfg(target_os = "windows")]
            let tap_mode = if self.key_tap.lock().map(|g| g.is_some()).unwrap_or(false) {
                "win_ll".to_string()
            } else {
                "none".to_string()
            };
            #[cfg(not(any(target_os = "macos", target_os = "windows")))]
            let tap_mode = "none".to_string();
            let sys_captured = tap_mode != "none";
            let perm = Self::check_macos_input_permissions();
            return Ok(MouseLockResult {
                locked,
                sys_keys_captured: sys_captured,
                accessibility_needed: locked && !sys_captured && cfg!(target_os = "macos"),
                tap_mode,
                perm_detail: format!(
                    "ax={} post={} listen={}",
                    perm.accessibility, perm.post_event, perm.input_monitoring
                ),
            });
        }

        let target_win = app
            .get_webview_window("stream")
            .or_else(|| app.get_webview_window("main"));

        let mut sys_keys_captured = false;
        let mut accessibility_needed = false;
        let mut tap_mode = "none".to_string();

        if locked {
            if let Some(win) = target_win {
                let _ = win.set_focus();
                if let Ok(size) = win.inner_size() {
                    let _ = win.set_cursor_position(tauri::PhysicalPosition::new(
                        (size.width / 2) as f64,
                        (size.height / 2) as f64,
                    ));
                }
                #[cfg(target_os = "macos")]
                {
                    let _ = app.run_on_main_thread(|| {
                        macos_cursor::lock_cursor();
                    });
                    // AppKit DisableProcessSwitching blocks Cmd+Tab & Cmd+H without permissions,
                    // while CGEventTap captures ALL keyboard input (blocking Snipaste Opt+A/F1,
                    // WeChat, macOS Screenshots Cmd+Shift+3/4/5, Spotlight, Spaces, IME).
                    self.stop_key_tap();
                    let key_tx = self
                        .tap_key_tx
                        .lock()
                        .ok()
                        .and_then(|g| g.clone())
                        .unwrap_or_else(|| tokio::sync::mpsc::unbounded_channel().0);
                    if let Some(tap) = macos_cursor::SystemKeyTapHandle::start(
                        Arc::clone(&self.mouse_locked),
                        Arc::clone(&self.swap_cmd_to_ctrl),
                        key_tx,
                    ) {
                        tap_mode = tap.mode.to_string();
                        if let Ok(mut guard) = self.key_tap.lock() {
                            *guard = Some(tap);
                        }
                        sys_keys_captured = true;
                    } else {
                        sys_keys_captured = false;
                        accessibility_needed = true;
                    }
                }
                #[cfg(target_os = "windows")]
                {
                    let _ = win.set_cursor_grab(true);
                    let _ = win.set_cursor_visible(false);
                    self.stop_key_tap();
                    if let Some(tap) =
                        win_cursor::SystemKeyTapHandle::start(Arc::clone(&self.mouse_locked))
                    {
                        if let Ok(mut guard) = self.key_tap.lock() {
                            *guard = Some(tap);
                        }
                        sys_keys_captured = true;
                        tap_mode = "win_ll".to_string();
                    }
                }
                #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                {
                    let _ = win.set_cursor_grab(true);
                    let _ = win.set_cursor_visible(false);
                }
            } else {
                self.mouse_locked.store(false, Ordering::SeqCst);
                return Err("Stream window not found for cursor lock".to_string());
            }
        } else {
            self.stop_key_tap();
            #[cfg(target_os = "macos")]
            {
                let _ = app.run_on_main_thread(|| {
                    macos_cursor::unlock_cursor();
                });
            }
            #[cfg(not(target_os = "macos"))]
            if let Some(win) = target_win {
                let _ = win.set_cursor_grab(false);
                let _ = win.set_cursor_visible(true);
            }
        }

        let _ = app.emit("stream-mouse-lock", locked);
        let perm = Self::check_macos_input_permissions();
        Ok(MouseLockResult {
            locked,
            sys_keys_captured,
            accessibility_needed,
            tap_mode,
            perm_detail: format!(
                "ax={} post={} listen={}",
                perm.accessibility, perm.post_event, perm.input_monitoring
            ),
        })
    }

    pub fn release_mouse_lock_sync(&self, app: &AppHandle) {
        let _ = self.set_mouse_lock(app, false);
    }

    pub async fn stop_active(&self, app: Option<&AppHandle>, quit_remote_app: bool) {
        let _operation = self.lifecycle.lock().await;
        self.stop_active_inner(app, quit_remote_app, true).await;
    }

    pub async fn stop_active_inner(
        &self,
        app: Option<&AppHandle>,
        quit_remote_app: bool,
        emit_ended: bool,
    ) {
        let stopped_generation = self.generation.fetch_add(1, Ordering::SeqCst);
        self.stop_key_tap();
        if let Ok(mut g) = self.tap_key_tx.lock() {
            *g = None;
        }
        if let Some(handle) = app {
            self.release_mouse_lock_sync(handle);
        } else if self.mouse_locked.swap(false, Ordering::SeqCst) {
            #[cfg(target_os = "macos")]
            macos_cursor::unlock_cursor();
        }
        if emit_ended {
            let mut meta_guard = self.window_meta.lock().await;
            *meta_guard = None;
        }
        let active = {
            let mut guard = self.active.lock().await;
            guard.take()
        };
        self.stream_active.store(false, Ordering::SeqCst);
        if let Some(mut handle) = active {
            let stopping = Instant::now();
            telemetry::record("stream_stop", json!({"session_id": stopped_generation, "quit_remote_app": quit_remote_app}));
            if let Some(tx) = handle.stop_tx.take() {
                let _ = tx.send(());
            }
            // Wait for graceful_disconnect_stream() to flush ENet Disconnect UDP packets
            // and receive Apollo's disconnect ACK BEFORE sending /cancel to single-threaded :47984!
            if let Some(done_rx) = handle.done_rx.take() {
                let _ = tokio::time::timeout(Duration::from_millis(1600), done_rx).await;
            }
            if quit_remote_app {
                // Brief settle so Apollo's capture/RTSP worker exits cleanly before /cancel runs
                // display_device::revert_configuration() on Apollo's single-threaded :47984 server.
                tokio::time::sleep(Duration::from_millis(180)).await;
                let cancel_res = MoonlightClient::new_with_port_offset(
                    handle.connect_addr,
                    DEFAULT_HTTP_PORT,
                    Some(handle.unique_id),
                    #[allow(deprecated)]
                    &rustcrypto::CRYPTO_PROVIDER,
                    handle.port_offset,
                );
                if let Ok(mut cancel_client) = cancel_res {
                    if cancel_client
                        .set_identity(handle.client_cert, handle.client_key, handle.server_cert)
                        .is_ok()
                    {
                        // Generous 8s timeout so we never abort TCP mid-revert_configuration()
                        let _ = tokio::time::timeout(
                            Duration::from_secs(8),
                            cancel_client.cancel(),
                        )
                        .await;
                    }
                }
            }
            telemetry::record("stream_stopped", json!({"session_id":stopped_generation,"elapsed_ms":stopping.elapsed().as_millis() as u64}));
        }
        if emit_ended {
            if let Some(handle) = app {
                let _ = handle.emit("stream-session-ended", true);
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
pub(crate) async fn resolve_connect_address(
    app: &AppHandle,
    tsnet: &TsnetManager,
    target_ip: &str,
    prefer_tsnet: bool,
) -> Result<(String, bool, u16), String> {
    let target = validate_host_target(target_ip)?;
    if prefer_tsnet && is_tailnet_ipv4(&target) {
        let st = tsnet.status(app).await;
        if st.backend_state != "Running" {
            return Err("Built-in Tailscale is not online; connect it or explicitly choose direct mode".into());
        }
        let tunnel = tsnet.open_tunnel(app, &target).await?;
        if tunnel.ok {
            return Ok((tunnel.local_ip, true, tunnel.port_offset));
        }
        return Err("Built-in tunnel did not open".into());
    }
    Ok((target, false, 0))
}

pub(crate) fn mapped_api_port(port: u16, offset: u16) -> Result<u16, String> {
    let port = if port == 0 { 47990 } else { port };
    port.checked_add(offset).ok_or_else(|| "Tunnel API port overflow".into())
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
    let (connect_addr, via_tsnet, port_offset) = resolve_connect_address(&app, tsnet, &target, use_tsnet).await?;

    let unique_id = generate_unique_id();
    let mut client = MoonlightClient::new_with_port_offset(
        connect_addr.clone(),
        DEFAULT_HTTP_PORT,
        Some(unique_id.clone()),
        #[allow(deprecated)]
        &rustcrypto::CRYPTO_PROVIDER,
        port_offset,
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

    // Each automatic attempt has a unique visible name. This avoids selecting
    // a stale or unrelated request when the host exposes pending pairing IDs.
    let device_name = if auto_api_creds.is_some() {
        let mut base: String = device_name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).take(40).collect();
        if base.trim().is_empty() { base = "TailStream".to_string(); }
        format!("{}-TS-{}", base, unique_id)
    } else { device_name };
    let auto_api_creds = auto_api_creds.map(|(port, u, p, _)| mapped_api_port(port, port_offset).map(|port| (port, u, p, device_name.clone()))).transpose()?;
    let post_pair_grant = auto_api_creds
        .as_ref()
        .map(|(api_port, user, pass, _)| (*api_port, user.clone(), pass.clone()));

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

    let pair_res = {
        let handshake = tokio::time::timeout(Duration::from_secs(60),
            client.pair(cert.clone(), key.clone(), device_name.clone(), pair_pin));
        tokio::pin!(handshake);
        if let Some(mut api_task) = api_task {
            tokio::select! {
                result = &mut handshake => { api_task.abort(); result },
                result = &mut api_task => {
                    match result {
                        Ok(Ok(_)) => handshake.await,
                        Ok(Err(error)) => {
                            telemetry::record("pair_failed", json!({"stage":"host_pin_api"}));
                            return Err(format!("Host PIN confirmation failed: {}", error));
                        }
                        Err(_) => {
                            telemetry::record("pair_failed", json!({"stage":"host_pin_task"}));
                            return Err("Host PIN confirmation task failed".to_string());
                        }
                    }
                }
            }
        } else { handshake.await }
    };

    match pair_res {
        Ok(Ok(())) => {
            let (_, _, server_cert) = client
                .identity()
                .ok_or_else(|| "Pairing succeeded but identity missing".to_string())?;
            save_identity(&app, &target, &unique_id, &cert, &key, &server_cert)?;

            // On Apollo hosts, newly paired clients only get view|list by default;
            // auto-grant full launch + input permissions when admin creds were provided.
            let mut grant_note = String::new();
            if let Some((api_port, user, pass)) = post_pair_grant {
                if let Ok(res) = grant_apollo_client_permissions(
                    connect_addr.clone(),
                    api_port,
                    user,
                    pass,
                    Some(device_name.clone()),
                )
                .await
                {
                    if res.ok {
                        grant_note = " + Apollo 权限已自动开启".to_string();
                    }
                }
            }

            Ok(BuiltinPairResult {
                ok: true,
                pin: pin_str,
                message: format!(
                    "Paired natively with {} ({}){}",
                    target,
                    if via_tsnet { "via built-in tsnet" } else { "direct" },
                    grant_note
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
    include_covers: bool,
) -> Result<Vec<BuiltinAppEntry>, String> {
    let target = validate_host_target(target_ip)?;
    let (unique_id, cert, key, server_cert) = load_identity(app, &target)
        .ok_or_else(|| "This host is not paired with TailStream yet".to_string())?;

    let (connect_addr, _, port_offset) = resolve_connect_address(app, tsnet, &target, use_tsnet).await?;
    let mut client = MoonlightClient::new_with_port_offset(
        connect_addr,
        DEFAULT_HTTP_PORT,
        Some(unique_id),
        #[allow(deprecated)]
        &rustcrypto::CRYPTO_PROVIDER,
        port_offset,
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
    // Covers are optional decoration, not part of connection readiness.
    // Bound the entire cover pass so an unavailable image cannot add N * 3 seconds.
    let cover_deadline = Instant::now() + Duration::from_millis(1500);
    for a in apps {
        let remaining = cover_deadline.saturating_duration_since(Instant::now());
        let cover_data_url = if include_covers && !remaining.is_zero() {
            match tokio::time::timeout(
                remaining.min(Duration::from_millis(600)),
                client.request_app_image(a.id),
            ).await {
                Ok(Ok(bytes)) if !bytes.is_empty() => {
                    Some(format!("data:image/png;base64,{}", b64.encode(&bytes)))
                }
                _ => None,
            }
        } else {
            None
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

pub async fn grant_apollo_permissions_builtin(
    app: &AppHandle,
    tsnet: &TsnetManager,
    target_ip: &str,
    use_tsnet: bool,
    api_port: u16,
    username: String,
    password: String,
) -> Result<ActionResult, String> {
    let target = validate_host_target(target_ip)?;
    let (connect_addr, _, port_offset) = resolve_connect_address(app, tsnet, &target, use_tsnet).await?;
    grant_apollo_client_permissions(connect_addr, mapped_api_port(api_port, port_offset)?, username, password, None).await
}

pub async fn resize_builtin_stream(
    app: AppHandle,
    tsnet: &TsnetManager,
    engine: &StreamEngine,
    width: u32,
    height: u32,
) -> Result<BuiltinStreamSession, String> {
    let _operation = engine.lifecycle.lock().await;
    if !engine.has_active_stream() {
        return Err("No active stream to resize".to_string());
    }
    let mut req = {
        let guard = engine.last_request.lock().await;
        guard
            .clone()
            .ok_or_else(|| "No active stream request to resize".to_string())?
    };
    let w = (width.clamp(800, 3840) / 8) * 8;
    let h = (height.clamp(600, 2160) / 8) * 8;
    req.width = w;
    req.height = h;

    let session = start_builtin_stream_inner(app, tsnet, engine, req, false).await?;
    if let Some(mut meta) = engine.get_window_meta().await {
        meta.session = session.clone();
        engine.set_window_meta(Some(meta)).await;
    }
    Ok(session)
}

pub async fn start_builtin_stream(
    app: AppHandle,
    tsnet: &TsnetManager,
    engine: &StreamEngine,
    req: BuiltinStreamStartRequest,
) -> Result<BuiltinStreamSession, String> {
    let _operation = engine.lifecycle.lock().await;
    start_builtin_stream_inner(app, tsnet, engine, req, true).await
}

// Tailscale direct does not imply LAN. Classify the actual path and use a
// conservative WAN startup profile instead of sending LAN-class bursts.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PathProfile {
    label: &'static str,
    max_fps: u32,
    max_bitrate_kbps: u32,
    local: bool,
}

fn path_profile(ping: Option<&PingResult>) -> PathProfile {
    let unknown = PathProfile { label: "wan_unknown", max_fps: 60, max_bitrate_kbps: 8000, local: false };
    let Some(result) = ping else { return unknown; };
    let samples: Vec<f64> = result.hops.iter().filter_map(|h| h.latency_ms.filter(|x| x.is_finite() && *x >= 0.0)).collect();
    if samples.is_empty() { return unknown; }
    let min = samples.iter().copied().fold(f64::INFINITY, f64::min);
    let max = samples.iter().copied().fold(0.0, f64::max);
    let all_direct = result.hops.len() >= 3 && samples.len() == result.hops.len() && result.hops.iter().all(|h| h.mode == "direct");
    if all_direct && max <= 8.0 {
        return PathProfile { label: "lan", max_fps: 144, max_bitrate_kbps: 150000, local: true };
    }
    if !all_direct {
        return PathProfile { label: "wan_relay_or_loss", max_fps: 60, max_bitrate_kbps: 5000, local: false };
    }
    if max > 150.0 || max - min > 45.0 {
        return PathProfile { label: "wan_unstable", max_fps: 60, max_bitrate_kbps: 6000, local: false };
    }
    if max <= 35.0 && max - min <= 15.0 {
        return PathProfile { label: "wan_fast", max_fps: 90, max_bitrate_kbps: 18000, local: false };
    }
    PathProfile { label: "wan_direct", max_fps: 60, max_bitrate_kbps: 10000, local: false }
}

async fn start_builtin_stream_inner(
    app: AppHandle,
    tsnet: &TsnetManager,
    engine: &StreamEngine,
    req: BuiltinStreamStartRequest,
    emit_ended_on_replace: bool,
) -> Result<BuiltinStreamSession, String> {
    let connect_started = Instant::now();
    telemetry::record("connect_start", json!({"width": req.width, "height": req.height, "fps": req.fps, "bitrate_kbps": req.bitrate_kbps, "via_tsnet_requested": req.use_tsnet}));
    let mut connect_timings = ConnectTimings::default();
    let target = validate_host_target(&req.target_ip)?;
    let (unique_id, cert, key, server_cert) = load_identity(&app, &target)
        .ok_or_else(|| "Host is not paired yet. Pair inside TailStream first.".to_string())?;
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("Failed binding local stream WebSocket: {}", e))?;
    let ws_port = listener.local_addr()
        .map_err(|e| format!("Failed reading WS local addr: {}", e))?.port();
    // A loopback port alone is not authentication: protect media and input
    // from unrelated local processes/pages with a per-session random path.
    let mut viewer_secret = [0u8; 16];
    #[allow(deprecated)]
    rustcrypto::CRYPTO_PROVIDER.random_provider.random_bytes(&mut viewer_secret)
        .map_err(|_| "Failed generating local viewer key".to_string())?;
    let viewer_path = format!("/{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(viewer_secret));
    let ws_url = format!("ws://127.0.0.1:{}{}", ws_port, viewer_path);

    let stage = Instant::now();
    engine
        .stop_active_inner(Some(&app), true, emit_ended_on_replace)
        .await;
    connect_timings.previous_cleanup_ms = stage.elapsed().as_millis() as u64;

    let stage = Instant::now();
    let (connect_addr, via_tsnet, port_offset) =
        resolve_connect_address(&app, tsnet, &target, req.use_tsnet).await?;
    connect_timings.route_ms = stage.elapsed().as_millis() as u64;

    let mut client = MoonlightClient::new_with_port_offset(
        connect_addr.clone(),
        DEFAULT_HTTP_PORT,
        Some(unique_id.clone()),
        #[allow(deprecated)]
        &rustcrypto::CRYPTO_PROVIDER,
        port_offset,
    )
    .map_err(|e| format!("Failed creating Moonlight client: {:?}", e))?;
    client
        .set_identity(cert.clone(), key.clone(), server_cert.clone())
        .map_err(|e| format!("Failed setting identity: {:?}", e))?;

    let want_hevc = req.codec.eq_ignore_ascii_case("HEVC") || req.codec.eq_ignore_ascii_case("H265");
    let formats = if want_hevc {
        VideoFormats::H265 | VideoFormats::H264
    } else {
        VideoFormats::H264
    };

    let probe = if via_tsnet {
        tokio::time::timeout(Duration::from_millis(2200), tsnet.ping(&app, &target, 3))
            .await.ok().and_then(Result::ok)
    } else { None };
    let profile = if via_tsnet { path_profile(probe.as_ref()) }
        else { PathProfile { label: "native", max_fps: 144, max_bitrate_kbps: 150000, local: true } };
    let width = req.width.clamp(640, 3840);
    let height = req.height.clamp(480, 2160);
    let fps = req.fps.clamp(30, 144).min(profile.max_fps);
    let bitrate = req.bitrate_kbps.clamp(2000, 150_000).min(profile.max_bitrate_kbps);
    let network_limited = via_tsnet && !profile.local;
    telemetry::record("network_profile", json!({
        "profile": profile.label, "fps": fps, "bitrate_kbps": bitrate,
        "probe_ms": probe.as_ref().map(|p| p.hops.iter().map(|h| h.latency_ms).collect::<Vec<_>>())
    }));

    // Built-in tsnet already encrypts traffic end-to-end with WireGuard ChaCha20-Poly1305.
    // Avoid double-encrypting 35-65 Mbps video unless the host explicitly enforces mandatory encryption.
    let mut settings = MoonlightStreamSettings {
        width,
        height,
        fps,
        fps_x100: fps * 100,
        bitrate,
        packet_size: 1184,
        encryption_flags: if via_tsnet {
            EncryptionFlags::AUDIO
        } else {
            EncryptionFlags::all()
        },
        streaming_remotely: if via_tsnet {
            if profile.local { StreamingConfig::Local } else { StreamingConfig::Remote }
        } else { StreamingConfig::Auto },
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

    let stage = Instant::now();
    let info = tokio::time::timeout(Duration::from_secs(10), client.server_info())
        .await
        .map_err(|_| "Timed out querying host server info".to_string())?
        .map_err(|e| format!("Failed querying host server info: {:?}", e))?;
    connect_timings.server_info_ms = stage.elapsed().as_millis() as u64;

    settings
        .adjust_for_server(
            info.app_version,
            &info.gfe_version,
            info.server_codec_mode_support,
        )
        .map_err(|e| format!("Host rejected stream settings: {:?}", e))?;

    let stage = Instant::now();
    let first_attempt = tokio::time::timeout(
        Duration::from_secs(20),
        client.start_stream(
            settings.clone(),
            VideoCapabilities::default(),
            AppId(req.app_id),
        ),
    )
    .await
    .map_err(|_| "Timed out starting stream handshake (check host firewall / UDP ports)".to_string())?;

    let mut stream = match first_attempt {
        Ok(s) => s,
        Err(e) if via_tsnet && format!("{:?}", e).to_ascii_lowercase().contains("encryption") => {
            settings.encryption_flags = EncryptionFlags::all();
            tokio::time::timeout(
                Duration::from_secs(20),
                client.start_stream(settings, VideoCapabilities::default(), AppId(req.app_id)),
            )
            .await
            .map_err(|_| "Timed out starting stream handshake (check host firewall / UDP ports)".to_string())?
            .map_err(|e2| format!("Failed starting stream: {:?}", e2))?
        }
        Err(e) => {
            let raw = format!("{:?}", e);
            if raw.contains("403") || raw.to_ascii_lowercase().contains("permission denied") {
                return Err("APOLLO_403: 主机端 Apollo 默认关闭了新配对设备的「启动应用 / 键鼠控制」权限（403 Permission denied）。可在设备卡片下方输入 Windows 主机管理密码一键授权，或在 Windows 打开 Apollo 后台 → PIN → 设备管理 → 编辑本设备并勾选 Launch Apps、鼠标、键盘权限后保存。".to_string());
            } else {
                return Err(format!("Failed starting stream: {}", raw));
            }
        }
    };

    connect_timings.handshake_ms = stage.elapsed().as_millis() as u64;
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

    {
        let mut last = engine.last_request.lock().await;
        *last = Some(req.clone());
    }
    let generation = engine.generation.load(Ordering::SeqCst);
    let (stop_tx, mut stop_rx) = oneshot::channel::<()>();
    let (done_tx, done_rx) = oneshot::channel::<()>();
    let (tap_key_tx, mut tap_key_rx) = tokio::sync::mpsc::unbounded_channel::<(bool, i16, u8)>();
    if let Ok(mut g) = engine.tap_key_tx.lock() {
        *g = Some(tap_key_tx);
    }
    {
        let mut guard = engine.active.lock().await;
        *guard = Some(ActiveStreamHandle {
            stop_tx: Some(stop_tx),
            done_rx: Some(done_rx),
            connect_addr,
            port_offset,
            unique_id,
            client_cert: cert,
            client_key: key,
            server_cert,
        });
    }
    engine.stream_active.store(true, Ordering::SeqCst);

    let codec_for_stats = codec_str.clone();
    let mouse_locked_flag = engine.mouse_lock_flag();
    let stream_active_flag = Arc::clone(&engine.stream_active);
    let app_for_cleanup = app.clone();
    let generation_flag = Arc::clone(&engine.generation);
    tokio::spawn(async move {
        // Bound the entire accept/upgrade, and honor stop even before the viewer attaches.
        let ws_stream = tokio::select! {
            _ = &mut stop_rx => None,
            result = tokio::time::timeout(Duration::from_secs(15), accept_viewer(&listener, &viewer_path)) => result.ok().flatten(),
        };
        let Some(ws_stream) = ws_stream else {
            graceful_disconnect_stream(&mut stream).await;
            if generation_flag.load(Ordering::SeqCst) == generation {
                stream_active_flag.store(false, Ordering::SeqCst);
                if let Some(eng) = app_for_cleanup.try_state::<StreamEngine>() {
                    eng.release_mouse_lock_sync(&app_for_cleanup);
                }
            }
            telemetry::record("viewer_attach_failed_or_cancelled", json!({"session_id":generation}));
            let _ = done_tx.send(());
            return;
        };
        telemetry::record("viewer_attached", json!({"session_id":generation}));

        let (mut ws_sink, mut ws_rx) = ws_stream.split();
        // Decouple WebSocket writes into a dedicated writer task so `stream.drive()` NEVER stalls
        // draining incoming UDP video packets while WKWebView flushes TCP frames!
        // Limit buffered media latency and flush after at most eight packets.
        let (ws_tx, mut ws_out_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(24);
        let mut ws_writer = tokio::spawn(async move {
            while let Some(first) = ws_out_rx.recv().await {
                let batch = async {
                    ws_sink.feed(Message::Binary(first.into())).await?;
                    for _ in 0..7 {
                        let Ok(more) = ws_out_rx.try_recv() else { break };
                        ws_sink.feed(Message::Binary(more.into())).await?;
                    }
                    ws_sink.flush().await
                };
                if !matches!(tokio::time::timeout(Duration::from_millis(500), batch).await, Ok(Ok(()))) {
                    break;
                }
            }
            let _ = tokio::time::timeout(Duration::from_millis(100), ws_sink.close()).await;
        });

        let mut stats_tick = tokio::time::interval(Duration::from_secs(1));
        let mut mouse_tick = tokio::time::interval(Duration::from_millis(4));
        mouse_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut esc_tracker = EscHoldTracker::default();
        let mut h264_packer = H264AvccPacker::default();
        let mut waiting_for_idr = false;
        let mut last_idr_request: Option<Instant> = None;
        let mut dropped_video_frames: u64 = 0;
        let mut dropped_audio_packets: u64 = 0;
        let mut video_recovery_requests: u64 = 0;
        let mut keyboard_packets: u64 = 0;
        let mut last_metrics_log = Instant::now();
        let is_h264_stream = codec_for_stats == "H264";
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
                    graceful_disconnect_stream(&mut stream).await;
                    break;
                }
                Some((is_down, vk, mods)) = tap_key_rx.recv() => {
                    keyboard_packets += 1;
                    let _ = stream.send_input(ClientInputEvent::Keyboard {
                        action: if is_down { KeyAction::Down } else { KeyAction::Up },
                        flags: KeyFlags::empty(),
                        key_code: KeyCode(vk),
                        modifiers: KeyModifiers::from_bits_truncate(mods as i8),
                    });
                }
                _ = mouse_tick.tick() => {
                    let is_locked = mouse_locked_flag.load(Ordering::Relaxed);
                    #[cfg(target_os = "macos")]
                    if is_locked {
                        let (dx, dy) = macos_cursor::drain_delta();
                        if dx != 0 || dy != 0 {
                            let _ = stream.send_input(ClientInputEvent::MouseMoveRelative {
                                delta_x: dx.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                                delta_y: dy.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                            });
                        }
                    }
                    // OS-level physical Esc key polling (immune to WKWebView cancelOperation/IME):
                    // Hold Esc continuously for 3 seconds to unlock Game Mouse back to Office mode.
                    let esc_down = is_locked && is_physical_escape_down();
                    match esc_tracker.update(is_locked, esc_down, Instant::now()) {
                        EscHoldAction::None => {}
                        EscHoldAction::EmitHint { holding, elapsed_ms } => {
                            let _ = app_for_cleanup.emit(
                                "stream-esc-hold",
                                EscHoldEvent {
                                    holding,
                                    elapsed_ms,
                                    target_ms: ESC_HOLD_UNLOCK_MS,
                                },
                            );
                        }
                        EscHoldAction::UnlockNow => {
                            let _ = app_for_cleanup.emit(
                                "stream-esc-hold",
                                EscHoldEvent {
                                    holding: false,
                                    elapsed_ms: ESC_HOLD_UNLOCK_MS,
                                    target_ms: ESC_HOLD_UNLOCK_MS,
                                },
                            );
                            // Ensure remote Windows does not see a stuck Esc key
                            let _ = stream.send_input(ClientInputEvent::Keyboard {
                                action: KeyAction::Up,
                                flags: KeyFlags::empty(),
                                key_code: KeyCode(0x1b),
                                modifiers: KeyModifiers::empty(),
                            });
                            if let Some(eng) = app_for_cleanup.try_state::<StreamEngine>() {
                                eng.release_mouse_lock_sync(&app_for_cleanup);
                            }
                        }
                    }
                }
                _ = stats_tick.tick() => {
                    let kbps = (bytes_sec * 8) / 1000;
                    let (rtt_ms, jitter_ms) = stream.estimated_rtt().ok()
                        .map(|r| (Some(r.rtt.as_secs_f64() * 1000.0), Some(r.rtt_variance.as_secs_f64() * 1000.0)))
                        .unwrap_or((None, None));
                    let stats = json!({
                        "fps": frame_count_sec,
                        "kbps": kbps,
                        "hostLatencyMs": (last_host_latency_ms * 10.0).round() / 10.0,
                        "networkRttMs": rtt_ms,
                        "networkJitterMs": jitter_ms,
                        "videoRecoveryRequests": video_recovery_requests,
                        "codec": codec_for_stats,
                        "droppedVideoFrames": dropped_video_frames,
                        "uptimeSec": start_instant.elapsed().as_secs(),
                    }).to_string();
                    let mut pkt = Vec::with_capacity(1 + stats.len());
                    pkt.push(WS_MSG_STATS);
                    pkt.extend_from_slice(stats.as_bytes());
                    if matches!(
                        ws_tx.try_send(pkt),
                        Err(tokio::sync::mpsc::error::TrySendError::Closed(_))
                    ) {
                        graceful_disconnect_stream(&mut stream).await;
                        break;
                    }
                    if last_metrics_log.elapsed() >= Duration::from_secs(5) {
                        telemetry::record("stream_metrics", json!({
                            "session_id": generation,
                            "received_fps": frame_count_sec,
                            "kbps": kbps,
                            "host_processing_ms": last_host_latency_ms,
                            "network_rtt_ms": rtt_ms,
                            "network_jitter_ms": jitter_ms,
                            "video_recovery_requests": video_recovery_requests,
                            "dropped_video_frames": dropped_video_frames,
                            "dropped_audio_packets": dropped_audio_packets,
                            "media_queue_depth": ws_tx.max_capacity() - ws_tx.capacity()
                        }));
                        last_metrics_log = Instant::now();
                    }
                    frame_count_sec = 0;
                    bytes_sec = 0;
                }
                ws_msg = ws_rx.next() => {
                    match ws_msg {
                        Some(Ok(Message::Binary(data))) => {
                            if data.len() >= 5 && data[0] == WS_IN_KEY {
                                keyboard_packets += 1;
                            }
                            if handle_ws_input_packet(&mut stream, &data) {
                                graceful_disconnect_stream(&mut stream).await;
                                break;
                            }
                        }
                        Some(Ok(Message::Close(_))) | None | Some(Err(_)) => {
                            graceful_disconnect_stream(&mut stream).await;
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
                            let ts_us = frame.metadata.timestamp.as_micros() as u64;

                            let (cfg, pkt) = if is_h264_stream {
                                let slices: Vec<&[u8]> =
                                    frame.buffers.iter().map(|b| b.data.as_ref()).collect();
                                h264_packer.pack_slices(&slices, is_key, ts_us, total_payload)
                            } else {
                                let mut pkt = Vec::with_capacity(10 + total_payload);
                                pkt.push(WS_MSG_VIDEO);
                                pkt.push(if is_key { 1 } else { 0 });
                                pkt.extend_from_slice(&ts_us.to_le_bytes());
                                for buf in &frame.buffers {
                                    pkt.extend_from_slice(&buf.data);
                                }
                                (None, Some(pkt))
                            };
                            // A lost delta invalidates subsequent references. Resume at an IDR,
                            // enqueuing changed H.264 config and its frame atomically.
                            if waiting_for_idr && !is_key {
                                h264_packer.config_emitted = false;
                                dropped_video_frames += u64::from(pkt.is_some());
                            } else {
                                let has_frame = pkt.is_some();
                                match try_enqueue_video(&ws_tx, cfg, pkt) {
                                    Ok(()) => {
                                        if is_key && has_frame {
                                            waiting_for_idr = false;
                                            last_idr_request = None;
                                        }
                                    }
                                    Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                                        graceful_disconnect_stream(&mut stream).await;
                                        break;
                                    }
                                    Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                                        h264_packer.config_emitted = false;
                                        waiting_for_idr = true;
                                        dropped_video_frames += u64::from(has_frame);
                                    }
                                }
                            }
                            if waiting_for_idr && last_idr_request
                                .map(|t| t.elapsed() >= Duration::from_millis(300))
                                .unwrap_or(true)
                            {
                                let _ = stream.send_raw(ControlPacket::RequestIdr);
                                last_idr_request = Some(Instant::now());
                            }
                        }
                        MoonlightStreamEvent::Audio(AudioStreamEvent::OnFrame(frame)) => {
                            let raw: &[u8] = frame.buffer.as_ref();
                            let mut pkt = Vec::with_capacity(9 + raw.len());
                            pkt.push(WS_MSG_AUDIO);
                            let ts_us = start_instant.elapsed().as_micros() as u64;
                            pkt.extend_from_slice(&ts_us.to_le_bytes());
                            pkt.extend_from_slice(raw);
                            match ws_tx.try_send(pkt) {
                                Ok(()) => {}
                                Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => dropped_audio_packets += 1,
                                Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                                    graceful_disconnect_stream(&mut stream).await;
                                    break;
                                }
                            }
                        }
                        MoonlightStreamEvent::Video(VideoStreamEvent::SignalIdr) => {
                            video_recovery_requests += 1;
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
        telemetry::record("stream_worker_ended", json!({"session_id":generation,"uptime_sec":start_instant.elapsed().as_secs(),"dropped_video_frames":dropped_video_frames,"dropped_audio_packets":dropped_audio_packets,"keyboard_packets":keyboard_packets}));
        drop(ws_tx);
        if tokio::time::timeout(Duration::from_millis(200), &mut ws_writer).await.is_err() {
            ws_writer.abort();
            let _ = ws_writer.await;
        }
        // A stale worker must never clear the newer session or release its lock.
        if generation_flag.load(Ordering::SeqCst) == generation {
            stream_active_flag.store(false, Ordering::SeqCst);
            let _ = app_for_cleanup.emit(
                "stream-esc-hold",
                EscHoldEvent { holding: false, elapsed_ms: 0, target_ms: ESC_HOLD_UNLOCK_MS },
            );
            if let Some(eng) = app_for_cleanup.try_state::<StreamEngine>() {
                eng.release_mouse_lock_sync(&app_for_cleanup);
            }
        }
        let _ = done_tx.send(());
    });

    connect_timings.total_ms = connect_started.elapsed().as_millis() as u64;
    telemetry::record("connect_ready", json!({"session_id": generation, "timings_ms": &connect_timings, "via_tsnet": via_tsnet, "codec": &codec_str}));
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
        network_limited,
        effective_bitrate_kbps: bitrate,
        connect_timings,
        session_id: generation,
    })
}

async fn accept_viewer(
    listener: &TcpListener,
    expected_path: &str,
) -> Option<tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>> {
    loop {
        let (tcp, _) = listener.accept().await.ok()?;
        let _ = tcp.set_nodelay(true);
        let upgrade = tokio_tungstenite::accept_hdr_async(tcp, |req: &Request, res: Response| {
            if req.uri().path() == expected_path {
                Ok(res)
            } else {
                let mut denied = ErrorResponse::new(Some("Invalid viewer".into()));
                *denied.status_mut() = tokio_tungstenite::tungstenite::http::StatusCode::FORBIDDEN;
                Err(denied)
            }
        });
        // An untrusted local client cannot hold the viewer socket indefinitely.
        if let Ok(Ok(ws)) = tokio::time::timeout(Duration::from_secs(2), upgrade).await {
            return Some(ws);
        }
    }
}

fn try_enqueue_video(
    tx: &tokio::sync::mpsc::Sender<Vec<u8>>,
    config: Option<Vec<u8>>,
    frame: Option<Vec<u8>>,
) -> Result<(), tokio::sync::mpsc::error::TrySendError<()>> {
    let count = usize::from(config.is_some()) + usize::from(frame.is_some());
    if count == 0 { return Ok(()); }
    let permits = tx.try_reserve_many(count)?;
    for (permit, packet) in permits.zip(config.into_iter().chain(frame)) {
        permit.send(packet);
    }
    Ok(())
}

/// Native Rust Annex-B -> AVCC H.264 packer:
/// Eliminates ~7 MB/s JS byte-by-byte Annex-B scanning at 120fps and only emits
/// `WS_MSG_H264_CONFIG` when SPS/PPS bytes actually change.
#[derive(Default)]
struct H264AvccPacker {
    last_sps: Vec<u8>,
    last_pps: Vec<u8>,
    config_emitted: bool,
}

impl H264AvccPacker {
    fn pack_slices(&mut self, slices: &[&[u8]], is_key: bool, ts_us: u64, hint: usize) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
        let mut sps_changed = false;
        let mut pkt = Vec::with_capacity(10 + hint + 32);
        pkt.push(WS_MSG_VIDEO);
        pkt.push(if is_key { 1 } else { 0 });
        pkt.extend_from_slice(&ts_us.to_le_bytes());
        let header_len = pkt.len();

        for chunk in slices {
            for nalu in split_annex_b_nalus(chunk) {
                if nalu.is_empty() {
                    continue;
                }
                let nal_type = nalu[0] & 0x1f;
                match nal_type {
                    7 => {
                        if self.last_sps.as_slice() != nalu {
                            self.last_sps.clear();
                            self.last_sps.extend_from_slice(nalu);
                            sps_changed = true;
                        }
                    }
                    8 => {
                        if self.last_pps.as_slice() != nalu {
                            self.last_pps.clear();
                            self.last_pps.extend_from_slice(nalu);
                            sps_changed = true;
                        }
                    }
                    9 => {} // AUD not needed in AVCC
                    _ => {
                        pkt.extend_from_slice(&(nalu.len() as u32).to_be_bytes());
                        pkt.extend_from_slice(nalu);
                    }
                }
            }
        }

        let cfg_pkt = if (!self.config_emitted || sps_changed)
            && !self.last_sps.is_empty()
            && !self.last_pps.is_empty()
        {
            self.config_emitted = true;
            Some(build_h264_config_packet(&self.last_sps, &self.last_pps))
        } else {
            None
        };

        let frame_pkt = if pkt.len() > header_len { Some(pkt) } else { None };
        (cfg_pkt, frame_pkt)
    }
}

fn split_annex_b_nalus(data: &[u8]) -> Vec<&[u8]> {
    let mut nalus = Vec::new();
    let len = data.len();
    let mut i = 0;
    let mut start: Option<usize> = None;

    while i < len {
        let sc_len = if i + 3 < len && data[i] == 0 && data[i + 1] == 0 {
            if data[i + 2] == 1 {
                3
            } else if data[i + 2] == 0 && data[i + 3] == 1 {
                4
            } else {
                0
            }
        } else if i + 2 < len && data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            3
        } else {
            0
        };

        if sc_len > 0 {
            if let Some(s) = start {
                if i > s {
                    nalus.push(&data[s..i]);
                }
            }
            i += sc_len;
            start = Some(i);
        } else {
            i += 1;
        }
    }

    if let Some(s) = start {
        if s < len {
            nalus.push(&data[s..len]);
        }
    } else if !data.is_empty() {
        nalus.push(data);
    }
    nalus
}

fn build_h264_config_packet(sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let profile = *sps.get(1).unwrap_or(&0x64);
    let compat = *sps.get(2).unwrap_or(&0x00);
    let level = *sps.get(3).unwrap_or(&0x33);
    let codec = format!("avc1.{:02x}{:02x}{:02x}", profile, compat, level);
    let codec_bytes = codec.as_bytes();

    let mut avcc = Vec::with_capacity(11 + sps.len() + pps.len());
    avcc.push(1);
    avcc.push(profile);
    avcc.push(compat);
    avcc.push(level);
    avcc.push(0xff);
    avcc.push(0xe1);
    avcc.extend_from_slice(&(sps.len() as u16).to_be_bytes());
    avcc.extend_from_slice(sps);
    avcc.push(1);
    avcc.extend_from_slice(&(pps.len() as u16).to_be_bytes());
    avcc.extend_from_slice(pps);

    let mut pkt = Vec::with_capacity(2 + codec_bytes.len() + avcc.len());
    pkt.push(WS_MSG_H264_CONFIG);
    pkt.push(codec_bytes.len() as u8);
    pkt.extend_from_slice(codec_bytes);
    pkt.extend_from_slice(&avcc);
    pkt
}

/// Sans-IO `stream.disconnect()` only queues an ENet Disconnect packet in memory.
/// We MUST keep pumping `stream.drive().await` until the packet is flushed over UDP
/// and acknowledged (`!stream.is_alive()` or `ControlStreamEvent::Disconnect`),
/// otherwise Apollo/Sunshine never receives the disconnect and can deadlock on `/cancel`.
async fn graceful_disconnect_stream(stream: &mut moonlight_common::tokio::MoonlightStream) {
    let _ = stream.disconnect();
    let deadline = Instant::now() + Duration::from_millis(1200);
    while stream.is_alive() && Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(remaining, stream.drive()).await {
            Ok(Ok(MoonlightStreamEvent::Control(ControlStreamEvent::Disconnect))) => break,
            Ok(Ok(_)) => continue,
            Ok(Err(_)) | Err(_) => break,
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn test_ping(samples: &[(&str, Option<f64>)]) -> PingResult {
        PingResult { target: "test".into(), ok: true, is_direct: true, summary: String::new(), avg_latency_ms: None,
            hops: samples.iter().map(|(mode, ms)| crate::models::PingHop {
                line: String::new(), mode: (*mode).into(), via: String::new(), latency_ms: *ms
            }).collect(), raw_output: String::new() }
    }

    #[test]
    fn tsnet_path_classification_keeps_lan_and_caps_wan() {
        let lan = test_ping(&[("direct",Some(0.4)),("direct",Some(0.5)),("direct",Some(1.0))]);
        assert!(path_profile(Some(&lan)).local);
        let wan = test_ping(&[("direct",Some(65.2)),("direct",Some(70.7)),("direct",Some(84.6))]);
        assert_eq!(path_profile(Some(&wan)).max_bitrate_kbps, 10000);
        assert_eq!(path_profile(Some(&wan)).max_fps, 60);
        let jitter = test_ping(&[("direct",Some(820.1)),("direct",Some(55.2)),("direct",Some(116.6))]);
        assert_eq!(path_profile(Some(&jitter)).max_bitrate_kbps, 6000);
        let relay = test_ping(&[("derp",Some(30.0)),("direct",Some(10.0)),("error",None)]);
        assert_eq!(path_profile(Some(&relay)).max_bitrate_kbps, 5000);
        assert!(!path_profile(None).local);
        assert_eq!(path_profile(None).max_bitrate_kbps, 8000);
    }

    #[tokio::test]
    async fn viewer_rejects_wrong_key_then_accepts_expected_route() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            tokio::time::timeout(Duration::from_secs(5), accept_viewer(&listener, "/expected"))
                .await.unwrap().unwrap()
        });
        let wrong = tokio_tungstenite::connect_async(format!("ws://{addr}/wrong")).await;
        assert!(wrong.is_err());
        let right = tokio_tungstenite::connect_async(format!("ws://{addr}/expected")).await;
        assert!(right.is_ok());
        let _accepted = server.await.unwrap();
    }

    #[test]
    fn video_queue_enqueue_is_atomic_when_config_and_frame_do_not_fit() {
        let (tx, mut rx) = tokio::sync::mpsc::channel(2);
        tx.try_send(vec![99]).unwrap();
        assert!(matches!(try_enqueue_video(&tx, Some(vec![4]), Some(vec![1])), Err(tokio::sync::mpsc::error::TrySendError::Full(_))));
        assert_eq!(rx.try_recv().unwrap(), vec![99]);
        assert!(rx.try_recv().is_err());
        try_enqueue_video(&tx, Some(vec![4]), Some(vec![1])).unwrap();
        assert_eq!(rx.try_recv().unwrap(), vec![4]);
        assert_eq!(rx.try_recv().unwrap(), vec![1]);
    }

    #[test]
    fn host_operations_do_not_overlap_or_replace_active_stream() {
        let eng = StreamEngine::new();
        let guard = eng.try_host_operation().unwrap();
        assert!(eng.try_host_operation().is_err());
        drop(guard);
        eng.stream_active.store(true, Ordering::SeqCst);
        assert!(eng.try_host_operation().is_err());
        eng.stream_active.store(false, Ordering::SeqCst);
        assert!(eng.try_host_operation().is_ok());
    }

    #[test]
    fn mouse_lock_flag_defaults_unlocked_and_is_idempotent() {
        let eng = StreamEngine::new();
        assert!(!eng.mouse_lock_flag().load(Ordering::SeqCst));
        assert!(!eng.mouse_lock_flag().swap(false, Ordering::SeqCst));
        assert!(!eng.mouse_lock_flag().swap(true, Ordering::SeqCst));
        assert!(eng.mouse_lock_flag().swap(true, Ordering::SeqCst));
        assert!(eng.mouse_lock_flag().swap(false, Ordering::SeqCst));
        assert!(!eng.mouse_lock_flag().load(Ordering::SeqCst));
    }

    #[test]
    fn esc_hold_tracker_requires_continuous_3s_hold_and_cancels_on_early_release() {
        let mut tracker = EscHoldTracker::default();
        let t0 = Instant::now();
        // Quick tap (< 200ms) never flashes hint or unlocks
        assert_eq!(tracker.update(true, true, t0), EscHoldAction::None);
        assert_eq!(
            tracker.update(true, true, t0 + Duration::from_millis(120)),
            EscHoldAction::None
        );
        assert_eq!(
            tracker.update(true, false, t0 + Duration::from_millis(150)),
            EscHoldAction::None
        );

        // Hold >= 200ms shows hint, release at 1500ms hides hint without unlocking
        let t1 = t0 + Duration::from_millis(500);
        assert_eq!(tracker.update(true, true, t1), EscHoldAction::None);
        assert_eq!(
            tracker.update(true, true, t1 + Duration::from_millis(250)),
            EscHoldAction::EmitHint {
                holding: true,
                elapsed_ms: 250
            }
        );
        assert_eq!(
            tracker.update(true, false, t1 + Duration::from_millis(1500)),
            EscHoldAction::EmitHint {
                holding: false,
                elapsed_ms: 0
            }
        );

        // Continuous 3000ms hold unlocks cleanly
        let t2 = t1 + Duration::from_millis(2000);
        assert_eq!(tracker.update(true, true, t2), EscHoldAction::None);
        assert_eq!(
            tracker.update(true, true, t2 + Duration::from_millis(2999)),
            EscHoldAction::EmitHint {
                holding: true,
                elapsed_ms: 2999
            }
        );
        assert_eq!(
            tracker.update(true, true, t2 + Duration::from_millis(3000)),
            EscHoldAction::UnlockNow
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_hotkey_filter_blocks_cmd_tab_but_preserves_esc_and_unlock_chord() {
        const CMD: u64 = 0x0010_0000;
        const CTRL: u64 = 0x0004_0000;
        const OPT: u64 = 0x0008_0000;
        const SHIFT: u64 = 0x0002_0000;

        assert!(macos_cursor::should_swallow_macos_hotkey(48, CMD)); // Cmd+Tab
        assert!(macos_cursor::should_swallow_macos_hotkey(4, CMD));  // Cmd+H
        assert!(macos_cursor::should_swallow_macos_hotkey(12, CMD)); // Cmd+Q
        assert!(macos_cursor::should_swallow_macos_hotkey(49, CMD)); // Cmd+Space
        assert!(macos_cursor::should_swallow_macos_hotkey(21, CMD | SHIFT)); // Cmd+Shift+4 Screenshot
        assert!(macos_cursor::should_swallow_macos_hotkey(20, CMD | SHIFT)); // Cmd+Shift+3 Screenshot
        assert!(macos_cursor::should_swallow_macos_hotkey(0, OPT)); // Option+A (Snipaste!)
        assert!(macos_cursor::should_swallow_macos_hotkey(122, 0)); // F1 (Snipaste default!)
        assert!(macos_cursor::should_swallow_macos_hotkey(0, CTRL | CMD)); // Ctrl+Cmd+A (WeChat!)
        assert!(macos_cursor::should_swallow_macos_hotkey(124, CTRL)); // Ctrl+Right (Spaces)
        assert!(macos_cursor::should_swallow_macos_hotkey(103, 0)); // F11 Show Desktop
        assert!(macos_cursor::should_swallow_macos_hotkey(13, 0)); // 'W' routed straight to Windows
        assert_eq!(macos_cursor::mac_keycode_to_win_vk(21), Some(0x34)); // '4'
        assert_eq!(macos_cursor::mac_keycode_to_win_vk(122), Some(0x70)); // F1
        assert_eq!(macos_cursor::mac_keycode_to_win_vk(0), Some(0x41)); // 'A'

        assert!(!macos_cursor::should_swallow_macos_hotkey(53, 0)); // Esc preserved
        assert!(!macos_cursor::should_swallow_macos_hotkey(46, CTRL | OPT)); // Ctrl+Opt+M unlock
        assert!(!macos_cursor::should_swallow_macos_hotkey(12, CTRL | OPT | SHIFT)); // Ctrl+Opt+Shift+Q exit
    }

    #[test]
    fn h264_avcc_packer_emits_config_once_and_packs_length_prefixed_nalus() {
        let mut packer = H264AvccPacker::default();
        let sps_pps_idr: &[u8] = &[
            0, 0, 0, 1, 0x67, 0x64, 0x00, 0x33, // SPS
            0, 0, 0, 1, 0x68, 0xee, 0x3c, 0x80, // PPS
            0, 0, 0, 1, 0x65, 0x88, 0x84,       // IDR slice (3 bytes)
        ];
        let (cfg1, frame1) = packer.pack_slices(&[sps_pps_idr], true, 1000, sps_pps_idr.len());
        let cfg1 = cfg1.expect("first IDR must emit H264 config packet");
        assert_eq!(cfg1[0], WS_MSG_H264_CONFIG);
        let codec_len = cfg1[1] as usize;
        assert_eq!(&cfg1[2..2 + codec_len], b"avc1.640033");

        let frame1 = frame1.expect("first IDR must emit video packet");
        assert_eq!(frame1[0], WS_MSG_VIDEO);
        assert_eq!(frame1[1], 1);
        assert_eq!(&frame1[10..14], &3u32.to_be_bytes());
        assert_eq!(&frame1[14..17], &[0x65, 0x88, 0x84]);

        // Second IDR with identical SPS/PPS MUST NOT re-emit config packet (prevents VideoToolbox stall!)
        let (cfg2, frame2) = packer.pack_slices(&[sps_pps_idr], true, 2000, sps_pps_idr.len());
        assert!(cfg2.is_none());
        assert!(frame2.is_some());
    }
}
