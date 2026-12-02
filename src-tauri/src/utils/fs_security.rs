use std::fs::{File, Metadata, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result as IoResult, Write};
use std::path::{Component, Path, PathBuf};

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

pub fn is_symlink_or_reparse_point(meta: &Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

pub fn ensure_private_dir(dir: &Path) -> IoResult<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        if !dir.exists() {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)?;
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    {
        if !dir.exists() {
            std::fs::create_dir_all(dir)?;
        }
    }
    Ok(())
}

pub fn create_private_file(path: &Path) -> IoResult<File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

pub fn create_new_private_file(path: &Path) -> IoResult<File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(file)
}

pub fn write_private_file_atomic(target: &Path, content: &[u8]) -> IoResult<()> {
    if let Ok(meta) = std::fs::symlink_metadata(target) {
        if is_symlink_or_reparse_point(&meta) || !meta.is_file() {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                format!(
                    "Refusing to overwrite symlink or non-regular file: {}",
                    target.display()
                ),
            ));
        }
    }

    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let temp_path = parent.join(format!(".{}.tmp.{}", file_name, uuid::Uuid::new_v4()));

    let write_result = (|| -> IoResult<()> {
        let mut file = create_new_private_file(&temp_path)?;
        file.write_all(content)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = std::fs::remove_file(&temp_path);
        return Err(err);
    }

    if let Err(err) = std::fs::rename(&temp_path, target) {
        let _ = std::fs::remove_file(&temp_path);
        return Err(err);
    }

    Ok(())
}

/// Validates a user-supplied file path against empty strings, `..` traversal,
/// and symlink / NTFS reparse-point components after anchoring relative paths
/// against the current working directory.
pub fn validate_safe_path(file_path: &str, label: &str) -> Result<PathBuf, String> {
    let trimmed = file_path.trim();
    if trimmed.is_empty() {
        return Err(format!("{} file path must not be empty", label));
    }

    let raw = Path::new(trimmed);
    for component in raw.components() {
        if matches!(component, Component::ParentDir) {
            return Err(format!(
                "Refusing path traversal in {} file path: {}",
                label, file_path
            ));
        }
    }

    let anchored = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| format!("Failed to resolve current working directory: {}", e))?
            .join(raw)
    };

    let mut current = PathBuf::new();
    for component in anchored.components() {
        match component {
            Component::ParentDir => {
                return Err(format!(
                    "Refusing path traversal in {} file path: {}",
                    label, file_path
                ));
            }
            _ => {
                current.push(component.as_os_str());
            }
        }
        if matches!(component, Component::Normal(_)) {
            if let Ok(meta) = std::fs::symlink_metadata(&current) {
                if is_symlink_or_reparse_point(&meta) {
                    return Err(format!(
                        "Refusing symlink in {} path: {}",
                        label,
                        current.display()
                    ));
                }
            }
        }
    }

    Ok(anchored)
}

pub fn read_bounded_regular_file(
    path: &Path,
    max_bytes: u64,
    label: &str,
) -> Result<String, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => format!("File not found: {}", path.display()),
        ErrorKind::PermissionDenied => format!("Permission denied: {}", path.display()),
        _ => format!("Failed to stat {} file: {}", label, e),
    })?;
    if is_symlink_or_reparse_point(&meta) || !meta.is_file() {
        return Err(format!(
            "Refusing symlinked or non-regular {} file: {}",
            label,
            path.display()
        ));
    }
    if meta.len() > max_bytes {
        return Err(format!(
            "{} file exceeds maximum allowed size ({} bytes): {}",
            label,
            max_bytes,
            path.display()
        ));
    }

    let file = File::open(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => format!("File not found: {}", path.display()),
        ErrorKind::PermissionDenied => format!("Permission denied: {}", path.display()),
        _ => format!("Failed to read {} file: {}", label, e),
    })?;
    let opened_meta = file
        .metadata()
        .map_err(|e| format!("Failed to inspect {} file: {}", label, e))?;
    if !opened_meta.is_file() {
        return Err(format!(
            "Refusing non-regular {} file: {}",
            label,
            path.display()
        ));
    }

    let mut buffer = Vec::new();
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buffer)
        .map_err(|e| format!("Failed to read {} file: {}", label, e))?;
    if buffer.len() as u64 > max_bytes {
        return Err(format!(
            "{} file exceeds maximum allowed size ({} bytes): {}",
            label,
            max_bytes,
            path.display()
        ));
    }

    String::from_utf8(buffer).map_err(|_| format!("Invalid {} UTF-8 format", label))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_temp_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("{}-{}", prefix, uuid::Uuid::new_v4()));
        ensure_private_dir(&dir).expect("create private temp dir");
        dir
    }

    #[test]
    fn test_write_private_file_atomic_writes_and_refuses_directory_target() {
        let dir = make_temp_dir("hyperyap-fs-sec");
        let file_path = dir.join("secret.json");
        write_private_file_atomic(&file_path, b"{\"ok\":true}").expect("atomic write");
        assert_eq!(
            std::fs::read_to_string(&file_path).unwrap(),
            "{\"ok\":true}"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            let file_mode = std::fs::metadata(&file_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            assert_eq!(file_mode, 0o600);
        }

        let sub_dir = dir.join("subdir");
        std::fs::create_dir(&sub_dir).expect("create subdir");
        assert!(write_private_file_atomic(&sub_dir, b"nope").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_validate_safe_path_anchors_relative_and_rejects_traversal() {
        let anchored = validate_safe_path("relative-profile.hyperyap", "test").expect("anchor rel");
        assert!(anchored.is_absolute());
        assert!(anchored.ends_with("relative-profile.hyperyap"));

        let err = validate_safe_path("../escape.hyperyap", "test").unwrap_err();
        assert!(err.contains("path traversal"));
    }
}
