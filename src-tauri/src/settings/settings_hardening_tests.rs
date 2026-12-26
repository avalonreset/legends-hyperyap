// Hermetic hardening tests for settings load / migrate (BL-049).
// Only temp directories are touched; no AppHandle, network, mic or model I/O.
use super::*;
use crate::settings::types::PasteMethod;

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{}-{}", prefix, uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp settings dir");
        Self(dir)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn should_deploy_presets_matrix() {
    let tmp = TempDir::new("hyperyap-deploy-matrix");
    let settings = tmp.path().join("settings.json");
    let marker = tmp.path().join(".settings-version");

    // No settings, no marker: brand new install.
    assert!(should_deploy_presets_at(&settings, &marker, "0.2.0"));

    // Marker present at the same version (with trailing newline) but no settings file.
    fs::write(&marker, "0.2.0\n").unwrap();
    assert!(!should_deploy_presets_at(&settings, &marker, "0.2.0"));

    // Marker at an older version and no settings file: deploy.
    fs::write(&marker, "0.1.9").unwrap();
    assert!(should_deploy_presets_at(&settings, &marker, "0.2.0"));

    // Existing settings.json always wins, whatever the marker says.
    fs::write(&settings, "{}").unwrap();
    assert!(!should_deploy_presets_at(&settings, &marker, "0.2.0"));
    fs::remove_file(&marker).unwrap();
    assert!(!should_deploy_presets_at(&settings, &marker, "0.2.0"));
}

#[test]
fn raw_json_api_token_detection() {
    assert!(raw_json_has_api_token(r#"{"api_token":"abc"}"#));
    assert!(!raw_json_has_api_token(r#"{"api_token":"   "}"#));
    assert!(!raw_json_has_api_token(r#"{"api_token":""}"#));
    assert!(!raw_json_has_api_token(r#"{"api_token":123}"#));
    assert!(!raw_json_has_api_token(r#"{"api_token":null}"#));
    assert!(!raw_json_has_api_token(r#"{"record_shortcut":"f9"}"#));
    assert!(!raw_json_has_api_token("not json"));
    assert!(!raw_json_has_api_token(""));
}

#[test]
fn partial_settings_backfill_defaults_without_rewriting_file() {
    let tmp = TempDir::new("hyperyap-settings-partial");
    let partial = r#"{"record_shortcut":"alt+r","api_token":"stable-token"}"#;
    fs::write(tmp.path().join("settings.json"), partial).unwrap();
    fs::write(tmp.path().join(".settings-version"), "0.2.0").unwrap();

    let loaded = load_settings_from_dir(tmp.path(), "0.2.0", || {
        panic!("preset must not be deployed over an existing settings.json")
    });
    let defaults = AppSettings::default();
    assert_eq!(loaded.record_shortcut, "alt+r");
    assert_eq!(loaded.api_token, "stable-token");
    assert_eq!(loaded.api_port, defaults.api_port);
    assert_eq!(loaded.silence_timeout_ms, defaults.silence_timeout_ms);
    assert_eq!(loaded.cancel_shortcut, defaults.cancel_shortcut);
    assert_eq!(loaded.asr_model, crate::model::DEFAULT_MODEL_ID);
    assert!(
        !loaded.persist_history,
        "history persistence must default off"
    );
    assert!(!loaded.api_enabled, "local HTTP API must default off");

    // Token already persisted and parse succeeded: the file is left byte-identical.
    assert_eq!(
        fs::read_to_string(tmp.path().join("settings.json")).unwrap(),
        partial
    );
    assert!(!tmp.path().join("settings.json.bak").exists());
}

#[test]
fn unknown_fields_are_ignored_and_legacy_paste_alias_is_accepted() {
    let tmp = TempDir::new("hyperyap-settings-alias");
    let json = r#"{"api_token":"t","paste_method":"CtrlShiftV","removed_in_v3":true}"#;
    fs::write(tmp.path().join("settings.json"), json).unwrap();

    let loaded = load_settings_from_dir(tmp.path(), "0.2.0", AppSettings::default);
    assert_eq!(loaded.paste_method, PasteMethod::CtrlShiftV);
    assert_eq!(loaded.api_token, "t");

    // Canonical serialization is snake_case.
    let out = serde_json::to_value(&loaded).unwrap();
    assert_eq!(out["paste_method"], "ctrl_shift_v");
    // Missing marker is (re)written on load.
    assert_eq!(
        fs::read_to_string(tmp.path().join(".settings-version")).unwrap(),
        "0.2.0"
    );
}

#[test]
fn type_mismatch_is_treated_as_corrupt_and_backed_up() {
    let tmp = TempDir::new("hyperyap-settings-typemismatch");
    let bad = r#"{"api_token":"keep-me","api_port":"not-a-number"}"#;
    fs::write(tmp.path().join("settings.json"), bad).unwrap();
    fs::write(tmp.path().join(".settings-version"), "0.2.0").unwrap();

    let loaded = load_settings_from_dir(tmp.path(), "0.2.0", AppSettings::default);
    assert_eq!(loaded.api_port, AppSettings::default().api_port);
    assert_eq!(
        fs::read_to_string(tmp.path().join("settings.json.bak")).unwrap(),
        bad
    );
    // Fresh defaults get a new non-empty token (the old one is only in the .bak).
    assert!(!loaded.api_token.trim().is_empty());
}

#[test]
fn missing_settings_with_current_marker_redeploys_preset_with_token() {
    let tmp = TempDir::new("hyperyap-settings-deleted");
    fs::write(tmp.path().join(".settings-version"), "0.2.0").unwrap();
    let preset = AppSettings {
        record_shortcut: "f8".to_string(),
        api_token: "   ".to_string(),
        ..AppSettings::default()
    };

    let loaded = load_settings_from_dir(tmp.path(), "0.2.0", || preset);
    assert_eq!(loaded.record_shortcut, "f8");
    assert!(uuid::Uuid::parse_str(&loaded.api_token).is_ok());
    let on_disk: AppSettings =
        serde_json::from_str(&fs::read_to_string(tmp.path().join("settings.json")).unwrap())
            .unwrap();
    assert_eq!(on_disk.api_token, loaded.api_token);
}

#[test]
fn bundled_preset_token_is_kept_when_present() {
    let tmp = TempDir::new("hyperyap-settings-preset-token");
    let preset = AppSettings {
        api_token: "preset-token".to_string(),
        ..AppSettings::default()
    };
    let loaded = load_settings_from_dir(tmp.path(), "0.2.0", || preset);
    assert_eq!(loaded.api_token, "preset-token");
}

#[test]
fn save_round_trip_omits_empty_dictionary() {
    let tmp = TempDir::new("hyperyap-settings-roundtrip");
    let path = tmp.path().join("nested").join("settings.json");
    let settings = AppSettings {
        api_token: "rt".to_string(),
        ..AppSettings::default()
    };
    save_settings_to_path(&path, &settings).unwrap();
    let raw = fs::read_to_string(&path).unwrap();
    assert!(!raw.contains("\"dictionary\""));

    let with_words = AppSettings {
        dictionary: vec!["HyperYap".to_string()],
        ..settings
    };
    save_settings_to_path(&path, &with_words).unwrap();
    let back: AppSettings = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back.dictionary, vec!["HyperYap".to_string()]);
    assert_eq!(back.api_token, "rt");
}

#[test]
fn defaults_are_privacy_safe_and_tokens_unique() {
    let a = AppSettings::default();
    let b = AppSettings::default();
    assert_ne!(a.api_token, b.api_token);
    assert!(!a.api_enabled);
    assert!(!a.persist_history);
    assert!(!a.copy_to_clipboard);
    assert!(!a.wake_word_enabled);
    assert!(!a.enable_hotkeys_helper);
    assert!(!a.enable_key_polling_fallback);
    assert!(a.mic_id.is_none());
}
