// Hermetic hardening tests for LLM endpoint URL validation and API-key transport
// guards (BL-049). Pure URL parsing; no network, no keyring access.
use super::*;

#[test]
fn validate_url_accepts_http_and_https_hosts() {
    assert!(validate_url("https://api.example.com/v1").is_ok());
    assert!(validate_url("http://localhost:11434/api/chat").is_ok());
    assert!(validate_url("http://[::1]:8080").is_ok());
    assert!(validate_url("http://10.0.0.5:11434").is_ok());
}

#[test]
fn validate_url_rejects_bad_scheme_format_and_userinfo() {
    assert_eq!(validate_url("not a url").unwrap_err(), "Invalid URL format");
    assert_eq!(validate_url("").unwrap_err(), "Invalid URL format");
    for bad_scheme in [
        "file:///etc/passwd",
        "ftp://example.com",
        "javascript:alert(1)",
        "ws://localhost:1234",
    ] {
        assert_eq!(
            validate_url(bad_scheme).unwrap_err(),
            "Invalid URL: must use http:// or https://",
            "{bad_scheme}"
        );
    }
    for userinfo in [
        "https://user@api.example.com",
        "https://user:pass@api.example.com",
        "https://:pass@api.example.com",
    ] {
        assert_eq!(
            validate_url(userinfo).unwrap_err(),
            "Invalid URL: userinfo is not allowed",
            "{userinfo}"
        );
    }
}

#[test]
fn api_key_transport_security_matrix() {
    // HTTPS is always acceptable.
    assert!(is_url_secure_for_api_key("https://api.example.com/v1"));
    // Plain HTTP only to loopback / private LAN addresses.
    assert!(is_url_secure_for_api_key("http://localhost:11434"));
    assert!(is_url_secure_for_api_key("http://LOCALHOST:11434"));
    assert!(is_url_secure_for_api_key("http://127.0.0.1:11434"));
    assert!(is_url_secure_for_api_key("http://127.8.9.10"));
    assert!(is_url_secure_for_api_key("http://[::1]:11434"));
    assert!(is_url_secure_for_api_key("http://10.1.2.3"));
    assert!(is_url_secure_for_api_key("http://172.16.0.1"));
    assert!(is_url_secure_for_api_key("http://192.168.1.20:11434"));

    assert!(!is_url_secure_for_api_key("http://api.example.com/v1"));
    assert!(!is_url_secure_for_api_key("http://8.8.8.8"));
    assert!(!is_url_secure_for_api_key("http://172.32.0.1"));
    assert!(!is_url_secure_for_api_key("http://169.254.169.254/latest"));
    assert!(!is_url_secure_for_api_key("http://[2001:db8::1]"));
    // Lookalike hostnames are not localhost.
    assert!(!is_url_secure_for_api_key("http://localhost.evil.example"));
    assert!(!is_url_secure_for_api_key("http://127.0.0.1.nip.io"));
    // Non-http(s) and garbage never qualify.
    assert!(!is_url_secure_for_api_key("ftp://localhost"));
    assert!(!is_url_secure_for_api_key("garbage"));
    // Userinfo over plain http is refused even for localhost.
    assert!(!is_url_secure_for_api_key("http://user:pw@localhost:11434"));
}

#[test]
fn validate_remote_request_combines_url_and_key_rules() {
    // No key: any well-formed http(s) URL is allowed.
    assert!(validate_remote_request("http://api.example.com/v1", None).is_ok());
    assert!(validate_remote_request("http://api.example.com/v1", Some("")).is_ok());
    // Key over plain public http is refused.
    let err = validate_remote_request("http://api.example.com/v1", Some("sk-test")).unwrap_err();
    assert!(err.contains("unencrypted HTTP"), "{err}");
    // Key over https or LAN http is allowed.
    assert!(validate_remote_request("https://api.example.com/v1", Some("sk-test")).is_ok());
    assert!(validate_remote_request("http://192.168.0.9:1234/v1", Some("sk-test")).is_ok());
    // URL validation runs first, even without a key.
    assert!(validate_remote_request("file:///tmp/x", None).is_err());
    // https + userinfo is caught by validate_url before the key check.
    assert_eq!(
        validate_remote_request("https://u:p@api.example.com", Some("sk-test")).unwrap_err(),
        "Invalid URL: userinfo is not allowed"
    );
}

#[test]
fn loopback_detection_edge_cases() {
    assert!(is_loopback_llm_url("   "));
    assert!(is_loopback_llm_url("  http://localhost:11434  "));
    assert!(is_loopback_llm_url("http://127.255.0.1"));
    assert!(!is_loopback_llm_url("http://10.0.0.1"));
    assert!(!is_loopback_llm_url("http://localhost.evil.example"));
    assert!(!is_loopback_llm_url("mailto:someone@example.com"));
}

#[test]
fn private_ip_classifier() {
    use std::net::Ipv6Addr;
    assert!(is_local_or_private_ip(IpAddr::V4(Ipv4Addr::new(
        127, 0, 0, 1
    ))));
    assert!(is_local_or_private_ip(IpAddr::V4(Ipv4Addr::new(
        192, 168, 50, 1
    ))));
    assert!(!is_local_or_private_ip(IpAddr::V4(Ipv4Addr::new(
        100, 64, 0, 1
    ))));
    assert!(!is_local_or_private_ip(IpAddr::V4(Ipv4Addr::new(
        0, 0, 0, 0
    ))));
    assert!(is_local_or_private_ip(IpAddr::V6(Ipv6Addr::LOCALHOST)));
    // IPv6 ULA (fd00::/8) is deliberately not treated as private today.
    assert!(!is_local_or_private_ip(IpAddr::V6(
        "fd00::1".parse().unwrap()
    )));
}

#[test]
fn clear_key_only_on_unacknowledged_change_with_whitespace_normalized() {
    let previous = LLMConnectSettings {
        remote_url: "https://api.example.com/v1".to_string(),
        ..LLMConnectSettings::default()
    };
    let same_with_spaces = LLMConnectSettings {
        remote_url: "  https://api.example.com/v1  ".to_string(),
        remote_privacy_acknowledged: false,
        ..LLMConnectSettings::default()
    };
    assert!(!should_clear_remote_api_key(&previous, &same_with_spaces));

    let first_time = LLMConnectSettings {
        remote_url: "https://new.example/v1".to_string(),
        remote_privacy_acknowledged: false,
        ..LLMConnectSettings::default()
    };
    let empty_prev = LLMConnectSettings::default();
    assert!(should_clear_remote_api_key(&empty_prev, &first_time));
}
