use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use log::info;
use tauri::{AppHandle, Emitter, Manager};

use super::types::{HyperyapExportData, ImportStrategy, SystemSettings};
use crate::dictionary::Dictionary;
use crate::formatting_rules::types::FormattingSettings;
use crate::llm::types::LLMConnectSettings;
use crate::settings::types::AppSettings;
use crate::utils::fs_security::{is_symlink_or_junction, validate_safe_path};

const MAX_SUPPORTED_VERSION: u32 = 1;
const MAX_LLM_MODES: usize = 4;
const MAX_IMPORT_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MIN_API_PORT: u16 = 1024;

fn validate_extension(file_path: &str) -> Result<(), String> {
    let path = Path::new(file_path);
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("hyperyap") => Ok(()),
        _ => Err("Error: File must have a .hyperyap extension.".to_string()),
    }
}

fn validate_import_path(file_path: &str) -> Result<PathBuf, String> {
    let trimmed = file_path.trim();
    if trimmed.is_empty() {
        return Err("Error: File path must not be empty.".to_string());
    }
    validate_extension(trimmed)?;
    validate_safe_path(trimmed, "import").map_err(|e| format!("Error: {}", e))
}

fn read_bounded_import_file(path: &Path, max_bytes: u64) -> Result<String, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("Error: File not found: {}", path.display()),
        std::io::ErrorKind::PermissionDenied => {
            format!("Error: Permission denied: {}", path.display())
        }
        _ => format!("Error: Failed to stat file: {}", e),
    })?;
    if is_symlink_or_junction(path, &meta) || !meta.is_file() {
        return Err(format!(
            "Error: Refusing symlinked or non-regular import file: {}",
            path.display()
        ));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "Error: Import file exceeds maximum size ({} bytes): {}",
            max_bytes,
            path.display()
        ));
    }

    let file = std::fs::File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("Error: File not found: {}", path.display()),
        std::io::ErrorKind::PermissionDenied => {
            format!("Error: Permission denied: {}", path.display())
        }
        _ => format!("Error: Failed to read file: {}", e),
    })?;
    let opened_meta = file
        .metadata()
        .map_err(|e| format!("Error: Failed to inspect import file: {}", e))?;
    if !opened_meta.is_file() {
        return Err(format!(
            "Error: Refusing non-regular import file: {}",
            path.display()
        ));
    }

    let mut buffer = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buffer)
        .map_err(|e| format!("Error: Failed to read file: {}", e))?;
    if buffer.len() as u64 > max_bytes {
        return Err(format!(
            "Error: Import file exceeds maximum size ({} bytes): {}",
            max_bytes,
            path.display()
        ));
    }

    String::from_utf8(buffer).map_err(|_| "Error: Invalid file format.".to_string())
}

fn load_import_data(file_path: &str) -> Result<HyperyapExportData, String> {
    let path = validate_import_path(file_path)?;
    let content = read_bounded_import_file(&path, MAX_IMPORT_FILE_BYTES)?;
    let data: HyperyapExportData =
        serde_json::from_str(&content).map_err(|_| "Error: Invalid file format.".to_string())?;

    if data.version > MAX_SUPPORTED_VERSION {
        return Err(format!(
            "Error: Unsupported file version ({}). Maximum supported: {}.",
            data.version, MAX_SUPPORTED_VERSION
        ));
    }

    Ok(data)
}

fn validate_api_port(port: u16) -> Result<u16, String> {
    if port < MIN_API_PORT {
        return Err(format!(
            "Error: Invalid api_port ({}); must be between {} and 65535.",
            port, MIN_API_PORT
        ));
    }
    Ok(port)
}

fn apply_imported_system_settings(
    current: &mut AppSettings,
    imported: &SystemSettings,
) -> Result<(), String> {
    let validated_port = validate_api_port(imported.api_port)?;
    current.record_mode = imported.record_mode.clone();
    current.overlay_mode = imported.overlay_mode.clone();
    current.overlay_position = imported.overlay_position.clone();
    // Never silently enable the local HTTP API via profile import; preserve safe default (false)
    // unless the user already enabled it explicitly, while still allowing imports to disable it.
    if !imported.api_enabled {
        current.api_enabled = false;
    }
    current.api_port = validated_port;
    current.copy_to_clipboard = imported.copy_to_clipboard;
    current.paste_method = imported.paste_method.clone();
    current.persist_history = imported.persist_history;
    current.language = imported.language.clone();
    current.sound_enabled = imported.sound_enabled;
    current.log_level = imported.log_level.clone();
    current.show_in_dock = imported.show_in_dock;
    Ok(())
}

fn prepare_llm_connect_settings(
    current: &LLMConnectSettings,
    imported: &LLMConnectSettings,
    strategy: &ImportStrategy,
) -> Result<LLMConnectSettings, String> {
    if !imported.url.trim().is_empty() {
        crate::llm::helpers::validate_url(&imported.url)?;
    }
    if !imported.remote_url.trim().is_empty() {
        crate::llm::helpers::validate_url(&imported.remote_url)?;
    }

    match strategy {
        ImportStrategy::Replace => {
            let mut settings = imported.clone();
            settings.model = String::new();
            settings.prompt = String::new();
            // Never silently acknowledge remote privacy consent when importing external URLs
            if !settings.remote_url.trim().is_empty()
                || !crate::llm::helpers::is_loopback_llm_url(&settings.url)
            {
                settings.remote_privacy_acknowledged = false;
            } else {
                settings.remote_privacy_acknowledged = current.remote_privacy_acknowledged;
            }
            Ok(settings)
        }
        ImportStrategy::Merge => {
            let existing_names: Vec<String> = current
                .modes
                .iter()
                .map(|m| m.name.to_lowercase())
                .collect();

            let mut merged_modes = current.modes.clone();
            for mode in &imported.modes {
                if existing_names.contains(&mode.name.to_lowercase()) {
                    continue;
                }
                if merged_modes.len() >= MAX_LLM_MODES {
                    break;
                }
                merged_modes.push(mode.clone());
            }

            let url = if imported.url.is_empty() {
                current.url.clone()
            } else {
                imported.url.clone()
            };

            let remote_url = if imported.remote_url.is_empty() {
                current.remote_url.clone()
            } else {
                imported.remote_url.clone()
            };

            let remote_changed = !imported.remote_url.is_empty()
                && imported.remote_url.trim() != current.remote_url.trim();
            let non_loopback_local = !crate::llm::helpers::is_loopback_llm_url(&url);
            let remote_privacy_acknowledged = if remote_changed || non_loopback_local {
                false
            } else {
                current.remote_privacy_acknowledged
            };

            let remote_reasoning_effort = if imported.remote_reasoning_effort.is_empty() {
                current.remote_reasoning_effort.clone()
            } else {
                imported.remote_reasoning_effort.clone()
            };

            Ok(LLMConnectSettings {
                url,
                model: current.model.clone(),
                prompt: current.prompt.clone(),
                modes: merged_modes,
                active_mode_index: current.active_mode_index,
                onboarding_completed: imported.onboarding_completed,
                remote_url,
                remote_privacy_acknowledged,
                remote_reasoning_effort,
            })
        }
    }
}

fn category_display_name(key: &str) -> &str {
    match key {
        "settings" => "System Settings",
        "shortcuts" => "Shortcuts",
        "formatting_rules" => "Formatting Rules",
        "llm_connect" => "LLM Connect",
        "dictionary" => "Dictionary",
        _ => key,
    }
}

pub fn execute_import(
    app: &AppHandle,
    file_path: &str,
    strategy: &ImportStrategy,
) -> Result<String, String> {
    let data = load_import_data(file_path)?;

    let mut imported_categories: Vec<&str> = Vec::new();

    let has_settings = data.categories.settings.is_some();
    let has_shortcuts = data.categories.shortcuts.is_some();

    if has_settings || has_shortcuts {
        let mut current = crate::settings::load_settings(app);

        if let Some(ref s) = data.categories.settings {
            apply_imported_system_settings(&mut current, s)?;
            imported_categories.push("settings");
        }

        if let Some(ref sc) = data.categories.shortcuts {
            current.record_shortcut = sc.record_shortcut.clone();
            current.last_transcript_shortcut = sc.last_transcript_shortcut.clone();
            current.llm_record_shortcut = sc.llm_record_shortcut.clone();
            current.command_shortcut = sc.command_shortcut.clone();
            current.llm_mode_1_shortcut = sc.llm_mode_1_shortcut.clone();
            current.llm_mode_2_shortcut = sc.llm_mode_2_shortcut.clone();
            current.llm_mode_3_shortcut = sc.llm_mode_3_shortcut.clone();
            current.llm_mode_4_shortcut = sc.llm_mode_4_shortcut.clone();
            current.cancel_shortcut = sc.cancel_shortcut.clone();
            imported_categories.push("shortcuts");
        }

        crate::settings::save_settings(app, &current)?;
    }

    if let Some(ref imported) = data.categories.formatting_rules {
        apply_formatting_rules(app, imported, strategy)?;
        imported_categories.push("formatting_rules");
    }

    if let Some(ref imported) = data.categories.llm_connect {
        apply_llm_connect(app, imported, strategy)?;
        imported_categories.push("llm_connect");
    }

    if let Some(ref imported) = data.categories.dictionary {
        apply_dictionary(app, imported, strategy)?;
        imported_categories.push("dictionary");
    }

    // Auto-complete onboarding: importing users are already advanced
    if !imported_categories.is_empty() {
        let mut s = crate::settings::load_settings(app);
        if !s.onboarding.congrats_dismissed {
            s.onboarding.used_home_shortcut = true;
            s.onboarding.transcribed_outside_app = true;
            s.onboarding.added_dictionary_word = true;
            s.onboarding.congrats_dismissed = true;
            let _ = crate::settings::save_settings(app, &s);
        }
    }

    if imported_categories.is_empty() {
        return Ok(
            "Configuration imported successfully.\nNo categories found in file.".to_string(),
        );
    }

    let display_names: Vec<&str> = imported_categories
        .iter()
        .map(|k| category_display_name(k))
        .collect();

    Ok(format!(
        "Configuration imported successfully.\nUpdated: {}.",
        display_names.join(", ")
    ))
}

fn apply_formatting_rules(
    app: &AppHandle,
    imported: &FormattingSettings,
    strategy: &ImportStrategy,
) -> Result<(), String> {
    match strategy {
        ImportStrategy::Replace => {
            crate::formatting_rules::save(app, imported)?;
        }
        ImportStrategy::Merge => {
            let current = crate::formatting_rules::load(app)?;

            let mut merged_rules = current.rules;
            for imported_rule in &imported.rules {
                if let Some(idx) = merged_rules.iter().position(|r| r.id == imported_rule.id) {
                    merged_rules[idx] = imported_rule.clone();
                } else {
                    merged_rules.push(imported_rule.clone());
                }
            }

            let merged = FormattingSettings {
                built_in: imported.built_in.clone(),
                rules: merged_rules,
            };
            crate::formatting_rules::save(app, &merged)?;
        }
    }
    Ok(())
}

fn apply_llm_connect(
    app: &AppHandle,
    imported: &LLMConnectSettings,
    strategy: &ImportStrategy,
) -> Result<(), String> {
    let current = crate::llm::helpers::load_llm_connect_settings(app);
    let settings = prepare_llm_connect_settings(&current, imported, strategy)?;
    if crate::llm::helpers::should_clear_remote_api_key(&current, &settings) {
        crate::llm::helpers::clear_remote_api_key();
    }
    crate::llm::helpers::save_llm_connect_settings(app, &settings)?;
    Ok(())
}

fn apply_dictionary(
    app: &AppHandle,
    imported: &HashMap<String, Vec<String>>,
    strategy: &ImportStrategy,
) -> Result<(), String> {
    match strategy {
        ImportStrategy::Replace => {
            crate::dictionary::store::save(app, imported)?;
        }
        ImportStrategy::Merge => {
            let current = crate::dictionary::store::load(app)?;
            let merged = merge_dictionaries(&current, imported);
            crate::dictionary::store::save(app, &merged)?;
        }
    }
    Ok(())
}

fn merge_dictionaries(
    current: &HashMap<String, Vec<String>>,
    imported: &HashMap<String, Vec<String>>,
) -> HashMap<String, Vec<String>> {
    let mut merged = current.clone();

    for (word, languages) in imported {
        let existing_key = merged
            .keys()
            .find(|k| k.eq_ignore_ascii_case(word))
            .cloned();

        match existing_key {
            Some(key) => {
                if let Some(existing_langs) = merged.get_mut(&key) {
                    for lang in languages {
                        if !existing_langs.iter().any(|l| l == lang) {
                            existing_langs.push(lang.clone());
                        }
                    }
                }
            }
            None => {
                merged.insert(word.clone(), languages.clone());
            }
        }
    }

    merged
}

pub fn apply_hot_reload_side_effects(app: &AppHandle) {
    crate::shortcuts::init_shortcuts(app.clone());

    let settings = crate::settings::load_settings(app);

    if settings.overlay_mode.as_str() == "always" {
        crate::overlay::overlay::show_recording_overlay(app);
    } else {
        crate::overlay::overlay::hide_recording_overlay(app);
    }

    crate::overlay::overlay::update_overlay_position(app);

    if let Ok(level) = settings.log_level.parse::<log::LevelFilter>() {
        log::set_max_level(level);
    }

    let llm_settings = crate::llm::helpers::load_llm_connect_settings(app);
    let _ = app.emit("llm-settings-updated", &llm_settings);

    crate::llm::helpers::restart_wake_word_if_active(app);

    match crate::dictionary::store::load(app) {
        Ok(dict) => {
            let dictionary_state = app.state::<Dictionary>();
            dictionary_state.set(dict);
            let _ = app.emit("dictionary:updated", ());
        }
        Err(e) => {
            log::error!("Failed to reload dictionary after CLI import: {}", e);
        }
    }

    let _ = app.emit("config-imported", ());

    info!("Hot-reload side effects applied after CLI import");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_extension_valid() {
        assert!(validate_extension("/tmp/config.hyperyap").is_ok());
        assert!(validate_extension("C:\\config\\standard.hyperyap").is_ok());
    }

    #[test]
    fn test_validate_extension_invalid() {
        let result = validate_extension("/tmp/config.json");
        assert!(result.is_err());
        assert!(result
            .unwrap_err()
            .contains("File must have a .hyperyap extension"));
    }

    #[test]
    fn test_validate_extension_no_extension() {
        let result = validate_extension("/tmp/config");
        assert!(result.is_err());
    }

    #[test]
    fn test_merge_dictionaries_new_word() {
        let mut current = HashMap::new();
        current.insert("Kubernetes".to_string(), vec!["english".to_string()]);

        let mut imported = HashMap::new();
        imported.insert("Docker".to_string(), vec!["english".to_string()]);

        let merged = merge_dictionaries(&current, &imported);
        assert_eq!(merged.len(), 2);
        assert!(merged.contains_key("Kubernetes"));
        assert!(merged.contains_key("Docker"));
    }

    #[test]
    fn test_merge_dictionaries_case_insensitive_union() {
        let mut current = HashMap::new();
        current.insert("Kubernetes".to_string(), vec!["english".to_string()]);

        let mut imported = HashMap::new();
        imported.insert("kubernetes".to_string(), vec!["french".to_string()]);

        let merged = merge_dictionaries(&current, &imported);
        assert_eq!(merged.len(), 1);
        let (_, langs) = merged.iter().next().unwrap();
        assert!(langs.contains(&"english".to_string()));
        assert!(langs.contains(&"french".to_string()));
    }

    #[test]
    fn test_merge_dictionaries_no_duplicate_languages() {
        let mut current = HashMap::new();
        current.insert(
            "Test".to_string(),
            vec!["english".to_string(), "french".to_string()],
        );

        let mut imported = HashMap::new();
        imported.insert("test".to_string(), vec!["english".to_string()]);

        let merged = merge_dictionaries(&current, &imported);
        assert_eq!(merged.len(), 1);
        let (_, langs) = merged.iter().next().unwrap();
        assert_eq!(langs.len(), 2);
    }

    #[test]
    fn test_merge_dictionaries_empty_current() {
        let current = HashMap::new();
        let mut imported = HashMap::new();
        imported.insert("Docker".to_string(), vec!["english".to_string()]);

        let merged = merge_dictionaries(&current, &imported);
        assert_eq!(merged.len(), 1);
        assert!(merged.contains_key("Docker"));
    }

    #[test]
    fn test_merge_dictionaries_empty_imported() {
        let mut current = HashMap::new();
        current.insert("Kubernetes".to_string(), vec!["english".to_string()]);
        let imported = HashMap::new();

        let merged = merge_dictionaries(&current, &imported);
        assert_eq!(merged.len(), 1);
        assert!(merged.contains_key("Kubernetes"));
    }

    #[test]
    fn test_category_display_name() {
        assert_eq!(category_display_name("settings"), "System Settings");
        assert_eq!(category_display_name("shortcuts"), "Shortcuts");
        assert_eq!(
            category_display_name("formatting_rules"),
            "Formatting Rules"
        );
        assert_eq!(category_display_name("llm_connect"), "LLM Connect");
        assert_eq!(category_display_name("dictionary"), "Dictionary");
        assert_eq!(category_display_name("unknown"), "unknown");
    }

    fn make_temp_test_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("{}-{}", prefix, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[cfg(unix)]
    fn create_file_symlink(original: &Path, link: &Path) -> std::io::Result<()> {
        std::os::unix::fs::symlink(original, link)
    }

    #[cfg(windows)]
    fn create_file_symlink(original: &Path, link: &Path) -> std::io::Result<()> {
        std::os::windows::fs::symlink_file(original, link)
    }

    #[cfg(unix)]
    fn create_dir_symlink(original: &Path, link: &Path) -> std::io::Result<()> {
        std::os::unix::fs::symlink(original, link)
    }

    #[cfg(windows)]
    fn create_dir_symlink(original: &Path, link: &Path) -> std::io::Result<()> {
        std::os::windows::fs::symlink_dir(original, link)
    }

    #[test]
    fn test_validate_import_path_rejects_parent_traversal() {
        let err = validate_import_path("/tmp/../etc/config.hyperyap").unwrap_err();
        assert!(err.contains("path traversal"));
    }

    #[test]
    fn test_load_import_data_rejects_oversized_file() {
        let dir = make_temp_test_dir("hyperyap-import-size");
        let path = dir.join("oversized.hyperyap");
        let payload = vec![b' '; (MAX_IMPORT_FILE_BYTES as usize) + 1];
        std::fs::write(&path, payload).expect("write oversized file");

        let err = load_import_data(&path.to_string_lossy())
            .err()
            .expect("expected oversized error");
        assert!(err.contains("exceeds maximum size"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_import_data_rejects_invalid_json() {
        let dir = make_temp_test_dir("hyperyap-import-json");
        let path = dir.join("broken.hyperyap");
        std::fs::write(&path, "{not valid json").expect("write invalid json");

        let err = load_import_data(&path.to_string_lossy())
            .err()
            .expect("expected oversized error");
        assert!(err.contains("Invalid file format"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_import_data_rejects_file_and_ancestor_symlinks() {
        let dir = make_temp_test_dir("hyperyap-import-symlink");
        let real_dir = dir.join("real");
        std::fs::create_dir_all(&real_dir).expect("create real dir");
        let real_file = real_dir.join("valid.hyperyap");
        std::fs::write(
            &real_file,
            r#"{"version":1,"app_version":"0.2.0","exported_at":"2026-12-02","categories":{}}"#,
        )
        .expect("write valid import file");

        // File symlink test
        let file_link = dir.join("linked.hyperyap");
        match create_file_symlink(&real_file, &file_link) {
            Ok(()) => {
                let err = load_import_data(&file_link.to_string_lossy())
                    .err()
                    .expect("expected file symlink error");
                assert!(err.contains("symlink"));
            }
            Err(e) if e.raw_os_error() == Some(1314) => {
                // Windows without Developer Mode / SeCreateSymbolicLinkPrivilege
            }
            Err(e) => panic!("unexpected symlink_file error: {}", e),
        }

        // Ancestor directory symlink test
        let dir_link = dir.join("linked-dir");
        match create_dir_symlink(&real_dir, &dir_link) {
            Ok(()) => {
                let nested = dir_link.join("valid.hyperyap");
                let err = load_import_data(&nested.to_string_lossy())
                    .err()
                    .expect("expected ancestor symlink error");
                assert!(err.contains("symlink"));
            }
            Err(e) if e.raw_os_error() == Some(1314) => {
                // Windows without Developer Mode / SeCreateSymbolicLinkPrivilege
            }
            Err(e) => panic!("unexpected symlink_dir error: {}", e),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_validate_api_port_bounds() {
        assert!(validate_api_port(0).is_err());
        assert!(validate_api_port(80).is_err());
        assert!(validate_api_port(1023).is_err());
        assert_eq!(validate_api_port(1024).unwrap(), 1024);
        assert_eq!(validate_api_port(4800).unwrap(), 4800);
        assert_eq!(validate_api_port(65535).unwrap(), 65535);
    }

    #[test]
    fn test_apply_imported_system_settings_guards_api_enabled_and_port() {
        let mut current = AppSettings::default();
        assert!(!current.api_enabled);

        // Reject privileged port without mutating current
        let bad_port = SystemSettings {
            api_port: 80,
            api_enabled: true,
            ..SystemSettings::default()
        };
        assert!(apply_imported_system_settings(&mut current, &bad_port).is_err());
        assert_eq!(current.api_port, 4800);
        assert!(!current.api_enabled);

        // Valid port with api_enabled=true must NOT silently enable API from default false
        let enable_attempt = SystemSettings {
            api_port: 4900,
            api_enabled: true,
            ..SystemSettings::default()
        };
        assert!(apply_imported_system_settings(&mut current, &enable_attempt).is_ok());
        assert_eq!(current.api_port, 4900);
        assert!(!current.api_enabled);

        // If user already enabled API, importing api_enabled=false disables it cleanly
        current.api_enabled = true;
        let disable_import = SystemSettings {
            api_port: 4901,
            api_enabled: false,
            ..SystemSettings::default()
        };
        assert!(apply_imported_system_settings(&mut current, &disable_import).is_ok());
        assert_eq!(current.api_port, 4901);
        assert!(!current.api_enabled);
    }

    #[test]
    fn test_is_loopback_llm_url() {
        assert!(crate::llm::helpers::is_loopback_llm_url(""));
        assert!(crate::llm::helpers::is_loopback_llm_url(
            "http://localhost:11434"
        ));
        assert!(crate::llm::helpers::is_loopback_llm_url(
            "http://127.0.0.1:11434"
        ));
        assert!(crate::llm::helpers::is_loopback_llm_url(
            "http://[::1]:11434"
        ));
        assert!(!crate::llm::helpers::is_loopback_llm_url(
            "https://api.openai.com/v1"
        ));
        assert!(!crate::llm::helpers::is_loopback_llm_url("not-a-url"));
    }

    #[test]
    fn test_prepare_llm_connect_resets_remote_privacy_acknowledged() {
        let current = LLMConnectSettings {
            url: "http://localhost:11434".to_string(),
            remote_url: String::new(),
            remote_privacy_acknowledged: true,
            ..LLMConnectSettings::default()
        };

        // Replace with external remote_url must reset remote_privacy_acknowledged
        let imported_remote = LLMConnectSettings {
            url: "http://localhost:11434".to_string(),
            remote_url: "https://api.example.com/v1".to_string(),
            remote_privacy_acknowledged: true,
            ..LLMConnectSettings::default()
        };
        let replaced =
            prepare_llm_connect_settings(&current, &imported_remote, &ImportStrategy::Replace)
                .expect("replace remote");
        assert!(!replaced.remote_privacy_acknowledged);

        // Merge with new remote_url must also reset remote_privacy_acknowledged
        let merged =
            prepare_llm_connect_settings(&current, &imported_remote, &ImportStrategy::Merge)
                .expect("merge remote");
        assert!(!merged.remote_privacy_acknowledged);

        // Replace with non-loopback local url must reset remote_privacy_acknowledged
        let imported_non_loopback = LLMConnectSettings {
            url: "https://remote-ollama.example.com".to_string(),
            remote_url: String::new(),
            remote_privacy_acknowledged: true,
            ..LLMConnectSettings::default()
        };
        let replaced_non_loopback = prepare_llm_connect_settings(
            &current,
            &imported_non_loopback,
            &ImportStrategy::Replace,
        )
        .expect("replace non-loopback");
        assert!(!replaced_non_loopback.remote_privacy_acknowledged);

        // Merge with loopback-only settings preserves existing acknowledgement
        let imported_local = LLMConnectSettings {
            url: "http://127.0.0.1:11434".to_string(),
            remote_url: String::new(),
            remote_privacy_acknowledged: false,
            ..LLMConnectSettings::default()
        };
        let merged_local =
            prepare_llm_connect_settings(&current, &imported_local, &ImportStrategy::Merge)
                .expect("merge local");
        assert!(merged_local.remote_privacy_acknowledged);
    }

    #[test]
    fn test_prepare_llm_connect_preserves_and_overrides_reasoning_effort() {
        let current = LLMConnectSettings {
            remote_reasoning_effort: "low".to_string(),
            ..LLMConnectSettings::default()
        };
        let empty_import = LLMConnectSettings::default();
        let merged_keep =
            prepare_llm_connect_settings(&current, &empty_import, &ImportStrategy::Merge)
                .expect("merge keep effort");
        assert_eq!(merged_keep.remote_reasoning_effort, "low");

        let with_effort = LLMConnectSettings {
            remote_reasoning_effort: "minimal".to_string(),
            ..LLMConnectSettings::default()
        };
        let merged_override =
            prepare_llm_connect_settings(&current, &with_effort, &ImportStrategy::Merge)
                .expect("merge override effort");
        assert_eq!(merged_override.remote_reasoning_effort, "minimal");

        let replaced_default =
            prepare_llm_connect_settings(&current, &empty_import, &ImportStrategy::Replace)
                .expect("replace default effort");
        assert_eq!(replaced_default.remote_reasoning_effort, "");
    }
}
