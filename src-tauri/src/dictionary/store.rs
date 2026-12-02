use std::collections::HashMap;
use tauri::AppHandle;
use tauri_plugin_store::StoreExt;

use crate::dictionary::DictionaryError;
use crate::utils::fs_security::{
    read_bounded_regular_file, validate_safe_path, write_private_file_atomic,
};

const MAX_DICTIONARY_FILE_BYTES: u64 = 1024 * 1024; // 1 MiB cap

fn find_word_case_insensitive(dictionary: &HashMap<String, Vec<String>>, word: &str) -> Option<()> {
    for key in dictionary.keys() {
        if key.eq_ignore_ascii_case(word) {
            return Some(());
        }
    }
    None
}

pub fn load(app: &AppHandle) -> Result<HashMap<String, Vec<String>>, String> {
    let store = app.store("dictionary.json").map_err(|e| e.to_string())?;
    let mut words = HashMap::new();
    for (key, value) in store.entries() {
        let languages = serde_json::from_value::<Vec<String>>(value).map_err(|e| e.to_string())?;
        words.insert(key, languages);
    }
    Ok(words)
}

pub fn save(app: &AppHandle, dictionary: &HashMap<String, Vec<String>>) -> Result<(), String> {
    let store = app.store("dictionary.json").map_err(|e| e.to_string())?;
    store.reset();
    for (word, languages) in dictionary {
        store.set(
            word,
            serde_json::to_value(languages).map_err(|e| e.to_string())?,
        );
    }
    Ok(())
}

pub fn migrate_and_load(
    app: &AppHandle,
    dictionary_from_settings: Vec<String>,
) -> Result<HashMap<String, Vec<String>>, String> {
    let mut dictionary = load(app)?;
    if !dictionary_from_settings.is_empty() {
        for word in dictionary_from_settings {
            if find_word_case_insensitive(&dictionary, &word).is_none() {
                dictionary.insert(word, vec!["english".to_string(), "french".to_string()]);
            }
        }
        save(app, &dictionary)?;
    }
    Ok(dictionary)
}

fn write_dictionary_file(file_path: &str, content: &str) -> Result<(), String> {
    let path = validate_safe_path(file_path, "dictionary")?;
    write_private_file_atomic(&path, content.as_bytes()).map_err(|e| e.to_string())
}

fn read_dictionary_file(file_path: &str) -> Result<String, String> {
    let path = validate_safe_path(file_path, "dictionary")?;
    read_bounded_regular_file(&path, MAX_DICTIONARY_FILE_BYTES, "dictionary")
}

pub fn export_dictionary(app: &AppHandle, file_path: String) -> Result<(), String> {
    let dictionary = load(app)?;
    let word_count = dictionary.len();
    let words: Vec<String> = dictionary.into_keys().collect();
    let csv_content = words.join("\n");

    write_dictionary_file(&file_path, &csv_content)?;
    log::debug!("Exported {} dictionary word(s)", word_count);
    Ok(())
}

fn validate_dictionary_format(new_dictionary: String) -> Result<Vec<String>, DictionaryError> {
    let words: Vec<&str> = new_dictionary.split('\n').collect();
    let mut valid_words: Vec<String> = Vec::new();

    for word in words {
        let trimmed = word.trim();
        if trimmed.is_empty() {
            continue;
        }

        if !trimmed.chars().all(|c| c.is_alphabetic()) {
            return Err(DictionaryError::InvalidWordFormat(trimmed.to_string()));
        }

        valid_words.push(trimmed.to_string());
    }
    if valid_words.is_empty() {
        return Err(DictionaryError::EmptyDictionary);
    }
    Ok(valid_words)
}

pub fn import_dictionary(app: &AppHandle, file_path: String) -> Result<(), String> {
    let new_dictionary = read_dictionary_file(&file_path)?;
    let valid_words = validate_dictionary_format(new_dictionary).map_err(|e| e.to_string())?;
    log::debug!(
        "Importing {} validated dictionary word(s)",
        valid_words.len()
    );
    let mut dictionary = load(app)?;
    for word in valid_words {
        if find_word_case_insensitive(&dictionary, &word).is_none() {
            dictionary.insert(word, vec!["english".to_string(), "french".to_string()]);
        }
    }
    save(app, &dictionary)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_dictionary_format_valid_multiple_words() {
        let result = validate_dictionary_format("hello\nWORLD\ntest".to_string());
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), vec!["hello", "WORLD", "test"]);
    }

    #[test]
    fn test_validate_dictionary_format_trims_whitespace() {
        let result = validate_dictionary_format("  hello  \n  world  \n  test  ".to_string());
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), vec!["hello", "world", "test"]);
    }

    #[test]
    fn test_validate_dictionary_format_skips_empty_entries() {
        let result = validate_dictionary_format("hello\n\nworld\n\ntest".to_string());
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), vec!["hello", "world", "test"]);
    }

    #[test]
    fn test_validate_dictionary_format_invalid_with_numbers() {
        let result = validate_dictionary_format("hello\nworld123\ntest".to_string());
        assert!(result.is_err());
        match result.unwrap_err() {
            DictionaryError::InvalidWordFormat(word) => {
                assert_eq!(word, "world123");
            }
            _ => panic!("Expected InvalidWordFormat error"),
        }
    }

    #[test]
    fn test_validate_dictionary_format_invalid_with_special_characters() {
        let result = validate_dictionary_format("hello\nworld-test\ntest".to_string());
        assert!(result.is_err());
        match result.unwrap_err() {
            DictionaryError::InvalidWordFormat(word) => {
                assert_eq!(word, "world-test");
            }
            _ => panic!("Expected InvalidWordFormat error"),
        }
    }

    #[test]
    fn test_validate_dictionary_format_invalid_with_spaces_in_word() {
        let result = validate_dictionary_format("hello \nworld test\ntest".to_string());
        assert!(result.is_err());
        match result.unwrap_err() {
            DictionaryError::InvalidWordFormat(word) => {
                assert_eq!(word, "world test");
            }
            _ => panic!("Expected InvalidWordFormat error"),
        }
    }

    #[test]
    fn test_validate_dictionary_format_empty_string() {
        let result = validate_dictionary_format("".to_string());
        assert!(result.is_err());
        match result.unwrap_err() {
            DictionaryError::EmptyDictionary => {}
            _ => panic!("Expected EmptyDictionary error"),
        }
    }

    #[test]
    fn test_validate_dictionary_format_only_newlines() {
        let result = validate_dictionary_format("\n\n\n".to_string());
        assert!(result.is_err());
        match result.unwrap_err() {
            DictionaryError::EmptyDictionary => {}
            _ => panic!("Expected EmptyDictionary error"),
        }
    }

    #[test]
    fn test_dictionary_file_io_rejects_traversal_and_oversized_inputs() {
        let traversal_err = read_dictionary_file("../outside.txt").unwrap_err();
        assert!(traversal_err.contains("path traversal"));

        let export_traversal_err = write_dictionary_file("../outside.txt", "hello").unwrap_err();
        assert!(export_traversal_err.contains("path traversal"));

        let dir = std::env::temp_dir().join(format!("hyperyap-dict-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp dict dir");

        let valid_path = dir.join("words.txt");
        write_dictionary_file(&valid_path.to_string_lossy(), "Kubernetes\nHyperYap")
            .expect("write dictionary");
        let loaded = read_dictionary_file(&valid_path.to_string_lossy()).expect("read dictionary");
        assert_eq!(loaded, "Kubernetes\nHyperYap");

        let oversized_path = dir.join("oversized.txt");
        let oversized_payload = "a".repeat((MAX_DICTIONARY_FILE_BYTES as usize) + 1);
        std::fs::write(&oversized_path, oversized_payload).expect("write oversized dict");
        let size_err = read_dictionary_file(&oversized_path.to_string_lossy()).unwrap_err();
        assert!(size_err.contains("exceeds maximum allowed size"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
