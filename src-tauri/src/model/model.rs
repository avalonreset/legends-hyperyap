use anyhow::Result;
use log::{debug, warn};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};

pub const DEFAULT_MODEL_ID: &str = "parakeet-tdt-0.6b-v2-smcleod-int8";
pub const DEFAULT_MODEL_HF_REVISION: &str = "d64884b484b919e9656d0b70cb95dfdc98852bef";
pub const PARAKEET_V3_MODEL_ID: &str = "parakeet-tdt-0.6b-v3-int8";
pub const UNIFIED_EN_SMOOTHQUANT_PILOT_MODEL_ID: &str =
    "parakeet-unified-en-0.6b-smoothquant-pilot-int8";

pub const SHARED_ASR_MODEL_ALLOWLIST: &[&str] = &[
    DEFAULT_MODEL_ID,
    PARAKEET_V3_MODEL_ID,
    UNIFIED_EN_SMOOTHQUANT_PILOT_MODEL_ID,
];

pub fn is_allowlisted_model_id(model_id: &str) -> bool {
    let trimmed = model_id.trim();
    SHARED_ASR_MODEL_ALLOWLIST.contains(&trimmed)
}

const ENV_MODEL_ID: &str = "HYPERYAP_ASR_MODEL_ID";
const ENV_MODEL_DIR: &str = "HYPERYAP_ASR_MODEL_DIR";
const REQUIRED_MODEL_FILES: &[&str] = &[
    "encoder-model.int8.onnx",
    "decoder_joint-model.int8.onnx",
    "nemo128.onnx",
    "vocab.txt",
];

pub const EXPECTED_DEFAULT_MODEL_SHA256: &[(&str, &str)] = &[
    (
        "encoder-model.int8.onnx",
        "464e6ba9e9ee681361b52801d90f13be3cf01a9252a584f14023dab6197aedf9",
    ),
    (
        "decoder_joint-model.int8.onnx",
        "93fbb1856f8f897004a15793e7b78953879003e03fdac56dc76b76ccc2ce6505",
    ),
    (
        "nemo128.onnx",
        "34a4d9e18f9ebf7e69bbfb502a793d2a4c19ba538cd76db8abc5d3df0b2b74a5",
    ),
    (
        "vocab.txt",
        "ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d",
    ),
];

#[derive(Debug, Clone, Serialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub path: String,
    pub source: String,
    pub selected: bool,
    pub available: bool,
}

pub struct Model {
    app_handle: AppHandle,
}

impl Model {
    pub fn new(app_handle: AppHandle) -> Result<Self> {
        Ok(Self { app_handle })
    }

    pub fn selected_model_id(&self) -> String {
        if let Ok(model_id) = std::env::var(ENV_MODEL_ID) {
            let model_id = model_id.trim();
            if !model_id.is_empty() {
                return model_id.to_string();
            }
        }

        let model_id = crate::settings::load_settings(&self.app_handle).asr_model;
        if model_id.trim().is_empty() {
            DEFAULT_MODEL_ID.to_string()
        } else {
            model_id
        }
    }

    pub fn get_model_path(&self) -> Result<PathBuf> {
        if let Some(model_path) = self.env_model_dir()? {
            debug!(
                "Using model override from {ENV_MODEL_DIR}: {}",
                model_path.display()
            );
            return Ok(model_path);
        }

        let selected_model_id = self.selected_model_id();
        let mut candidate_ids = vec![selected_model_id.clone()];
        if selected_model_id != DEFAULT_MODEL_ID {
            candidate_ids.push(DEFAULT_MODEL_ID.to_string());
        }

        let mut attempted = Vec::new();
        for model_id in candidate_ids {
            match self.resolve_model_path_for_id(&model_id) {
                Some(model_path) => {
                    if model_id != selected_model_id {
                        warn!(
                            "Selected ASR model '{}' was unavailable; falling back to '{}'",
                            selected_model_id, model_id
                        );
                    }
                    debug!("Model '{}' found at: {}", model_id, model_path.display());
                    return Ok(model_path);
                }
                None => attempted.push(model_id),
            }
        }

        let expected_digests = EXPECTED_DEFAULT_MODEL_SHA256
            .iter()
            .map(|(f, h)| format!("{f} (sha256:{})", &h[..12]))
            .collect::<Vec<_>>()
            .join(", ");
        anyhow::bail!(
            "ASR model '{}' (pinned revision {}) not found or incomplete. Attempted: {}. \
            Expected files in each model folder: {} [{}].",
            selected_model_id,
            DEFAULT_MODEL_HF_REVISION,
            attempted.join(", "),
            REQUIRED_MODEL_FILES.join(", "),
            expected_digests
        )
    }

    pub fn resolve_model_path_for_id(&self, model_id: &str) -> Option<PathBuf> {
        let model_id = sanitize_allowlisted_model_id(model_id)?;

        let roots = self.model_roots();
        if let Some(found) = resolve_in_roots(&roots, model_id) {
            return Some(found);
        }

        if let Some(model_path) =
            crate::utils::resources::resolve_resource_path(&self.app_handle, model_id)
        {
            if is_valid_model_dir(&model_path) {
                return Some(model_path);
            }
        }

        None
    }

    pub fn list_available_models(&self) -> Vec<ModelInfo> {
        let selected = self.selected_model_id();
        let mut models = BTreeMap::<String, ModelInfo>::new();

        for root in self.model_roots() {
            let source = root.display().to_string();
            if let Ok(entries) = fs::read_dir(&root) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if !is_valid_model_dir(&path) {
                        continue;
                    }

                    let id = entry.file_name().to_string_lossy().to_string();
                    if !is_allowlisted_model_id(&id) {
                        continue;
                    }
                    models.entry(id.clone()).or_insert_with(|| ModelInfo {
                        name: display_name_for_model(&id),
                        selected: id == selected,
                        available: true,
                        source: source.clone(),
                        path: path.to_string_lossy().to_string(),
                        id,
                    });
                }
            }
        }

        for id in SHARED_ASR_MODEL_ALLOWLIST {
            let id = *id;
            models.entry(id.to_string()).or_insert_with(|| ModelInfo {
                id: id.to_string(),
                name: display_name_for_model(id),
                path: String::new(),
                source: "expected".to_string(),
                selected: id == selected,
                available: false,
            });
        }

        models.into_values().collect()
    }

    pub fn is_available(&self) -> bool {
        self.get_model_path().is_ok()
    }

    fn env_model_dir(&self) -> Result<Option<PathBuf>> {
        let value = std::env::var(ENV_MODEL_DIR).ok();
        env_model_dir_from(value.as_deref())
    }

    fn model_roots(&self) -> Vec<PathBuf> {
        let mut roots = Vec::new();

        for relative_path in ["../resources", "_up_/resources", "resources"] {
            if let Ok(path) = self
                .app_handle
                .path()
                .resolve(relative_path, tauri::path::BaseDirectory::Resource)
            {
                roots.push(path);
            }
        }

        if let Ok(app_data_dir) = self.app_handle.path().app_data_dir() {
            roots.push(app_data_dir.join("resources"));
        }

        if let Ok(exe_path) = std::env::current_exe() {
            if let Some(exe_dir) = exe_path.parent() {
                roots.push(exe_dir.join("_up_").join("resources"));
            }
        }

        dedupe_paths(roots)
    }
}

fn sanitize_allowlisted_model_id(model_id: &str) -> Option<&str> {
    let model_id = model_id.trim();
    if model_id.is_empty()
        || model_id.contains("..")
        || model_id.contains(['/', '\\'])
        || !is_allowlisted_model_id(model_id)
    {
        return None;
    }
    Some(model_id)
}

fn resolve_in_roots(roots: &[PathBuf], model_id: &str) -> Option<PathBuf> {
    let model_id = sanitize_allowlisted_model_id(model_id)?;
    for root in roots {
        let candidate = root.join(model_id);
        if is_valid_model_dir(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn env_model_dir_from(value: Option<&str>) -> Result<Option<PathBuf>> {
    let Some(raw) = value else {
        return Ok(None);
    };
    let model_dir = raw.trim();
    if model_dir.is_empty() {
        return Ok(None);
    }

    let path = PathBuf::from(model_dir);
    if is_valid_model_dir(&path) {
        Ok(Some(path))
    } else {
        anyhow::bail!(
            "{} points at an incomplete ASR model directory: {}. Expected files: {}",
            ENV_MODEL_DIR,
            path.display(),
            REQUIRED_MODEL_FILES.join(", ")
        )
    }
}

pub fn is_valid_model_dir(path: &Path) -> bool {
    let Ok(dir_meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return false;
    }

    REQUIRED_MODEL_FILES.iter().all(|file_name| {
        let candidate = path.join(file_name);
        let Ok(meta) = fs::symlink_metadata(&candidate) else {
            return false;
        };
        if meta.file_type().is_symlink() || !meta.is_file() || meta.len() < 64 {
            return false;
        }
        // Reject HTML error bodies saved by failed/redirected downloads
        if let Ok(mut file) = fs::File::open(&candidate) {
            use std::io::Read;
            let mut prefix = [0u8; 32];
            if let Ok(n) = file.read(&mut prefix) {
                let head = String::from_utf8_lossy(&prefix[..n]).to_ascii_lowercase();
                if head.trim_start().starts_with("<!doctype")
                    || head.trim_start().starts_with("<html")
                    || head.trim_start().starts_with("entry not found")
                {
                    return false;
                }
            }
        }
        true
    })
}

fn display_name_for_model(id: &str) -> String {
    match id {
        DEFAULT_MODEL_ID => "Parakeet TDT 0.6B v2 INT8 (English)".to_string(),
        PARAKEET_V3_MODEL_ID => "Parakeet TDT 0.6B v3 INT8 (Multilingual)".to_string(),
        UNIFIED_EN_SMOOTHQUANT_PILOT_MODEL_ID => {
            "Parakeet Unified EN 0.6B SmoothQuant INT8".to_string()
        }
        other => other
            .split(['-', '_'])
            .filter(|part| !part.is_empty())
            .map(|part| {
                let mut chars = part.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn dedupe_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut deduped = Vec::new();

    for path in paths {
        let key = path
            .canonicalize()
            .unwrap_or_else(|_| path.clone())
            .to_string_lossy()
            .to_lowercase();
        if seen.insert(key) {
            deduped.push(path);
        }
    }

    deduped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_valid_model_dir_rejects_html_error_body() {
        let dir = std::env::temp_dir().join(format!("hyperyap-model-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (name, _) in EXPECTED_DEFAULT_MODEL_SHA256 {
            fs::write(
                dir.join(name),
                "<!DOCTYPE html><html><body>Error 502 Bad Gateway from CDN</body></html>",
            )
            .unwrap();
        }
        assert!(!is_valid_model_dir(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_pinned_model_constants_are_sha256_aligned() {
        assert_eq!(DEFAULT_MODEL_HF_REVISION.len(), 40);
        assert_eq!(
            EXPECTED_DEFAULT_MODEL_SHA256.len(),
            REQUIRED_MODEL_FILES.len()
        );
        for (_, digest) in EXPECTED_DEFAULT_MODEL_SHA256 {
            assert_eq!(digest.len(), 64);
        }
    }

    #[test]
    fn test_shared_asr_allowlist_and_display_names() {
        assert!(SHARED_ASR_MODEL_ALLOWLIST.contains(&DEFAULT_MODEL_ID));
        assert!(SHARED_ASR_MODEL_ALLOWLIST.contains(&PARAKEET_V3_MODEL_ID));
        assert!(SHARED_ASR_MODEL_ALLOWLIST.contains(&UNIFIED_EN_SMOOTHQUANT_PILOT_MODEL_ID));
        assert_eq!(
            display_name_for_model(DEFAULT_MODEL_ID),
            "Parakeet TDT 0.6B v2 INT8 (English)"
        );
        assert_eq!(
            display_name_for_model(PARAKEET_V3_MODEL_ID),
            "Parakeet TDT 0.6B v3 INT8 (Multilingual)"
        );
        assert!(is_allowlisted_model_id(DEFAULT_MODEL_ID));
        assert!(is_allowlisted_model_id(PARAKEET_V3_MODEL_ID));
        assert!(is_allowlisted_model_id(
            UNIFIED_EN_SMOOTHQUANT_PILOT_MODEL_ID
        ));
        assert!(!is_allowlisted_model_id("untrusted-custom-model"));
        assert!(!is_allowlisted_model_id(
            "../parakeet-tdt-0.6b-v2-smcleod-int8"
        ));
        assert!(!is_allowlisted_model_id(""));
    }
}

#[cfg(test)]
#[path = "model_hardening_tests.rs"]
mod hardening_tests;
