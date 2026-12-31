use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::{mpsc::{self, SyncSender}, OnceLock},
};

static WRITER: OnceLock<SyncSender<String>> = OnceLock::new();
const MAX_BYTES: u64 = 2 * 1024 * 1024;

pub fn init(dir: PathBuf) {
    if WRITER.get().is_some() { return; }
    let (tx, rx) = mpsc::sync_channel::<String>(64);
    if WRITER.set(tx).is_err() { return; }
    std::thread::spawn(move || {
        if fs::create_dir_all(&dir).is_err() { return; }
        let path = dir.join("tailstream.jsonl");
        let previous = dir.join("tailstream.previous.jsonl");
        for line in rx {
            if fs::metadata(&path).map(|m| m.len()).unwrap_or(0) >= MAX_BYTES {
                let _ = fs::rename(&path, &previous);
            }
            if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
                let _ = writeln!(file, "{}", line);
            }
        }
    });
}

pub fn record(event: &str, payload: serde_json::Value) {
    if let Some(tx) = WRITER.get() {
        let line = serde_json::json!({
            "time": chrono::Local::now().to_rfc3339(),
            "event": event,
            "data": payload
        }).to_string();
        let _ = tx.try_send(line);
    }
}
