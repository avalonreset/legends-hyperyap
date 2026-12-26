// Hermetic hardening tests for hotkey parsing / normalization.
// Pure string <-> virtual-key mapping; no OS hooks, no keystrokes sent.
use super::*;

const VK_CTRL: i32 = 0x11;
const VK_SHIFT: i32 = 0x10;
const VK_ALT: i32 = 0x12;
const VK_WIN: i32 = 0x5B;
const VK_SPACE: i32 = 0x20;

fn all_mapped_vks() -> Vec<i32> {
    let mut vks = vec![VK_WIN, VK_CTRL, VK_ALT, VK_SHIFT];
    vks.extend(0x41..=0x5A); // a-z
    vks.extend(0x30..=0x39); // 0-9
    vks.extend(0x70..=0x87); // f1-f24
    vks.extend(0x60..=0x69); // kp0-kp9
    vks.extend([
        0x6A, 0x6B, 0x6D, 0x6F, 0xC0, 0xE2, 0x20, 0x0D, 0x1B, 0x09, 0x08, 0x2E, 0x2D, 0x24, 0x23,
        0x21, 0x22, 0x26, 0x28, 0x25, 0x27, 0xBD, 0xBB, 0xDB, 0xDD, 0xBA, 0xDE, 0xBC, 0xBE, 0xBF,
        0xDC, 0x01, 0x02, 0x04, 0x05, 0x06,
    ]);
    vks
}

#[test]
fn modifier_aliases_map_to_single_vk() {
    for alias in ["win", "meta", "super", "command", "cmd"] {
        assert_eq!(key_name_to_vk(alias), Some(VK_WIN), "alias {alias}");
    }
    for alias in ["ctrl", "control"] {
        assert_eq!(key_name_to_vk(alias), Some(VK_CTRL), "alias {alias}");
    }
    for alias in ["alt", "menu"] {
        assert_eq!(key_name_to_vk(alias), Some(VK_ALT), "alias {alias}");
    }
    assert_eq!(key_name_to_vk("shift"), Some(VK_SHIFT));
}

#[test]
fn parsing_is_case_and_whitespace_insensitive() {
    assert_eq!(
        parse_binding_keys(" CTRL + Shift +  Space "),
        vec![VK_CTRL, VK_SHIFT, VK_SPACE]
    );
    assert_eq!(parse_binding_keys("Cmd+K"), vec![VK_WIN, 0x4B]);
}

#[test]
fn parsing_dedupes_aliases_and_preserves_first_seen_order() {
    assert_eq!(
        parse_binding_keys("ctrl+control+ctrl+a"),
        vec![VK_CTRL, 0x41]
    );
    assert_eq!(parse_binding_keys("space+ctrl"), vec![VK_SPACE, VK_CTRL]);
    assert_eq!(parse_binding_keys("meta+win+super+v"), vec![VK_WIN, 0x56]);
}

#[test]
fn unknown_and_empty_tokens_are_dropped() {
    assert_eq!(
        parse_binding_keys("ctrl+hyper+space"),
        vec![VK_CTRL, VK_SPACE]
    );
    assert_eq!(parse_binding_keys("ctrl++space+"), vec![VK_CTRL, VK_SPACE]);
    assert!(parse_binding_keys("").is_empty());
    assert!(parse_binding_keys("+++").is_empty());
    assert!(parse_binding_keys("hyper+fn").is_empty());
}

#[test]
fn function_key_and_numpad_boundaries() {
    assert_eq!(key_name_to_vk("f1"), Some(0x70));
    assert_eq!(key_name_to_vk("F12"), Some(0x7B));
    assert_eq!(key_name_to_vk("f13"), Some(0x7C));
    assert_eq!(key_name_to_vk("f20"), Some(0x83));
    assert_eq!(key_name_to_vk("f21"), Some(0x84));
    assert_eq!(key_name_to_vk("f24"), Some(0x87));
    assert_eq!(key_name_to_vk("f0"), None);
    assert_eq!(key_name_to_vk("f25"), None);
    assert_eq!(key_name_to_vk("kp0"), Some(0x60));
    assert_eq!(key_name_to_vk("kp9"), Some(0x69));
    assert_eq!(key_name_to_vk("kpplus"), Some(0x6B));
    assert_eq!(key_name_to_vk("kp10"), None);
    assert_eq!(vk_to_key_name(0x83), "f20");
    assert_eq!(vk_to_key_name(0x84), "f21");
    assert_eq!(vk_to_key_name(0x87), "f24");
    assert_eq!(vk_to_key_name(0x69), "kp9");
}

#[test]
fn punctuation_symbol_aliases() {
    assert_eq!(key_name_to_vk("`"), Some(0xC0));
    assert_eq!(key_name_to_vk("²"), Some(0xC0));
    assert_eq!(key_name_to_vk("<"), Some(0xE2));
    assert_eq!(key_name_to_vk(">"), Some(0xE2));
    assert_eq!(key_name_to_vk("-"), Some(0xBD));
    assert_eq!(key_name_to_vk("="), Some(0xBB));
    assert_eq!(key_name_to_vk("["), Some(0xDB));
    assert_eq!(key_name_to_vk("]"), Some(0xDD));
    assert_eq!(key_name_to_vk(";"), Some(0xBA));
    assert_eq!(key_name_to_vk("'"), Some(0xDE));
    assert_eq!(key_name_to_vk(","), Some(0xBC));
    assert_eq!(key_name_to_vk("."), Some(0xBE));
    assert_eq!(key_name_to_vk("/"), Some(0xBF));
    assert_eq!(key_name_to_vk("\\"), Some(0xDC));
    assert_eq!(key_name_to_vk("esc"), key_name_to_vk("escape"));
    assert_eq!(key_name_to_vk("return"), key_name_to_vk("enter"));
    assert_eq!(key_name_to_vk("up"), key_name_to_vk("arrowup"));
}

#[test]
fn every_mapped_vk_round_trips_through_canonical_name() {
    for vk in all_mapped_vks() {
        let name = vk_to_key_name(vk);
        assert!(!name.starts_with("key"), "vk {vk:#x} has no canonical name");
        assert_eq!(key_name_to_vk(&name), Some(vk), "round trip for {name}");
    }
}

#[test]
fn normalization_is_idempotent() {
    for raw in [
        "Ctrl+Shift+Space",
        "CMD+ALT+F13",
        "control+`",
        "shift+kpminus",
        "mousebutton4",
    ] {
        let once = keys_to_string(&parse_binding_keys(raw));
        let twice = keys_to_string(&parse_binding_keys(&once));
        assert_eq!(once, twice, "idempotent for {raw}");
        assert!(!once.is_empty());
    }
    assert_eq!(
        keys_to_string(&parse_binding_keys("Control+`")),
        "ctrl+backquote"
    );
    assert_eq!(keys_to_string(&[]), "");
}

#[test]
fn unknown_vk_renders_as_opaque_name_that_does_not_parse_back() {
    // Documented lossy behaviour: unmapped virtual keys become "key<N>" and are
    // dropped if the string is ever re-parsed. Only reachable via raw VK input.
    assert_eq!(keys_to_string(&[VK_CTRL, 0xFF]), "ctrl+key255");
    assert_eq!(parse_binding_keys("ctrl+key255"), vec![VK_CTRL]);
}

#[test]
fn default_settings_shortcuts_are_canonical() {
    let s = crate::settings::types::AppSettings::default();
    for shortcut in [
        &s.record_shortcut,
        &s.last_transcript_shortcut,
        &s.llm_record_shortcut,
        &s.command_shortcut,
        &s.llm_mode_1_shortcut,
        &s.llm_mode_2_shortcut,
        &s.llm_mode_3_shortcut,
        &s.llm_mode_4_shortcut,
        &s.cancel_shortcut,
    ] {
        let keys = parse_binding_keys(shortcut);
        assert!(!keys.is_empty(), "default shortcut {shortcut} must parse");
        assert_eq!(&keys_to_string(&keys), shortcut);
    }
}

#[test]
fn concurrent_cancel_aborts_inflight_llm_without_blocking_on_recording_source() {
    use crate::audio::types::AudioState;
    use crate::shortcuts::types::{recording_state, RecordingSource};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let audio_state = Arc::new(AudioState::new());
    audio_state.begin_session();
    audio_state.set_session_active(true);
    let my_cancel = audio_state.current_cancel();

    // Simulate keyboard stop releasing recording_state().source before background processing runs
    {
        let mut src = recording_state().source.lock();
        *src = RecordingSource::None;
    }

    let cancel_state = Arc::clone(&audio_state);
    let cancel_thread = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        // Confirm recording_state().source is unlocked and atomic session flag is active
        assert!(cancel_state.is_session_active());
        assert_eq!(*recording_state().source.lock(), RecordingSource::None);
        cancel_state.cancel_session();
    });

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("tokio runtime");
    let started = Instant::now();
    let result = rt.block_on(crate::llm::unless_cancelled(
        async {
            tokio::time::sleep(Duration::from_secs(10)).await;
            "late-response".to_string()
        },
        &|| audio_state.current_cancel() != my_cancel,
    ));
    cancel_thread.join().expect("cancel thread");

    assert!(result.is_none());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "cancel must abort in-flight request promptly"
    );
}
