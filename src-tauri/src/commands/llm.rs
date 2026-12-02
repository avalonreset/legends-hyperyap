use crate::llm::{self, LLMConnectSettings, OllamaModel, SecretString};
use tauri::{command, AppHandle, Emitter};

#[command]
pub fn get_llm_connect_settings(app: AppHandle) -> Result<LLMConnectSettings, String> {
    Ok(llm::load_llm_connect_settings(&app))
}

fn validate_llm_connect_settings_update(
    previous: &LLMConnectSettings,
    settings: &LLMConnectSettings,
) -> Result<bool, String> {
    if !settings.url.trim().is_empty() {
        llm::helpers::validate_url(&settings.url)?;
    }
    if !settings.remote_url.trim().is_empty() {
        llm::helpers::validate_url(&settings.remote_url)?;
    }
    Ok(llm::helpers::should_clear_remote_api_key(
        previous, settings,
    ))
}

#[command]
pub fn set_llm_connect_settings(
    app: AppHandle,
    settings: LLMConnectSettings,
) -> Result<(), String> {
    let previous = llm::load_llm_connect_settings(&app);
    let clear_key = validate_llm_connect_settings_update(&previous, &settings)?;
    if clear_key {
        llm::helpers::clear_remote_api_key();
    }
    llm::save_llm_connect_settings(&app, &settings)?;
    let _ = app.emit("llm-settings-updated", &settings);
    llm::helpers::restart_wake_word_if_active(&app);
    Ok(())
}

#[command]
pub async fn test_llm_connection(url: String) -> Result<bool, String> {
    llm::test_ollama_connection(url).await
}

#[command]
pub async fn fetch_ollama_models(url: String) -> Result<Vec<OllamaModel>, String> {
    llm::fetch_ollama_models(url).await
}

#[command]
pub async fn test_remote_connection(url: String) -> Result<usize, String> {
    let api_key = llm::helpers::load_remote_api_key();
    llm::test_remote_connection(url, api_key).await
}

#[command]
pub async fn fetch_remote_models(url: String) -> Result<Vec<OllamaModel>, String> {
    let api_key = llm::helpers::load_remote_api_key();
    llm::fetch_remote_models(url, api_key).await
}

#[command]
pub fn store_remote_api_key(api_key: SecretString) -> Result<(), String> {
    llm::helpers::store_remote_api_key(api_key.expose())
}

#[command]
pub fn has_remote_api_key() -> bool {
    llm::helpers::has_remote_api_key()
}

#[command]
pub fn get_remote_api_key_masked() -> String {
    llm::helpers::load_remote_api_key_masked()
}

#[command]
pub async fn pull_ollama_model(app: AppHandle, url: String, model: String) -> Result<(), String> {
    llm::llm::pull_ollama_model(app, url, model).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_llm_connect_settings_update_rejects_invalid_urls() {
        let prev = LLMConnectSettings::default();
        let bad_local = LLMConnectSettings {
            url: "ftp://evil.example/api".to_string(),
            ..LLMConnectSettings::default()
        };
        assert!(validate_llm_connect_settings_update(&prev, &bad_local).is_err());

        let bad_remote = LLMConnectSettings {
            remote_url: "javascript:alert(1)".to_string(),
            ..LLMConnectSettings::default()
        };
        assert!(validate_llm_connect_settings_update(&prev, &bad_remote).is_err());

        let userinfo_remote = LLMConnectSettings {
            remote_url: "https://user:pass@api.example/v1".to_string(),
            ..LLMConnectSettings::default()
        };
        assert!(validate_llm_connect_settings_update(&prev, &userinfo_remote).is_err());
    }

    #[test]
    fn test_validate_llm_connect_settings_update_clears_key_on_unacknowledged_remote_change() {
        let prev = LLMConnectSettings {
            remote_url: "https://api.openai.com/v1".to_string(),
            remote_privacy_acknowledged: true,
            ..LLMConnectSettings::default()
        };

        let changed_unack = LLMConnectSettings {
            remote_url: "https://attacker.example/v1".to_string(),
            remote_privacy_acknowledged: false,
            ..LLMConnectSettings::default()
        };
        assert!(validate_llm_connect_settings_update(&prev, &changed_unack).unwrap());

        let changed_ack = LLMConnectSettings {
            remote_url: "https://trusted.example/v1".to_string(),
            remote_privacy_acknowledged: true,
            ..LLMConnectSettings::default()
        };
        assert!(!validate_llm_connect_settings_update(&prev, &changed_ack).unwrap());
    }
}
