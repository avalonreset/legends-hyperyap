// Hermetic hardening tests for ASR model directory validation and path helpers
// (BL-049). Uses tiny fake model files in temp dirs; never downloads or loads a model.
use super::*;

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{}-{}", prefix, uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create temp model dir");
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

/// 128 bytes of fake ONNX-ish binary content (above the 64-byte floor).
fn fake_payload() -> Vec<u8> {
    let mut v = vec![0x08u8, 0x07, 0x12, 0x04];
    v.resize(128, 0xAB);
    v
}

fn write_complete_model(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    for name in REQUIRED_MODEL_FILES {
        fs::write(dir.join(name), fake_payload()).unwrap();
    }
}

#[test]
fn complete_fake_model_dir_is_valid() {
    let tmp = TempDir::new("hyperyap-model-valid");
    write_complete_model(tmp.path());
    assert!(is_valid_model_dir(tmp.path()));
}

#[test]
fn missing_any_required_file_is_invalid() {
    for missing in REQUIRED_MODEL_FILES {
        let tmp = TempDir::new("hyperyap-model-missing");
        write_complete_model(tmp.path());
        fs::remove_file(tmp.path().join(missing)).unwrap();
        assert!(!is_valid_model_dir(tmp.path()), "missing {missing}");
    }
}

#[test]
fn truncated_file_under_64_bytes_is_invalid() {
    let tmp = TempDir::new("hyperyap-model-truncated");
    write_complete_model(tmp.path());
    fs::write(tmp.path().join("vocab.txt"), vec![b'a'; 63]).unwrap();
    assert!(!is_valid_model_dir(tmp.path()));
    fs::write(tmp.path().join("vocab.txt"), vec![b'a'; 64]).unwrap();
    assert!(is_valid_model_dir(tmp.path()));
}

#[test]
fn error_bodies_from_failed_downloads_are_rejected() {
    let bodies = [
        "   <html><head><title>404</title></head><body>not found</body></html>   ",
        "<!doctype html><html><body>Rate limited by CDN gateway for this asset</body></html>",
        "Entry not found: the requested file is missing from this revision of the repository",
    ];
    for body in bodies {
        let tmp = TempDir::new("hyperyap-model-errbody");
        write_complete_model(tmp.path());
        fs::write(tmp.path().join("nemo128.onnx"), body).unwrap();
        assert!(!is_valid_model_dir(tmp.path()), "body {body:?}");
    }
}

#[test]
fn non_directory_and_missing_paths_are_invalid() {
    let tmp = TempDir::new("hyperyap-model-notdir");
    let file = tmp.path().join("model-as-file");
    fs::write(&file, fake_payload()).unwrap();
    assert!(!is_valid_model_dir(&file));
    assert!(!is_valid_model_dir(&tmp.path().join("does-not-exist")));
}

#[test]
fn required_file_that_is_a_directory_is_invalid() {
    let tmp = TempDir::new("hyperyap-model-subdir");
    write_complete_model(tmp.path());
    fs::remove_file(tmp.path().join("vocab.txt")).unwrap();
    fs::create_dir_all(tmp.path().join("vocab.txt")).unwrap();
    assert!(!is_valid_model_dir(tmp.path()));
}

#[cfg(unix)]
#[test]
fn symlinked_model_dir_and_files_are_rejected() {
    let tmp = TempDir::new("hyperyap-model-symlink");
    let real = tmp.path().join("real");
    write_complete_model(&real);
    let link = tmp.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(is_valid_model_dir(&real));
    assert!(!is_valid_model_dir(&link));

    let target = tmp.path().join("outside-vocab.txt");
    fs::write(&target, fake_payload()).unwrap();
    fs::remove_file(real.join("vocab.txt")).unwrap();
    std::os::unix::fs::symlink(&target, real.join("vocab.txt")).unwrap();
    assert!(!is_valid_model_dir(&real));
}

#[test]
fn allowlist_trims_but_rejects_lookalikes() {
    assert!(is_allowlisted_model_id(&format!("  {DEFAULT_MODEL_ID}\n")));
    assert!(!is_allowlisted_model_id(&DEFAULT_MODEL_ID.to_uppercase()));
    assert!(!is_allowlisted_model_id(&format!("{DEFAULT_MODEL_ID}/")));
    assert!(!is_allowlisted_model_id(&format!("{DEFAULT_MODEL_ID}\\..")));
    assert!(!is_allowlisted_model_id(&format!(
        "resources/{DEFAULT_MODEL_ID}"
    )));
    assert!(!is_allowlisted_model_id("parakeet-tdt-0.6b-v2"));
}

#[test]
fn display_name_fallback_title_cases_unknown_ids() {
    assert_eq!(
        display_name_for_model("my-custom_model--v1"),
        "My Custom Model V1"
    );
    assert_eq!(display_name_for_model("x"), "X");
    assert_eq!(display_name_for_model(""), "");
    assert_eq!(
        display_name_for_model(UNIFIED_EN_SMOOTHQUANT_PILOT_MODEL_ID),
        "Parakeet Unified EN 0.6B SmoothQuant INT8"
    );
}

#[test]
fn dedupe_paths_keeps_first_occurrence_order() {
    let tmp = TempDir::new("hyperyap-model-dedupe");
    let a = tmp.path().join("a");
    let b = tmp.path().join("b");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    let a_dotted = tmp.path().join("b").join("..").join("a");
    let deduped = dedupe_paths(vec![a.clone(), b.clone(), a_dotted, a.clone()]);
    assert_eq!(deduped, vec![a, b]);
}

#[test]
fn dedupe_paths_keeps_nonexistent_distinct_roots() {
    // Unresolvable roots (e.g. a not-yet-created app_data_dir) are compared lexically.
    let roots = vec![
        PathBuf::from("hyperyap-nonexistent-root-1/resources"),
        PathBuf::from("hyperyap-nonexistent-root-2/resources"),
        PathBuf::from("hyperyap-nonexistent-root-1/resources"),
    ];
    assert_eq!(dedupe_paths(roots).len(), 2);
}

#[cfg(windows)]
#[test]
fn dedupe_paths_is_case_insensitive_on_windows() {
    let tmp = TempDir::new("hyperyap-model-case");
    let lower = tmp.path().join("resources");
    fs::create_dir_all(&lower).unwrap();
    let upper = tmp.path().join("RESOURCES");
    assert_eq!(dedupe_paths(vec![lower.clone(), upper]), vec![lower]);
}

#[test]
fn resolve_in_roots_prefers_first_valid_root_and_rejects_traversal() {
    let tmp = TempDir::new("hyperyap-model-roots");
    let empty_root = tmp.path().join("root-a");
    let valid_root_1 = tmp.path().join("root-b");
    let valid_root_2 = tmp.path().join("root-c");
    fs::create_dir_all(&empty_root).unwrap();
    write_complete_model(&valid_root_1.join(DEFAULT_MODEL_ID));
    write_complete_model(&valid_root_2.join(DEFAULT_MODEL_ID));

    let roots = vec![empty_root, valid_root_1.clone(), valid_root_2];
    assert_eq!(
        resolve_in_roots(&roots, DEFAULT_MODEL_ID),
        Some(valid_root_1.join(DEFAULT_MODEL_ID))
    );
    assert_eq!(
        resolve_in_roots(&roots, &format!("  {DEFAULT_MODEL_ID}  ")),
        Some(valid_root_1.join(DEFAULT_MODEL_ID))
    );
    assert_eq!(resolve_in_roots(&roots, "../escape"), None);
    assert_eq!(
        resolve_in_roots(&roots, &format!("sub/{DEFAULT_MODEL_ID}")),
        None
    );
    assert_eq!(
        resolve_in_roots(&roots, &format!("sub\\{DEFAULT_MODEL_ID}")),
        None
    );
    assert_eq!(resolve_in_roots(&roots, "unlisted-model"), None);
    assert_eq!(resolve_in_roots(&roots, ""), None);
}

#[test]
fn env_model_dir_from_handles_unset_empty_valid_and_incomplete() {
    assert_eq!(env_model_dir_from(None).unwrap(), None);
    assert_eq!(env_model_dir_from(Some("")).unwrap(), None);
    assert_eq!(env_model_dir_from(Some("   \t\n ")).unwrap(), None);

    let tmp = TempDir::new("hyperyap-env-model-dir");
    let incomplete = tmp.path().join("incomplete");
    fs::create_dir_all(&incomplete).unwrap();
    let err = env_model_dir_from(Some(&incomplete.to_string_lossy()))
        .expect_err("incomplete env model dir must fail");
    assert!(err.to_string().contains(ENV_MODEL_DIR));

    let valid = tmp.path().join("valid");
    write_complete_model(&valid);
    assert_eq!(
        env_model_dir_from(Some(&format!("  {}  ", valid.display()))).unwrap(),
        Some(valid)
    );
}
