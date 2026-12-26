use super::types::PasteOutcome;
use crate::settings;
use crate::settings::PasteMethod;
use enigo::{Enigo, Key, Keyboard, Settings};
use log::{debug, warn};
use tauri_plugin_clipboard_manager::ClipboardExt;

#[cfg(target_os = "windows")]
const TERMINAL_PROCESSES: &[&str] = &[
    "wezterm-gui.exe",
    "windowsterminal.exe",
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
    "alacritty.exe",
    "conemu.exe",
    "conemu64.exe",
    "hyper.exe",
    "mintty.exe",
    "tabby.exe",
    "warp.exe",
    "mobaxterm.exe",
];

pub fn paste(text: &str, app_handle: &tauri::AppHandle) -> Result<PasteOutcome, String> {
    paste_with_delay(text, app_handle, 100)
}

pub fn paste_last_transcript(
    text: &str,
    app_handle: &tauri::AppHandle,
) -> Result<PasteOutcome, String> {
    paste_with_delay(text, app_handle, 400)
}

#[allow(unused_variables)]
fn paste_with_delay(
    text: &str,
    app_handle: &tauri::AppHandle,
    macos_delay_ms: u64,
) -> Result<PasteOutcome, String> {
    let app_settings = settings::load_settings(app_handle);

    if crate::utils::platform::foreground_window_is_elevated() {
        app_handle
            .clipboard()
            .write_text(text)
            .map_err(|e| format!("Failed to write to clipboard: {}", e))?;
        warn!("Foreground window runs as administrator; left dictation in clipboard");
        return Ok(PasteOutcome::Blocked);
    }

    // Direct mode: type text character by character without using clipboard
    if app_settings.paste_method == PasteMethod::Direct {
        return paste_direct(text).map(|()| PasteOutcome::Pasted);
    }

    let clipboard = app_handle.clipboard();
    let should_preserve_existing = !clipboard_is_sensitive();
    let clipboard_content = if should_preserve_existing {
        clipboard.read_text().unwrap_or_default()
    } else {
        String::new()
    };

    clipboard
        .write_text(text)
        .map_err(|e| format!("Failed to write to clipboard: {}", e))?;
    let written_seq = clipboard_sequence_number();

    #[cfg(target_os = "linux")]
    std::thread::sleep(std::time::Duration::from_millis(150));
    #[cfg(target_os = "macos")]
    std::thread::sleep(std::time::Duration::from_millis(macos_delay_ms));
    #[cfg(target_os = "windows")]
    std::thread::sleep(std::time::Duration::from_millis(50));

    let paste_method = effective_paste_method(&app_settings.paste_method);
    send_paste(&paste_method)?;

    #[cfg(target_os = "linux")]
    std::thread::sleep(std::time::Duration::from_millis(200));
    #[cfg(target_os = "macos")]
    std::thread::sleep(std::time::Duration::from_millis(200));
    #[cfg(target_os = "windows")]
    std::thread::sleep(std::time::Duration::from_millis(100));

    if !app_settings.copy_to_clipboard
        && should_preserve_existing
        && clipboard_sequence_unchanged(written_seq)
    {
        clipboard
            .write_text(&clipboard_content)
            .map_err(|e| format!("Failed to restore clipboard: {}", e))?;
    }
    Ok(PasteOutcome::Pasted)
}

#[cfg(target_os = "windows")]
fn effective_paste_method(configured: &PasteMethod) -> PasteMethod {
    match configured {
        PasteMethod::CtrlV if foreground_process_is_terminal() => PasteMethod::CtrlShiftV,
        _ => configured.clone(),
    }
}

#[cfg(not(target_os = "windows"))]
fn effective_paste_method(configured: &PasteMethod) -> PasteMethod {
    configured.clone()
}

fn paste_direct(text: &str) -> Result<(), String> {
    let mut enigo = Enigo::new(&Settings::default())
        .map_err(|e| format!("Failed to initialize Enigo: {}", e))?;

    enigo
        .text(text)
        .map_err(|e| format!("Failed to type text: {}", e))?;

    Ok(())
}

#[allow(unused_variables)]
fn send_paste(paste_method: &PasteMethod) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let (modifier_key, key_code) = (Key::Meta, Key::Other(9));
    #[cfg(target_os = "windows")]
    let (modifier_key, key_code) = (Key::Control, Key::Other(0x56));
    #[cfg(target_os = "linux")]
    let (modifier_key, key_code) = (Key::Control, Key::Unicode('v'));

    let mut enigo = Enigo::new(&Settings::default())
        .map_err(|e| format!("Failed to initialize Enigo: {}", e))?;

    enigo
        .key(modifier_key, enigo::Direction::Press)
        .map_err(|e| format!("Failed to press modifier key: {}", e))?;

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    if *paste_method == PasteMethod::CtrlShiftV {
        enigo
            .key(Key::Shift, enigo::Direction::Press)
            .map_err(|e| format!("Failed to press Shift key: {}", e))?;
    }

    enigo
        .key(key_code, enigo::Direction::Press)
        .map_err(|e| format!("Failed to press V key: {}", e))?;

    std::thread::sleep(std::time::Duration::from_millis(50));

    enigo
        .key(key_code, enigo::Direction::Release)
        .map_err(|e| format!("Failed to release V key: {}", e))?;

    #[cfg(any(target_os = "linux", target_os = "windows"))]
    if *paste_method == PasteMethod::CtrlShiftV {
        enigo
            .key(Key::Shift, enigo::Direction::Release)
            .map_err(|e| format!("Failed to release Shift key: {}", e))?;
    }

    enigo
        .key(modifier_key, enigo::Direction::Release)
        .map_err(|e| format!("Failed to release modifier key: {}", e))?;

    Ok(())
}

#[cfg(target_os = "windows")]
fn foreground_process_is_terminal() -> bool {
    foreground_process_name()
        .map(|name| {
            let lower = name.to_lowercase();
            TERMINAL_PROCESSES.iter().any(|terminal| lower == *terminal)
        })
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
fn foreground_process_name() -> Option<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, FALSE};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    unsafe {
        let foreground_window = GetForegroundWindow();
        if foreground_window.is_null() {
            return None;
        }

        let mut process_id: u32 = 0;
        GetWindowThreadProcessId(foreground_window, &mut process_id);
        if process_id == 0 {
            return None;
        }

        let process_handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, process_id);
        if process_handle.is_null() {
            return None;
        }

        let mut buffer = [0u16; 260];
        let mut length = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(process_handle, 0, buffer.as_mut_ptr(), &mut length);
        CloseHandle(process_handle);

        if ok == 0 || length == 0 {
            return None;
        }

        let path = String::from_utf16_lossy(&buffer[..length as usize]);
        path.rsplit('\\').next().map(|name| name.to_string())
    }
}

pub fn get_selected_text(app_handle: &tauri::AppHandle) -> Result<String, String> {
    let clipboard = app_handle.clipboard();
    let should_preserve_existing = !clipboard_is_sensitive();
    let original_content = if should_preserve_existing {
        clipboard.read_text().unwrap_or_default()
    } else {
        String::new()
    };
    debug!(
        "Previous clipboard content length: {}",
        original_content.len()
    );

    // Clear clipboard before sending Ctrl+C to detect selection reliably.
    // Without this, if the selected text is identical to the current clipboard
    // content, we cannot distinguish "text was copied" from "nothing was selected".
    clipboard
        .write_text("")
        .map_err(|e| format!("Failed to clear clipboard: {}", e))?;

    send_copy()?;
    std::thread::sleep(std::time::Duration::from_millis(200));

    let selected_text = clipboard.read_text().unwrap_or_default();
    let after_copy_seq = clipboard_sequence_number();
    debug!("Selected text length: {}", selected_text.len());

    // Restore original clipboard content if it was not marked sensitive and not concurrently modified
    if should_preserve_existing && clipboard_sequence_unchanged(after_copy_seq) {
        clipboard
            .write_text(&original_content)
            .map_err(|e| format!("Failed to restore clipboard in get_selected_text: {}", e))?;
        debug!("Restored original clipboard content");
    }

    if !selected_text.is_empty() {
        Ok(selected_text)
    } else {
        debug!("No text was selected");
        Ok(String::new())
    }
}

#[cfg(target_os = "windows")]
fn clipboard_is_sensitive() -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn RegisterClipboardFormatW(lpszFormat: *const u16) -> u32;
    }

    fn wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe {
        let exclude_fmt = RegisterClipboardFormatW(
            wide_null("ExcludeClipboardContentFromMonitorProcessing").as_ptr(),
        );
        if exclude_fmt != 0 && IsClipboardFormatAvailable(exclude_fmt) != 0 {
            return true;
        }
        false
    }
}

#[cfg(not(target_os = "windows"))]
fn clipboard_is_sensitive() -> bool {
    false
}

#[cfg(target_os = "windows")]
fn clipboard_sequence_number() -> Option<u32> {
    #[link(name = "user32")]
    extern "system" {
        fn GetClipboardSequenceNumber() -> u32;
    }
    unsafe { Some(GetClipboardSequenceNumber()) }
}

#[cfg(not(target_os = "windows"))]
fn clipboard_sequence_number() -> Option<u32> {
    None
}

fn clipboard_sequence_unchanged(expected: Option<u32>) -> bool {
    match (expected, clipboard_sequence_number()) {
        (Some(exp), Some(actual)) => exp == actual,
        _ => true,
    }
}

fn send_copy() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let (modifier_key, key_code) = (Key::Meta, Key::Other(8)); // 0x08 is C
    #[cfg(target_os = "windows")]
    let (modifier_key, key_code) = (Key::Control, Key::Other(0x43)); // 0x43 is C
    #[cfg(target_os = "linux")]
    let (modifier_key, key_code) = (Key::Control, Key::Unicode('c'));

    let mut enigo = Enigo::new(&Settings::default())
        .map_err(|e| format!("Failed to initialize Enigo: {}", e))?;

    enigo
        .key(modifier_key, enigo::Direction::Press)
        .map_err(|e| format!("Failed to press modifier key: {}", e))?;

    enigo
        .key(key_code, enigo::Direction::Press)
        .map_err(|e| format!("Failed to press C key: {}", e))?;

    std::thread::sleep(std::time::Duration::from_millis(50));

    enigo
        .key(key_code, enigo::Direction::Release)
        .map_err(|e| format!("Failed to release C key: {}", e))?;

    enigo
        .key(modifier_key, enigo::Direction::Release)
        .map_err(|e| format!("Failed to release modifier key: {}", e))?;

    Ok(())
}
