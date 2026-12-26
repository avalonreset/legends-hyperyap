// Hermetic hardening tests for the shortcut registry (BL-049).
// Builds registries from in-memory settings only; no OS keyboard hooks.
use super::*;
use crate::settings::types::AppSettings;
use crate::shortcuts::types::ShortcutState;

fn find<'a>(
    registry: &'a ShortcutRegistry,
    action: &ShortcutAction,
) -> Option<&'a crate::shortcuts::types::ShortcutBinding> {
    registry.bindings.iter().find(|b| &b.action == action)
}

#[test]
fn default_settings_build_full_toggle_registry() {
    let settings = AppSettings::default();
    let registry = ShortcutRegistry::from_settings(&settings);

    // 4 core + cancel + 4 LLM mode switches.
    assert_eq!(registry.bindings.len(), 9);
    for action in [
        ShortcutAction::StartRecording,
        ShortcutAction::StartRecordingLLM,
        ShortcutAction::StartRecordingCommand,
    ] {
        let b = find(&registry, &action).expect("recording binding");
        assert_eq!(b.activation_mode, ActivationMode::ToggleToTalk);
    }
    let paste = find(&registry, &ShortcutAction::PasteLastTranscript).unwrap();
    assert_eq!(paste.activation_mode, ActivationMode::PushToTalk);
    let cancel = find(&registry, &ShortcutAction::CancelRecording).unwrap();
    assert_eq!(cancel.keys, vec![0x1B]);
    for i in 0..4 {
        assert!(find(&registry, &ShortcutAction::SwitchLLMMode(i)).is_some());
    }
    assert!(!registry.enable_key_polling_fallback);
}

#[test]
fn non_toggle_record_mode_falls_back_to_push_to_talk() {
    for mode in ["push_to_talk", "", "Toggle_To_Talk", "garbage"] {
        let settings = AppSettings {
            record_mode: mode.to_string(),
            ..AppSettings::default()
        };
        let registry = ShortcutRegistry::from_settings(&settings);
        let b = find(&registry, &ShortcutAction::StartRecording).unwrap();
        assert_eq!(
            b.activation_mode,
            ActivationMode::PushToTalk,
            "mode {mode:?}"
        );
    }
}

#[test]
fn empty_or_invalid_optional_shortcuts_are_omitted() {
    let settings = AppSettings {
        cancel_shortcut: String::new(),
        llm_mode_2_shortcut: "hyper+nonsense".to_string(),
        llm_mode_4_shortcut: "   ".to_string(),
        enable_key_polling_fallback: true,
        ..AppSettings::default()
    };
    let registry = ShortcutRegistry::from_settings(&settings);
    assert!(find(&registry, &ShortcutAction::CancelRecording).is_none());
    assert!(find(&registry, &ShortcutAction::SwitchLLMMode(1)).is_none());
    assert!(find(&registry, &ShortcutAction::SwitchLLMMode(3)).is_none());
    assert!(find(&registry, &ShortcutAction::SwitchLLMMode(0)).is_some());
    assert!(registry.enable_key_polling_fallback);
}

#[test]
fn bindings_are_sorted_most_specific_first() {
    let settings = AppSettings {
        record_shortcut: "ctrl+alt+shift+r".to_string(),
        cancel_shortcut: "escape".to_string(),
        ..AppSettings::default()
    };
    let registry = ShortcutRegistry::from_settings(&settings);
    assert_eq!(registry.bindings[0].action, ShortcutAction::StartRecording);
    let lens: Vec<usize> = registry.bindings.iter().map(|b| b.keys.len()).collect();
    assert!(
        lens.windows(2).all(|w| w[0] >= w[1]),
        "sorted desc: {lens:?}"
    );
}

#[test]
fn update_binding_resorts_and_ignores_missing_actions() {
    let settings = AppSettings {
        cancel_shortcut: String::new(),
        ..AppSettings::default()
    };
    let state = ShortcutRegistryState::new(ShortcutRegistry::from_settings(&settings));
    state.update_binding(
        ShortcutAction::PasteLastTranscript,
        vec![0x11, 0x12, 0x10, 0x56],
    );
    {
        let reg = state.0.read();
        assert_eq!(reg.bindings[0].action, ShortcutAction::PasteLastTranscript);
        assert_eq!(reg.bindings[0].keys, vec![0x11, 0x12, 0x10, 0x56]);
    }
    let before = state.0.read().bindings.len();
    // CancelRecording was omitted (empty shortcut): update is a no-op, not an insert.
    state.update_binding(ShortcutAction::CancelRecording, vec![0x1B]);
    assert_eq!(state.0.read().bindings.len(), before);
    assert!(state
        .0
        .read()
        .bindings
        .iter()
        .all(|b| b.action != ShortcutAction::CancelRecording));
}

#[test]
fn set_activation_mode_only_touches_recording_actions() {
    let state =
        ShortcutRegistryState::new(ShortcutRegistry::from_settings(&AppSettings::default()));
    state.set_activation_mode(ActivationMode::PushToTalk);
    state.set_activation_mode(ActivationMode::ToggleToTalk);
    let reg = state.0.read();
    for b in &reg.bindings {
        let expected = match b.action {
            ShortcutAction::StartRecording
            | ShortcutAction::StartRecordingLLM
            | ShortcutAction::StartRecordingCommand => ActivationMode::ToggleToTalk,
            _ => ActivationMode::PushToTalk,
        };
        assert_eq!(b.activation_mode, expected, "{:?}", b.action);
    }
}

#[test]
fn shortcut_state_flags() {
    let state = ShortcutState::new();
    assert!(!state.is_suspended());
    state.set_suspended(true);
    assert!(state.is_suspended());
    state.set_toggled(true);
    assert!(state.is_toggled.load(Ordering::SeqCst));
    state.set_suspended(false);
    assert!(!state.is_suspended());
}
