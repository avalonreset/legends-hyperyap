use std::io::Read;
use std::path::{Component, Path, PathBuf};
use tauri::command;

const MAX_HYPERYAP_FILE_BYTES: usize = 2 * 1024 * 1024; // 2 MiB cap

fn validate_hyperyap_path(file_path: &str) -> Result<&Path, String> {
    let trimmed = file_path.trim();
    if trimmed.is_empty() {
        return Err("File path must not be empty".to_string());
    }
    let path = Path::new(trimmed);
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("hyperyap") => {}
        _ => return Err("File must have a .hyperyap extension".to_string()),
    }

    let mut current = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                return Err("Refusing path traversal in .hyperyap file path".to_string());
            }
            _ => {
                current.push(component.as_os_str());
            }
        }
        if matches!(component, Component::Normal(_)) {
            if let Ok(meta) = std::fs::symlink_metadata(&current) {
                if meta.file_type().is_symlink() {
                    return Err(format!(
                        "Refusing symlink in .hyperyap path: {}",
                        current.display()
                    ));
                }
            }
        }
    }

    Ok(path)
}

#[command]
pub fn read_hyperyap_file(file_path: String) -> Result<String, String> {
    let path = validate_hyperyap_path(&file_path)?;
    let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("Target is not a regular .hyperyap file".to_string());
    }
    if meta.len() > MAX_HYPERYAP_FILE_BYTES as u64 {
        return Err(format!(
            "File exceeds maximum allowed size ({} bytes)",
            MAX_HYPERYAP_FILE_BYTES
        ));
    }

    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let opened_meta = file.metadata().map_err(|e| e.to_string())?;
    if !opened_meta.is_file() {
        return Err("Target is not a regular .hyperyap file".to_string());
    }

    let mut buffer = Vec::new();
    file.take((MAX_HYPERYAP_FILE_BYTES as u64).saturating_add(1))
        .read_to_end(&mut buffer)
        .map_err(|e| e.to_string())?;
    if buffer.len() > MAX_HYPERYAP_FILE_BYTES {
        return Err(format!(
            "File exceeds maximum allowed size ({} bytes)",
            MAX_HYPERYAP_FILE_BYTES
        ));
    }

    let content =
        String::from_utf8(buffer).map_err(|_| "Invalid .hyperyap UTF-8 format".to_string())?;
    let _: serde_json::Value = serde_json::from_str(&content)
        .map_err(|_| "Invalid .hyperyap JSON format".to_string())?;
    Ok(content)
}

#[command]
pub fn write_hyperyap_file(file_path: String, content: String) -> Result<(), String> {
    let path = validate_hyperyap_path(&file_path)?;
    if content.len() > MAX_HYPERYAP_FILE_BYTES {
        return Err(format!(
            "Content exceeds maximum allowed size ({} bytes)",
            MAX_HYPERYAP_FILE_BYTES
        ));
    }
    let _: serde_json::Value = serde_json::from_str(&content)
        .map_err(|_| "Content must be valid JSON".to_string())?;
    std::fs::write(path, content).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn make_temp_test_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("{}-{}", prefix, uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp test dir");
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
    fn test_validate_hyperyap_extension_valid() {
        assert!(validate_hyperyap_path("/tmp/config.hyperyap").is_ok());
    }

    #[test]
    fn test_validate_hyperyap_extension_invalid() {
        assert!(validate_hyperyap_path("/tmp/config.json").is_err());
        assert!(validate_hyperyap_path("/tmp/config").is_err());
        assert!(validate_hyperyap_path("/tmp/config.txt").is_err());
        assert!(validate_hyperyap_path("/tmp/../etc/config.hyperyap").is_err());
    }

    #[test]
    fn test_write_and_read_hyperyap_file() {
        let dir = make_temp_test_dir("hyperyap-rw");
        let path = dir.join("test-hyperyap-rw.hyperyap");
        let path_str = path.to_string_lossy().to_string();
        let content = r#"{"version":1}"#.to_string();

        let write_result = write_hyperyap_file(path_str.clone(), content.clone());
        assert!(write_result.is_ok());

        let read_result = read_hyperyap_file(path_str);
        assert!(read_result.is_ok());
        assert_eq!(read_result.unwrap(), content);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_read_hyperyap_file_rejects_non_hyperyap() {
        let result = read_hyperyap_file("/tmp/config.json".to_string());
        assert!(result.is_err());
        assert!(result.unwrap_err().contains(".hyperyap"));
    }

    #[test]
    fn test_write_hyperyap_file_rejects_non_hyperyap() {
        let result = write_hyperyap_file("/tmp/config.json".to_string(), "{}".to_string());
        assert!(result.is_err());
        assert!(result.unwrap_err().contains(".hyperyap"));
    }

    #[test]
    fn test_read_hyperyap_file_nonexistent() {
        let path = std::env::temp_dir().join("nonexistent-file-xyz.hyperyap");
        let result = read_hyperyap_file(path.to_string_lossy().to_string());
        assert!(result.is_err());
    }

    #[test]
    fn test_read_and_write_reject_oversized_files() {
        let dir = make_temp_test_dir("hyperyap-oversized");
        let path = dir.join("large.hyperyap");
        let path_str = path.to_string_lossy().to_string();
        let oversized = format!(r#"{{"pad":"{}"}}"#, "a".repeat(MAX_HYPERYAP_FILE_BYTES));
        assert!(oversized.len() > MAX_HYPERYAP_FILE_BYTES);

        let write_err = write_hyperyap_file(path_str.clone(), oversized.clone()).unwrap_err();
        assert!(write_err.contains("exceeds maximum allowed size"));

        fs::write(&path, oversized).expect("write oversized directly");
        let read_err = read_hyperyap_file(path_str).unwrap_err();
        assert!(read_err.contains("exceeds maximum allowed size"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_read_and_write_reject_invalid_json() {
        let dir = make_temp_test_dir("hyperyap-invalid-json");
        let path = dir.join("bad.hyperyap");
        let path_str = path.to_string_lossy().to_string();

        let write_err = write_hyperyap_file(path_str.clone(), "{bad json".to_string()).unwrap_err();
        assert!(write_err.contains("valid JSON"));

        fs::write(&path, "{bad json").expect("write invalid json directly");
        let read_err = read_hyperyap_file(path_str).unwrap_err();
        assert!(read_err.contains("Invalid .hyperyap JSON format"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_read_and_write_reject_file_and_ancestor_symlinks() {
        let dir = make_temp_test_dir("hyperyap-symlink");
        let real_dir = dir.join("real");
        let nested_dir = real_dir.join("sub");
        fs::create_dir_all(&nested_dir).expect("create nested real dir");
        let real_file = nested_dir.join("config.hyperyap");
        fs::write(&real_file, r#"{"version":1}"#).expect("write real file");

        // File symlink
        let file_link = dir.join("file-link.hyperyap");
        match create_file_symlink(&real_file, &file_link) {
            Ok(()) => {
                let read_err = read_hyperyap_file(file_link.to_string_lossy().to_string())
                    .unwrap_err();
                assert!(read_err.contains("symlink"));
                let write_err = write_hyperyap_file(
                    file_link.to_string_lossy().to_string(),
                    r#"{"version":1}"#.to_string(),
                )
                .unwrap_err();
                assert!(write_err.contains("symlink"));
            }
            Err(e) if e.raw_os_error() == Some(1314) => {}
            Err(e) => panic!("unexpected symlink_file error: {}", e),
        }

        // Higher ancestor directory symlink (symlink -> real_dir, target -> symlink/sub/config.hyperyap)
        let dir_link = dir.join("dir-link");
        match create_dir_symlink(&real_dir, &dir_link) {
            Ok(()) => {
                let ancestor_target = dir_link.join("sub").join("config.hyperyap");
                let read_err =
                    read_hyperyap_file(ancestor_target.to_string_lossy().to_string()).unwrap_err();
                assert!(read_err.contains("symlink"));
                let write_err = write_hyperyap_file(
                    ancestor_target.to_string_lossy().to_string(),
                    r#"{"version":1}"#.to_string(),
                )
                .unwrap_err();
                assert!(write_err.contains("symlink"));
            }
            Err(e) if e.raw_os_error() == Some(1314) => {}
            Err(e) => panic!("unexpected symlink_dir error: {}", e),
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
