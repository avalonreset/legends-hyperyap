// Hermetic hardening tests for missing-model error paths (BL-049).
// No real model is loaded or downloaded and no audio device is opened: every case
// points the engine at an empty or synthetic temp directory.
use super::*;

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("hyperyap-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn transcribe_without_loaded_model_is_a_clean_error() {
    let mut engine = ParakeetEngine::new();
    assert!(engine.model.is_none());
    let err = engine
        .transcribe_samples(vec![0.0; 1600], None)
        .expect_err("must not transcribe without a model");
    assert!(err.to_string().contains("Model not loaded"), "{err}");
}

#[test]
fn loading_from_empty_model_dir_fails_and_leaves_engine_unloaded() {
    let dir = TempDir::new("empty-model");
    let mut engine = ParakeetEngine::default();
    let result = engine.load_model_with_params(&dir.0, ParakeetModelParams::default());
    assert!(result.is_err(), "empty model dir must not load");
    assert!(engine.model.is_none());
    assert!(engine.loaded_model_path.is_none());
}

#[test]
fn loading_from_missing_model_dir_fails() {
    let dir = TempDir::new("missing-model");
    let missing = dir.0.join("not-there");
    let mut engine = ParakeetEngine::new();
    assert!(engine
        .load_model_with_params(&missing, ParakeetModelParams::default())
        .is_err());
    assert!(engine.loaded_model_path.is_none());
}

#[test]
fn missing_vocab_is_an_io_error() {
    let dir = TempDir::new("no-vocab");
    match ParakeetModel::load_vocab(&dir.0) {
        Err(ParakeetError::Io(e)) => assert_eq!(e.kind(), std::io::ErrorKind::NotFound),
        Err(other) => panic!("unexpected error: {other}"),
        Ok(_) => panic!("missing vocab must fail"),
    }
}

#[test]
fn indexed_vocab_without_blank_token_is_rejected() {
    let dir = TempDir::new("no-blk");
    std::fs::write(dir.0.join("vocab.txt"), "<unk> 0\n\u{2581}a 1\n").unwrap();
    match ParakeetModel::load_vocab(&dir.0) {
        Err(ParakeetError::Io(e)) => {
            assert_eq!(e.kind(), std::io::ErrorKind::InvalidData);
            assert!(e.to_string().contains("<blk>"));
        }
        Err(other) => panic!("unexpected error: {other}"),
        Ok(_) => panic!("vocab without <blk> must fail"),
    }
}

#[test]
fn plain_vocab_reserves_unk_slot_and_appends_blank() {
    let dir = TempDir::new("plain-vocab");
    std::fs::write(dir.0.join("vocab.txt"), "a\n\nb\n<unk>\nc   \n").unwrap();
    let (vocab, blank) = ParakeetModel::load_vocab(&dir.0).unwrap();
    assert_eq!(vocab, vec!["", "a", "b", "", "c"]);
    assert_eq!(blank, 5);
}

#[test]
fn sparse_indexed_vocab_fills_gaps_with_empty_tokens() {
    let dir = TempDir::new("sparse-vocab");
    std::fs::write(dir.0.join("vocab.txt"), "\u{2581}hi 2\n<blk> 4\n").unwrap();
    let (vocab, blank) = ParakeetModel::load_vocab(&dir.0).unwrap();
    assert_eq!(vocab, vec!["", "", " hi", "", "<blk>"]);
    assert_eq!(blank, 4);
}

#[test]
fn empty_vocab_file_yields_only_reserved_slot() {
    let dir = TempDir::new("empty-vocab");
    std::fs::write(dir.0.join("vocab.txt"), "").unwrap();
    let (vocab, blank) = ParakeetModel::load_vocab(&dir.0).unwrap();
    assert_eq!(vocab, vec![""]);
    assert_eq!(blank, 1);
}
