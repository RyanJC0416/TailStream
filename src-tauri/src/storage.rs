use crate::models::{AppConfig, AppRole, HostEngine, HostProfile};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

pub fn config_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed to resolve app data dir: {}", e))?;
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create app data dir: {}", e))?;
    Ok(dir.join("config.json"))
}

pub fn load_config_from(path: &Path) -> AppConfig {
    if !path.is_file() {
        return AppConfig::default();
    }
    match fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str::<AppConfig>(&raw).unwrap_or_default(),
        Err(_) => AppConfig::default(),
    }
}

pub fn save_config_to(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create parent dir: {}", e))?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("Failed to serialize config: {}", e))?;
    fs::write(&tmp, json).map_err(|e| format!("Failed to write temp config: {}", e))?;
    fs::rename(&tmp, path).map_err(|e| format!("Failed to commit config: {}", e))?;
    Ok(())
}

pub fn load_config(app: &AppHandle) -> Result<AppConfig, String> {
    let path = config_path(app)?;
    Ok(load_config_from(&path))
}

pub fn save_config(app: &AppHandle, cfg: &AppConfig) -> Result<(), String> {
    let path = config_path(app)?;
    save_config_to(&path, cfg)
}

pub fn update_preferences(
    app: &AppHandle,
    language: Option<String>,
    role: Option<AppRole>,
    preferred_engine: Option<HostEngine>,
) -> Result<AppConfig, String> {
    let mut cfg = load_config(app)?;
    if let Some(lang) = language {
        cfg.language = lang;
    }
    if let Some(r) = role {
        cfg.role = r;
    }
    if let Some(eng) = preferred_engine {
        cfg.preferred_engine = eng;
    }
    save_config(app, &cfg)?;
    Ok(cfg)
}

pub fn upsert_host(app: &AppHandle, profile: HostProfile) -> Result<AppConfig, String> {
    let mut cfg = load_config(app)?;
    if let Some(existing) = cfg.hosts.iter_mut().find(|h| h.id == profile.id) {
        *existing = profile;
    } else {
        cfg.hosts.push(profile);
    }
    save_config(app, &cfg)?;
    Ok(cfg)
}

pub fn delete_host(app: &AppHandle, host_id: &str) -> Result<AppConfig, String> {
    let mut cfg = load_config(app)?;
    cfg.hosts.retain(|h| h.id != host_id);
    save_config(app, &cfg)?;
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn round_trips_config_atomically() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("tailstream_test_{}.json", nanos));

        let mut cfg = AppConfig::default();
        cfg.language = "en".to_string();
        cfg.role = AppRole::Dual;
        cfg.hosts.push(HostProfile {
            id: "win-1".to_string(),
            name: "Workstation".to_string(),
            ip: "100.88.1.2".to_string(),
            os: "windows".to_string(),
            engine: HostEngine::Apollo,
            app_name: "Virtual Display".to_string(),
            width: 2560,
            height: 1600,
            fps: 120,
            bitrate_kbps: 45000,
            video_codec: "HEVC".to_string(),
            display_mode: "fullscreen".to_string(),
            api_port: 47990,
            api_username: "admin".to_string(),
            favorite: true,
            notes: "Headless SudoVDA".to_string(),
        });

        save_config_to(&path, &cfg).unwrap();
        let loaded = load_config_from(&path);
        let _ = fs::remove_file(&path);

        assert_eq!(loaded.language, "en");
        assert_eq!(loaded.role, AppRole::Dual);
        assert_eq!(loaded.hosts.len(), 1);
        assert_eq!(loaded.hosts[0].ip, "100.88.1.2");
    }
}
