use crate::utils::fs_security::{ensure_private_dir, write_private_file_atomic};
use log::{info, warn};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager};

use super::types::AppSettings;

fn settings_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    if let Err(e) = ensure_private_dir(&dir) {
        return Err(format!("ensure_private_dir failed: {}", e));
    }
    Ok(dir.join("settings.json"))
}

fn load_bundled_preset(app: &AppHandle) -> AppSettings {
    // Tauri bundles ../presets/settings.json into _up_/presets/settings.json
    let search_paths = vec![
        app.path().resolve(
            "../presets/settings.json",
            tauri::path::BaseDirectory::Resource,
        ),
        app.path().resolve(
            "presets/settings.json",
            tauri::path::BaseDirectory::Resource,
        ),
        app.path().resolve(
            "../resources/settings.json",
            tauri::path::BaseDirectory::Resource,
        ),
        app.path()
            .resolve("settings.json", tauri::path::BaseDirectory::Resource),
    ];

    for preset_path in search_paths.into_iter().flatten() {
        if preset_path.exists() {
            if let Ok(content) = fs::read_to_string(&preset_path) {
                if let Ok(settings) = serde_json::from_str::<AppSettings>(&content) {
                    info!(
                        "Loaded bundled HyperYap preset from: {}",
                        preset_path.display()
                    );
                    return settings;
                }
            }
        }
    }

    info!("Bundled preset not found, using defaults");
    AppSettings::default()
}

fn should_deploy_presets_at(
    settings_file: &Path,
    marker_file: &Path,
    current_version: &str,
) -> bool {
    // Never overwrite an existing user settings.json on version upgrades.
    if settings_file.exists() {
        return false;
    }
    match fs::read_to_string(marker_file) {
        Ok(stored_version) => stored_version.trim() != current_version,
        Err(_) => true,
    }
}

fn raw_json_has_api_token(content: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(content)
        .ok()
        .and_then(|v| {
            v.get("api_token")
                .and_then(|t| t.as_str())
                .map(|s| !s.trim().is_empty())
        })
        .unwrap_or(false)
}

fn save_settings_to_path(path: &Path, settings: &AppSettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent).map_err(|e| e.to_string())?;
    }
    let content = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    write_private_file_atomic(path, content.as_bytes()).map_err(|e| e.to_string())
}

fn load_settings_from_dir(
    dir: &Path,
    current_version: &str,
    bundled_preset: impl FnOnce() -> AppSettings,
) -> AppSettings {
    let _ = ensure_private_dir(dir);
    let settings_file = dir.join("settings.json");
    let marker_file = dir.join(".settings-version");

    if should_deploy_presets_at(&settings_file, &marker_file, current_version) {
        info!("New install detected, deploying HyperYap preset settings");
        let mut presets = bundled_preset();
        if presets.api_token.trim().is_empty() {
            presets.api_token = uuid::Uuid::new_v4().to_string();
        }
        let _ = save_settings_to_path(&settings_file, &presets);
        let _ = fs::write(&marker_file, current_version);
        return presets;
    }

    match fs::read_to_string(&settings_file) {
        Ok(content) => {
            let had_persisted_token = raw_json_has_api_token(&content);
            let (mut settings, parse_failed) = match serde_json::from_str::<AppSettings>(&content) {
                Ok(parsed) => (parsed, false),
                Err(e) => {
                    warn!(
                        "Failed to parse settings.json ({}); backing up to settings.json.bak before falling back to defaults",
                        e
                    );
                    let backup_file = dir.join("settings.json.bak");
                    if let Err(backup_err) =
                        write_private_file_atomic(&backup_file, content.as_bytes())
                    {
                        warn!("Failed to write settings.json.bak: {}", backup_err);
                    }
                    (AppSettings::default(), true)
                }
            };
            let mut needs_save = !had_persisted_token || parse_failed;
            if settings.api_token.trim().is_empty() {
                settings.api_token = uuid::Uuid::new_v4().to_string();
                needs_save = true;
            }
            if needs_save {
                let _ = save_settings_to_path(&settings_file, &settings);
            }
            let marker_matches = fs::read_to_string(&marker_file)
                .map(|v| v.trim() == current_version)
                .unwrap_or(false);
            if !marker_matches {
                info!(
                    "Version upgrade detected ({}), preserved existing user settings.json",
                    current_version
                );
                let _ = fs::write(&marker_file, current_version);
            }
            settings
        }
        Err(_) => {
            let mut defaults = bundled_preset();
            if defaults.api_token.trim().is_empty() {
                defaults.api_token = uuid::Uuid::new_v4().to_string();
            }
            let _ = save_settings_to_path(&settings_file, &defaults);
            let _ = fs::write(&marker_file, current_version);
            defaults
        }
    }
}

pub fn load_settings(app: &AppHandle) -> AppSettings {
    let dir = match app.path().app_data_dir() {
        Ok(d) => {
            if ensure_private_dir(&d).is_err() {
                return AppSettings::default();
            }
            d
        }
        Err(_) => return AppSettings::default(),
    };
    load_settings_from_dir(&dir, env!("CARGO_PKG_VERSION"), || load_bundled_preset(app))
}

pub fn save_settings(app: &AppHandle, settings: &AppSettings) -> Result<(), String> {
    let path = settings_path(app)?;
    save_settings_to_path(&path, settings)
}

pub fn remove_dictionary_from_settings(
    app: &AppHandle,
    mut settings: AppSettings,
) -> Result<AppSettings, String> {
    settings.dictionary = Vec::new();
    save_settings(app, &settings)?;
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_temp_settings_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("{}-{}", prefix, uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp settings dir");
        dir
    }

    #[test]
    fn test_fresh_install_deploys_bundled_preset() {
        let dir = make_temp_settings_dir("hyperyap-settings-fresh");
        let preset = AppSettings {
            record_shortcut: "alt+space".to_string(),
            api_token: String::new(),
            ..AppSettings::default()
        };

        let loaded = load_settings_from_dir(&dir, "0.2.0", || preset);
        assert_eq!(loaded.record_shortcut, "alt+space");
        assert!(!loaded.api_token.trim().is_empty());
        assert!(dir.join("settings.json").exists());
        assert_eq!(
            fs::read_to_string(dir.join(".settings-version")).unwrap(),
            "0.2.0"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_version_upgrade_preserves_existing_user_settings() {
        let dir = make_temp_settings_dir("hyperyap-settings-upgrade");
        let existing = AppSettings {
            record_shortcut: "ctrl+alt+r".to_string(),
            mic_id: Some("usb-mic-01".to_string()),
            mic_label: Some("USB Studio Mic".to_string()),
            api_enabled: true,
            api_port: 4899,
            api_token: "user-stable-token-123".to_string(),
            asr_model: "parakeet-tdt-0.6b-v3-int8".to_string(),
            ..AppSettings::default()
        };
        save_settings_to_path(&dir.join("settings.json"), &existing)
            .expect("write existing settings");
        fs::write(dir.join(".settings-version"), "0.1.7").expect("write old version marker");

        assert!(!should_deploy_presets_at(
            &dir.join("settings.json"),
            &dir.join(".settings-version"),
            "0.2.0"
        ));

        let loaded = load_settings_from_dir(&dir, "0.2.0", || {
            panic!("bundled preset must not overwrite existing user settings on upgrade")
        });
        assert_eq!(loaded.record_shortcut, "ctrl+alt+r");
        assert_eq!(loaded.mic_id.as_deref(), Some("usb-mic-01"));
        assert_eq!(loaded.mic_label.as_deref(), Some("USB Studio Mic"));
        assert!(loaded.api_enabled);
        assert_eq!(loaded.api_port, 4899);
        assert_eq!(loaded.api_token, "user-stable-token-123");
        assert_eq!(loaded.asr_model, "parakeet-tdt-0.6b-v3-int8");
        assert_eq!(
            fs::read_to_string(dir.join(".settings-version")).unwrap(),
            "0.2.0"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_legacy_upgrade_backfills_and_persists_stable_api_token() {
        let dir = make_temp_settings_dir("hyperyap-settings-legacy");
        let legacy_json = r#"{
            "record_shortcut": "f9",
            "api_enabled": true,
            "api_port": 4812
        }"#;
        fs::write(dir.join("settings.json"), legacy_json).expect("write legacy settings");
        fs::write(dir.join(".settings-version"), "1.0.11").expect("write legacy version marker");

        let first = load_settings_from_dir(&dir, "0.2.0", AppSettings::default);
        assert_eq!(first.record_shortcut, "f9");
        assert!(first.api_enabled);
        assert_eq!(first.api_port, 4812);
        assert!(!first.api_token.trim().is_empty());

        let second = load_settings_from_dir(&dir, "0.2.0", AppSettings::default);
        assert_eq!(second.api_token, first.api_token);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_corrupt_settings_json_is_backed_up_before_falling_back_to_defaults() {
        let dir = make_temp_settings_dir("hyperyap-settings-corrupt");
        let corrupt_payload = "{ \"api_port\": 4800, broken_json";
        fs::write(dir.join("settings.json"), corrupt_payload).expect("write corrupt settings");
        fs::write(dir.join(".settings-version"), "0.2.0").expect("write version marker");

        let loaded = load_settings_from_dir(&dir, "0.2.0", AppSettings::default);
        assert!(!loaded.api_token.trim().is_empty());

        let backup_path = dir.join("settings.json.bak");
        assert!(backup_path.is_file());
        assert_eq!(fs::read_to_string(&backup_path).unwrap(), corrupt_payload);

        let rewritten: AppSettings =
            serde_json::from_str(&fs::read_to_string(dir.join("settings.json")).unwrap())
                .expect("rewritten settings.json must be valid JSON");
        assert_eq!(rewritten.api_token, loaded.api_token);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            let file_mode = fs::metadata(dir.join("settings.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(dir_mode, 0o700);
            assert_eq!(file_mode, 0o600);
        }

        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
#[path = "settings_hardening_tests.rs"]
mod hardening_tests;
