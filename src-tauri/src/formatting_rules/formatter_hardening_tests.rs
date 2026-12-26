// Hermetic hardening tests for text post-processing and punctuation rules.
// Pure string transforms; no audio, model or LLM involvement.
use super::super::types::{BuiltInOptions, FormattingRule};
use super::*;

fn rule(trigger: &str, replacement: &str, mode: MatchMode) -> FormattingRule {
    FormattingRule {
        id: format!("rule-{trigger}"),
        trigger: trigger.to_string(),
        replacement: replacement.to_string(),
        enabled: true,
        match_mode: mode,
    }
}

fn settings(built_in: BuiltInOptions, rules: Vec<FormattingRule>) -> FormattingSettings {
    FormattingSettings { built_in, rules }
}

fn no_builtins() -> BuiltInOptions {
    BuiltInOptions {
        short_text_correction: 0,
        space_before_punctuation: false,
        trailing_space: false,
        convert_text_numbers: false,
        ..BuiltInOptions::default()
    }
}

#[test]
fn space_before_question_and_exclamation() {
    assert_eq!(add_space_before_punctuation("Really?"), "Really ?");
    assert_eq!(add_space_before_punctuation("Wow! Great!"), "Wow ! Great !");
    assert_eq!(add_space_before_punctuation("Already ?"), "Already ?");
    assert_eq!(add_space_before_punctuation("?leading"), "?leading");
    assert_eq!(add_space_before_punctuation("line\n?"), "line\n?");
    assert_eq!(add_space_before_punctuation("tab\t!"), "tab\t!");
    assert_eq!(add_space_before_punctuation("Ça va?"), "Ça va ?");
    assert_eq!(add_space_before_punctuation("no change."), "no change.");
    assert_eq!(add_space_before_punctuation(""), "");
}

#[test]
fn space_before_punctuation_keeps_interrobang_together() {
    assert_eq!(add_space_before_punctuation("What?!"), "What ?!");
    assert_eq!(add_space_before_punctuation("No!!"), "No !!");
}

#[test]
fn convert_text_numbers_english_and_unknown_language_fallback() {
    let en = convert_text_numbers("I have twenty one apples", "en", 0.0);
    assert!(en.contains("21"), "{en}");
    let fallback = convert_text_numbers("I have twenty one apples", "xx-unknown", 0.0);
    assert_eq!(fallback, en, "unknown language must fall back to English");
    let fr = convert_text_numbers("j'ai vingt et un ans", "fr", 0.0);
    assert!(fr.contains("21"), "{fr}");
    assert_eq!(convert_text_numbers("", "en", 0.0), "");
}

#[test]
fn pipeline_applies_rules_then_punctuation_then_trailing_space() {
    let built_in = BuiltInOptions {
        short_text_correction: 0,
        space_before_punctuation: true,
        trailing_space: true,
        ..BuiltInOptions::default()
    };
    let rules = vec![rule("question mark", "?", MatchMode::Exact)];
    let out = apply_formatting(
        "is it ready question mark".into(),
        &settings(built_in, rules),
    );
    assert_eq!(out, "is it ready ? ");
}

#[test]
fn trailing_space_is_not_duplicated_or_added_after_newline() {
    let built_in = BuiltInOptions {
        short_text_correction: 0,
        trailing_space: true,
        ..BuiltInOptions::default()
    };
    let s = settings(built_in, vec![]);
    assert_eq!(apply_formatting("hello world ".into(), &s), "hello world ");
    assert_eq!(
        apply_formatting("hello world\n".into(), &s),
        "hello world\n"
    );
    assert_eq!(apply_formatting("hello world".into(), &s), "hello world ");
}

#[test]
fn short_text_skips_trailing_space() {
    // Default options: short text threshold 3 and trailing_space on.
    let s = FormattingSettings::default();
    assert_eq!(apply_formatting("Hello.".into(), &s), "hello");
    assert_eq!(
        apply_formatting("This is a longer sentence.".into(), &s),
        "This is a longer sentence. "
    );
}

#[test]
fn whitespace_only_text_is_not_treated_as_short() {
    let s = FormattingSettings::default();
    // word_count == 0 so short-text correction is skipped and trailing space applies.
    assert_eq!(apply_formatting("".into(), &s), " ");
}

#[test]
fn disabled_and_empty_trigger_rules_are_skipped() {
    let mut disabled = rule("hello", "bye", MatchMode::Exact);
    disabled.enabled = false;
    let empty = rule("", "X", MatchMode::Exact);
    let out = apply_formatting(
        "hello there".into(),
        &settings(no_builtins(), vec![disabled, empty]),
    );
    assert_eq!(out, "hello there");
}

#[test]
fn rules_apply_in_order() {
    let rules = vec![
        rule("alpha", "beta", MatchMode::Exact),
        rule("beta", "gamma", MatchMode::Exact),
    ];
    let out = apply_formatting("alpha".into(), &settings(no_builtins(), rules));
    assert_eq!(out, "gamma");
}

#[test]
fn exact_mode_is_case_sensitive_literal() {
    assert_eq!(
        apply_custom_rule("Star *bold* star", "*", "", &MatchMode::Exact),
        "Star bold star"
    );
    assert_eq!(
        apply_custom_rule("Hello hello", "hello", "hi", &MatchMode::Exact),
        "Hello hi"
    );
    assert_eq!(
        apply_custom_rule("a.b.c", ".", "-", &MatchMode::Exact),
        "a-b-c"
    );
}

#[test]
fn regex_mode_supports_captures_and_survives_invalid_patterns() {
    assert_eq!(
        apply_custom_rule(
            "call 555 1234",
            r"(\d{3}) (\d{4})",
            "$1-$2",
            &MatchMode::Regex
        ),
        "call 555-1234"
    );
    assert_eq!(
        apply_custom_rule("unchanged text", r"(unclosed", "x", &MatchMode::Regex),
        "unchanged text"
    );
}

#[test]
fn smart_mode_escapes_trigger_metacharacters_and_dollar_replacements() {
    assert_eq!(
        apply_custom_rule("I write c++ daily", "c++", "C plus plus", &MatchMode::Smart),
        "I write C plus plus daily"
    );
    assert_eq!(
        apply_custom_rule(
            "it costs five dollars",
            "five dollars",
            "$5",
            &MatchMode::Smart
        ),
        "it costs $5"
    );
    assert_eq!(
        apply_custom_rule("price is $1", "price", "${pre}cost", &MatchMode::Smart),
        "${pre}cost is $1"
    );
}

#[test]
fn smart_mode_handles_multiple_occurrences_and_comma_prefix() {
    assert_eq!(
        apply_custom_rule(
            "gonna, gonna. Gonna",
            "gonna",
            "going to",
            &MatchMode::Smart
        ),
        "going to going to going to"
    );
}

#[test]
fn smart_mode_does_not_replace_inside_words() {
    assert_eq!(
        apply_custom_rule("concatenate the cat", "cat", "dog", &MatchMode::Smart),
        "concatenate the dog"
    );
    assert_eq!(
        apply_custom_rule("commas are not a comma", "comma", ",", &MatchMode::Smart),
        "commas are not a ,"
    );
    assert_eq!(
        apply_custom_rule(
            "The story of the repository history",
            "tory",
            "tauri",
            &MatchMode::Smart
        ),
        "The story of the repository history"
    );
    assert_eq!(
        apply_custom_rule("I use tory, daily", "tory", "tauri", &MatchMode::Smart),
        "I use tauri daily"
    );
    assert_eq!(apply_custom_rule("a**b", "**", "", &MatchMode::Smart), "ab");
}

#[test]
fn legacy_rule_json_migrates_match_mode() {
    let exact: FormattingRule = serde_json::from_str(
        r#"{"id":"1","trigger":"a","replacement":"b","enabled":true,"exact_match":true}"#,
    )
    .unwrap();
    assert_eq!(exact.match_mode, MatchMode::Exact);

    let smart: FormattingRule = serde_json::from_str(
        r#"{"id":"2","trigger":"a","replacement":"b","enabled":true,"exact_match":false}"#,
    )
    .unwrap();
    assert_eq!(smart.match_mode, MatchMode::Smart);

    let default_mode: FormattingRule =
        serde_json::from_str(r#"{"id":"3","trigger":"a","replacement":"b","enabled":true}"#)
            .unwrap();
    assert_eq!(default_mode.match_mode, MatchMode::Smart);

    let explicit_wins: FormattingRule = serde_json::from_str(
        r#"{"id":"4","trigger":"a","replacement":"b","enabled":true,"exact_match":true,"match_mode":"regex"}"#,
    )
    .unwrap();
    assert_eq!(explicit_wins.match_mode, MatchMode::Regex);

    // Serialization writes only the new field.
    let out = serde_json::to_value(&explicit_wins).unwrap();
    assert_eq!(out["match_mode"], "regex");
    assert!(out.get("exact_match").is_none());
}

#[test]
fn builtin_options_partial_json_uses_defaults() {
    let opts: BuiltInOptions = serde_json::from_str(r#"{"trailing_space":false}"#).unwrap();
    assert!(!opts.trailing_space);
    assert_eq!(opts.short_text_correction, 3);
    assert_eq!(opts.text_numbers_language, "en");
    let s: FormattingSettings = serde_json::from_str(r#"{"built_in":{},"rules":[]}"#).unwrap();
    assert!(s.rules.is_empty());
    assert!(serde_json::from_str::<FormattingSettings>(r#"{"rules":[]}"#).is_err());
}

#[test]
fn smart_word_boundary_matches_perl_word_unicode_edges() {
    // Unicode Number, Other (No) like '²' and '½' are \W in regex PERL_WORD
    assert_eq!(
        apply_custom_rule("10 m²", "m²", "sq m", &MatchMode::Smart),
        "10 sq m"
    );
    assert_eq!(
        apply_custom_rule("add ½ cup", "½", "0.5", &MatchMode::Smart),
        "add 0.5 cup"
    );

    // NFD combining marks are \w in regex PERL_WORD: must not match inside longer words
    let nfd = "cafe\u{0301}";
    assert_eq!(
        apply_custom_rule("cafe\u{0301}teria", nfd, "COFFEE", &MatchMode::Smart),
        "cafe\u{0301}teria"
    );
    assert_eq!(
        apply_custom_rule("a cafe\u{0301} here", nfd, "COFFEE", &MatchMode::Smart),
        "a COFFEE here"
    );

    // NFC accented words and contractions continue to respect word boundaries
    assert_eq!(
        apply_custom_rule("un café noir", "café", "espresso", &MatchMode::Smart),
        "un espresso noir"
    );
    assert_eq!(
        apply_custom_rule("don't stop", "don't", "do not", &MatchMode::Smart),
        "do not stop"
    );
    assert_eq!(
        apply_custom_rule("the cat's meow", "cat's", "feline", &MatchMode::Smart),
        "the feline meow"
    );
}
