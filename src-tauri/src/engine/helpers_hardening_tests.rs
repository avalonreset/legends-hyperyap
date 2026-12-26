// Hermetic hardening tests for ASR timestamp post-processing (BL-049).
// Feeds synthetic decoder output; no ONNX model or audio is loaded.
use super::*;

fn result(text: &str, tokens: &[&str], timestamps: &[f32]) -> TimestampedResult {
    TimestampedResult {
        text: text.to_string(),
        tokens: tokens.iter().map(|t| t.to_string()).collect(),
        timestamps: timestamps.to_vec(),
    }
}

fn texts(segments: &[TranscriptionSegment]) -> Vec<&str> {
    segments.iter().map(|s| s.text.as_str()).collect()
}

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

#[test]
fn token_granularity_keeps_every_raw_token_and_pads_the_last() {
    let r = result(
        "Hi there.",
        &["Hi", " ", " the", "re", "."],
        &[0.0, 0.2, 0.3, 0.5, 0.7],
    );
    let segs = convert_timestamps(&r, TimestampGranularity::Token);
    assert_eq!(texts(&segs), vec!["Hi", " ", " the", "re", "."]);
    assert!(approx(segs[0].end, 0.2));
    assert!(approx(segs[4].start, 0.7));
    assert!(approx(segs[4].end, 0.75), "last token gets +0.05s");
}

#[test]
fn token_granularity_truncates_to_shorter_of_tokens_and_timestamps() {
    let r = result("a b c", &["a", " b", " c"], &[0.0, 1.0]);
    let segs = convert_timestamps(&r, TimestampGranularity::Token);
    assert_eq!(texts(&segs), vec!["a", " b"]);
    // The second token still sees no successor timestamp and gets the default pad.
    assert!(approx(segs[1].end, 1.05));
}

#[test]
fn word_granularity_merges_subword_pieces_and_skips_blanks() {
    let r = result(
        "Hello world. Bye!",
        &[" Hel", "lo", " ", " world", ".", "  ", " Bye", "!"],
        &[0.0, 0.1, 0.2, 0.3, 0.6, 0.7, 0.8, 1.0],
    );
    let segs = convert_timestamps(&r, TimestampGranularity::Word);
    assert_eq!(texts(&segs), vec!["Hello", "world.", "Bye!"]);
    assert!(approx(segs[0].start, 0.0) && approx(segs[0].end, 0.2));
    assert!(approx(segs[1].start, 0.3) && approx(segs[1].end, 0.7));
    assert!(approx(segs[2].start, 0.8) && approx(segs[2].end, 1.05));
}

#[test]
fn segment_granularity_splits_on_sentence_terminators() {
    let r = result(
        "One. Two? Three! four",
        &[" One", ".", " Two", "?", " Three", "!", " four"],
        &[0.0, 0.4, 0.5, 0.9, 1.0, 1.4, 1.5],
    );
    let segs = convert_timestamps(&r, TimestampGranularity::Segment);
    assert_eq!(texts(&segs), vec!["One.", "Two?", "Three!", "four"]);
    assert!(approx(segs[0].start, 0.0) && approx(segs[0].end, 0.5));
    assert!(approx(segs[3].start, 1.5) && approx(segs[3].end, 1.55));
}

#[test]
fn segment_without_punctuation_is_one_segment() {
    let r = result(
        "no punctuation here",
        &[" no", " punct", "uation", " here"],
        &[0.0, 0.2, 0.4, 0.6],
    );
    let segs = convert_timestamps(&r, TimestampGranularity::Segment);
    assert_eq!(texts(&segs), vec!["no punctuation here"]);
    assert!(approx(segs[0].start, 0.0) && approx(segs[0].end, 0.65));
}

#[test]
fn empty_tokens_with_text_yield_single_untimed_segment() {
    let r = result("fallback text", &[], &[]);
    let segs = convert_timestamps(&r, TimestampGranularity::Segment);
    assert_eq!(texts(&segs), vec!["fallback text"]);
    assert!(approx(segs[0].start, 0.0) && approx(segs[0].end, 0.0));
    // Word level has no word data to emit in that fallback.
    assert!(convert_timestamps(&r, TimestampGranularity::Word).is_empty());
    assert!(convert_timestamps(&r, TimestampGranularity::Token).is_empty());
}

#[test]
fn empty_and_blank_inputs_yield_nothing() {
    for g in [
        TimestampGranularity::Token,
        TimestampGranularity::Word,
        TimestampGranularity::Segment,
    ] {
        assert!(convert_timestamps(&result("", &[], &[]), g).is_empty());
        assert!(convert_timestamps(&result("   ", &[], &[]), g).is_empty());
    }
    let blanks = result("", &[" ", "  "], &[0.0, 0.1]);
    assert!(convert_timestamps(&blanks, TimestampGranularity::Word).is_empty());
    assert!(convert_timestamps(&blanks, TimestampGranularity::Segment).is_empty());
    assert_eq!(
        convert_timestamps(&blanks, TimestampGranularity::Token).len(),
        2
    );
}

#[test]
fn tokens_without_timestamps_use_text_fallback() {
    let r = result("text only", &["text", " only"], &[]);
    let segs = convert_timestamps(&r, TimestampGranularity::Segment);
    assert_eq!(texts(&segs), vec!["text only"]);
}
