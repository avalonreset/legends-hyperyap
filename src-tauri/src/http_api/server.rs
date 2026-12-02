use crate::audio;
use crate::dictionary::{fix_transcription_with_dictionary, get_cc_rules_path, Dictionary};
use crate::utils::fs_security::{create_new_private_file, ensure_private_dir};
use anyhow::Result;
use axum::{
    extract::{DefaultBodyLimit, Multipart, Request, State},
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use log::info;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::Manager;
use tokio::sync::Semaphore;

const MAX_CONCURRENT_TRANSCRIPTIONS: usize = 4;

#[derive(Clone)]
struct ServerState {
    app: Arc<tauri::AppHandle>,
    upload_semaphore: Arc<Semaphore>,
}

#[derive(Serialize, Deserialize)]
pub struct TranscriptionResponse {
    pub text: String,
}

#[derive(Serialize, Deserialize)]
pub struct ErrorResponse {
    pub error: String,
}

#[derive(Clone)]
struct LocalApiGuard {
    bound_port: u16,
    token_provider: Arc<dyn Fn() -> String + Send + Sync>,
}

struct TempAudioFile {
    path: PathBuf,
}

fn resolve_api_upload_dir(app: &tauri::AppHandle) -> PathBuf {
    if let Ok(cache_dir) = app.path().app_cache_dir() {
        return cache_dir.join("api_uploads");
    }
    if let Ok(data_dir) = app.path().app_data_dir() {
        return data_dir.join("api_uploads");
    }
    fallback_process_upload_dir()
}

fn fallback_process_upload_dir() -> PathBuf {
    static FALLBACK_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    FALLBACK_DIR
        .get_or_init(|| {
            std::env::temp_dir().join(format!(
                "hyperyap_api_uploads_{}_{}",
                std::process::id(),
                uuid::Uuid::new_v4()
            ))
        })
        .clone()
}

impl TempAudioFile {
    fn write_private_in_dir(base_dir: &Path, bytes: &[u8]) -> std::io::Result<Self> {
        ensure_private_dir(base_dir)?;
        let path = base_dir.join(format!("hyperyap-{}.wav", uuid::Uuid::new_v4()));
        let mut file = create_new_private_file(&path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(Self { path })
    }

    fn write_private_for_app(app: &tauri::AppHandle, bytes: &[u8]) -> std::io::Result<Self> {
        let dir = resolve_api_upload_dir(app);
        Self::write_private_in_dir(&dir, bytes)
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempAudioFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let max_len = a.len().max(b.len());
    let mut diff = a.len() ^ b.len();
    for i in 0..max_len {
        let lhs = a.get(i).copied().unwrap_or(0);
        let rhs = b.get(i).copied().unwrap_or(0);
        diff |= usize::from(lhs ^ rhs);
    }
    std::hint::black_box(diff) == 0
}

fn extract_bearer_token(auth: &str) -> Option<&str> {
    let trimmed = auth.trim();
    let (scheme, rest) = trimmed.split_once(char::is_whitespace)?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = rest.trim();
    if token.is_empty() {
        return None;
    }
    Some(token)
}

fn is_allowed_host(host: &str, expected_port: u16) -> bool {
    let trimmed = host.trim().to_ascii_lowercase();
    trimmed == "127.0.0.1"
        || trimmed == "localhost"
        || trimmed == format!("127.0.0.1:{}", expected_port)
        || trimmed == format!("localhost:{}", expected_port)
}

fn validate_local_api_request(
    headers: &HeaderMap,
    expected_port: u16,
    expected_token: &str,
) -> Result<(), (StatusCode, &'static str)> {
    // 1. Reject cross-origin browser requests (CSRF / DNS-rebinding defense)
    if headers.contains_key("origin") {
        return Err((
            StatusCode::FORBIDDEN,
            "Cross-origin requests are not permitted on the local API",
        ));
    }
    if let Some(sec_site) = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
        let lower = sec_site.trim().to_ascii_lowercase();
        if lower == "cross-site" || lower == "same-site" {
            return Err((
                StatusCode::FORBIDDEN,
                "Cross-site browser requests are not permitted on the local API",
            ));
        }
    }

    // 2. Validate Host header against DNS rebinding
    let Some(host) = headers.get("host").and_then(|v| v.to_str().ok()) else {
        return Err((StatusCode::BAD_REQUEST, "Missing Host header"));
    };
    if !is_allowed_host(host, expected_port) {
        return Err((
            StatusCode::FORBIDDEN,
            "Forbidden Host header: only 127.0.0.1 and localhost are allowed",
        ));
    }

    // 3. Require local Bearer token authentication (constant-time, RFC 6750 scheme)
    let expected_trimmed = expected_token.trim();
    if expected_trimmed.is_empty() {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Local API token is not configured",
        ));
    }
    let Some(auth) = headers.get("authorization").and_then(|v| v.to_str().ok()) else {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Missing Authorization: Bearer <api_token> header",
        ));
    };
    let Some(provided_token) = extract_bearer_token(auth) else {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Invalid Authorization header format; expected Bearer <api_token>",
        ));
    };
    if !constant_time_eq(provided_token.as_bytes(), expected_trimmed.as_bytes()) {
        return Err((StatusCode::UNAUTHORIZED, "Invalid API bearer token"));
    }

    Ok(())
}

async fn local_api_auth_middleware(
    State(guard): State<LocalApiGuard>,
    request: Request,
    next: Next,
) -> Response {
    let expected_token = (guard.token_provider)();
    if let Err((status, msg)) =
        validate_local_api_request(request.headers(), guard.bound_port, &expected_token)
    {
        return (
            status,
            Json(ErrorResponse {
                error: msg.to_string(),
            }),
        )
            .into_response();
    }
    next.run(request).await
}

pub async fn start_http_api(
    app: tauri::AppHandle,
    port: u16,
    api_state: super::types::HttpApiState,
) -> Result<()> {
    let app = Arc::new(app);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    let bound_port = listener.local_addr()?.port();

    let app_for_auth = app.clone();
    let guard = LocalApiGuard {
        bound_port,
        token_provider: Arc::new(move || crate::settings::load_settings(&app_for_auth).api_token),
    };

    let server_state = ServerState {
        app,
        upload_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_TRANSCRIPTIONS)),
    };

    let router = Router::new()
        .route("/api/transcribe", post(transcribe_handler))
        .with_state(server_state)
        .layer(middleware::from_fn_with_state(
            guard,
            local_api_auth_middleware,
        ))
        .layer(DefaultBodyLimit::max(100_000_000));

    info!("HTTP API listening on http://{}", addr);

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    api_state.set_shutdown_sender(shutdown_tx);

    let server = axum::serve(listener, router);

    tokio::select! {
        _ = server => {
            info!("HTTP API server ended normally");
        }
        _ = shutdown_rx => {
            info!("HTTP API server shutdown signal received");
        }
    }

    Ok(())
}

async fn transcribe_handler(
    State(state): State<ServerState>,
    mut multipart: Multipart,
) -> impl IntoResponse {
    let _permit = match state.upload_semaphore.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(ErrorResponse {
                    error: "Too many concurrent transcription requests; please retry shortly"
                        .to_string(),
                }),
            )
                .into_response();
        }
    };

    loop {
        match multipart.next_field().await {
            Ok(Some(field)) => {
                if field.name() == Some("audio") {
                    let bytes = match field.bytes().await {
                        Ok(b) => b,
                        Err(e) => {
                            return (
                                StatusCode::BAD_REQUEST,
                                Json(ErrorResponse {
                                    error: format!("Failed to read audio file: {}", e),
                                }),
                            )
                                .into_response();
                        }
                    };

                    let temp_file = match TempAudioFile::write_private_for_app(&state.app, &bytes) {
                        Ok(file) => file,
                        Err(e) => {
                            return (
                                StatusCode::INTERNAL_SERVER_ERROR,
                                Json(ErrorResponse {
                                    error: format!("Failed to write audio file: {}", e),
                                }),
                            )
                                .into_response();
                        }
                    };

                    let app_for_blocking = state.app.clone();
                    let blocking_result = tokio::task::spawn_blocking(move || {
                        let temp_guard = temp_file;
                        match audio::preload_engine(&app_for_blocking) {
                            Ok(_) => {
                                match audio::transcribe_audio(&app_for_blocking, temp_guard.path())
                                {
                                    Ok(raw_text) => {
                                        if raw_text.trim().is_empty() {
                                            return Ok(raw_text);
                                        }
                                        let deduped =
                                            audio::pipeline::deduplicate_repeated_words(&raw_text);
                                        let dict_fixed = match get_cc_rules_path(&app_for_blocking)
                                        {
                                            Ok(cc_rules_path) => {
                                                let dictionary =
                                                    app_for_blocking.state::<Dictionary>().get();
                                                fix_transcription_with_dictionary(
                                                    deduped,
                                                    dictionary,
                                                    cc_rules_path,
                                                )
                                            }
                                            Err(_) => deduped,
                                        };
                                        let formatted = audio::pipeline::apply_formatting_rules(
                                            &app_for_blocking,
                                            dict_fixed,
                                        );
                                        Ok(formatted)
                                    }
                                    Err(e) => Err(format!("Transcription failed: {}", e)),
                                }
                            }
                            Err(e) => Err(format!("Model not available: {}", e)),
                        }
                    })
                    .await;

                    let result = match blocking_result {
                        Ok(inner) => inner,
                        Err(e) => Err(format!("Transcription task failed: {}", e)),
                    };

                    return match result {
                        Ok(text) => {
                            (StatusCode::OK, Json(TranscriptionResponse { text })).into_response()
                        }
                        Err(e) => (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            Json(ErrorResponse { error: e }),
                        )
                            .into_response(),
                    };
                }
            }
            Ok(None) => break,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(ErrorResponse {
                        error: format!("Failed to parse multipart: {}", e),
                    }),
                )
                    .into_response();
            }
        }
    }

    (
        StatusCode::BAD_REQUEST,
        Json(ErrorResponse {
            error: "No 'audio' field in multipart request".to_string(),
        }),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn mock_multipart_handler(mut multipart: Multipart) -> impl IntoResponse {
        while let Ok(Some(field)) = multipart.next_field().await {
            if field.name() == Some("audio") {
                return (
                    StatusCode::OK,
                    Json(TranscriptionResponse {
                        text: "ok".to_string(),
                    }),
                )
                    .into_response();
            }
        }
        (
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse {
                error: "No 'audio' field in multipart request".to_string(),
            }),
        )
            .into_response()
    }

    async fn spawn_test_router(token: &'static str) -> (u16, tokio::sync::oneshot::Sender<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind ephemeral loopback port");
        let bound_port = listener.local_addr().expect("local addr").port();

        let guard = LocalApiGuard {
            bound_port,
            token_provider: Arc::new(move || token.to_string()),
        };

        let router = Router::new()
            .route("/api/transcribe", post(mock_multipart_handler))
            .layer(middleware::from_fn_with_state(
                guard,
                local_api_auth_middleware,
            ))
            .layer(DefaultBodyLimit::max(100_000_000));

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let server = axum::serve(listener, router);
            tokio::select! {
                _ = server => {}
                _ = shutdown_rx => {}
            }
        });

        (bound_port, shutdown_tx)
    }

    async fn send_raw_http(port: u16, raw_request: &str) -> (u16, String) {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .expect("connect to test loopback server");
        stream
            .write_all(raw_request.as_bytes())
            .await
            .expect("write raw request");
        stream.flush().await.expect("flush raw request");

        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.expect("read response");
        let response = String::from_utf8_lossy(&buf).to_string();
        let status_code = response
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .unwrap_or_else(|| panic!("failed to parse HTTP status code from: {:?}", response));
        (status_code, response)
    }

    #[test]
    fn test_constant_time_eq() {
        assert!(constant_time_eq(b"secret-token-123", b"secret-token-123"));
        assert!(constant_time_eq(b"", b""));
        assert!(!constant_time_eq(b"secret-token-123", b"secret-token-124"));
        assert!(!constant_time_eq(b"short", b"longer-token"));
        assert!(!constant_time_eq(b"longer-token", b"short"));
    }

    #[test]
    fn test_extract_bearer_token_case_insensitive_rfc6750() {
        assert_eq!(extract_bearer_token("Bearer abc123"), Some("abc123"));
        assert_eq!(extract_bearer_token("bearer abc123"), Some("abc123"));
        assert_eq!(extract_bearer_token("BEARER   abc123  "), Some("abc123"));
        assert_eq!(extract_bearer_token("Bearer "), None);
        assert_eq!(extract_bearer_token("Basic abc123"), None);
        assert_eq!(extract_bearer_token("Bearerabc123"), None);
    }

    #[test]
    fn test_validate_local_api_request_checks_host_origin_sec_fetch_and_token() {
        let mut headers = HeaderMap::new();
        headers.insert("host", HeaderValue::from_static("127.0.0.1:4800"));
        headers.insert(
            "authorization",
            HeaderValue::from_static("Bearer secret-token-123"),
        );
        assert!(validate_local_api_request(&headers, 4800, "secret-token-123").is_ok());

        // Accept RFC 6750 lowercase bearer scheme and localhost variants
        let mut lowercase_bearer = HeaderMap::new();
        lowercase_bearer.insert("host", HeaderValue::from_static("localhost:4800"));
        lowercase_bearer.insert(
            "authorization",
            HeaderValue::from_static("bearer secret-token-123"),
        );
        assert!(validate_local_api_request(&lowercase_bearer, 4800, "secret-token-123").is_ok());

        let mut bare_host = headers.clone();
        bare_host.insert("host", HeaderValue::from_static("127.0.0.1"));
        assert!(validate_local_api_request(&bare_host, 4800, "secret-token-123").is_ok());

        // Reject wrong loopback port
        let mut wrong_port = headers.clone();
        wrong_port.insert("host", HeaderValue::from_static("127.0.0.1:9999"));
        assert_eq!(
            validate_local_api_request(&wrong_port, 4800, "secret-token-123")
                .unwrap_err()
                .0,
            StatusCode::FORBIDDEN
        );

        // Reject missing Host header
        let mut missing_host = headers.clone();
        missing_host.remove("host");
        assert_eq!(
            validate_local_api_request(&missing_host, 4800, "secret-token-123")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );

        // Reject DNS rebinding Host header
        let mut bad_host = headers.clone();
        bad_host.insert("host", HeaderValue::from_static("attacker.com:4800"));
        assert_eq!(
            validate_local_api_request(&bad_host, 4800, "secret-token-123")
                .unwrap_err()
                .0,
            StatusCode::FORBIDDEN
        );

        // Reject Origin header (CSRF)
        let mut with_origin = headers.clone();
        with_origin.insert("origin", HeaderValue::from_static("https://evil.example"));
        assert_eq!(
            validate_local_api_request(&with_origin, 4800, "secret-token-123")
                .unwrap_err()
                .0,
            StatusCode::FORBIDDEN
        );

        // Reject Sec-Fetch-Site cross-site and same-site, allow none and same-origin
        for forbidden_site in ["cross-site", "same-site", "Cross-Site"] {
            let mut h = headers.clone();
            h.insert("sec-fetch-site", HeaderValue::from_static(forbidden_site));
            assert_eq!(
                validate_local_api_request(&h, 4800, "secret-token-123")
                    .unwrap_err()
                    .0,
                StatusCode::FORBIDDEN
            );
        }
        for allowed_site in ["none", "same-origin"] {
            let mut h = headers.clone();
            h.insert("sec-fetch-site", HeaderValue::from_static(allowed_site));
            assert!(validate_local_api_request(&h, 4800, "secret-token-123").is_ok());
        }

        // Reject missing, empty, wrong, or malformed Authorization token
        let mut no_auth = headers.clone();
        no_auth.remove("authorization");
        assert_eq!(
            validate_local_api_request(&no_auth, 4800, "secret-token-123")
                .unwrap_err()
                .0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            validate_local_api_request(&headers, 4800, "other-token")
                .unwrap_err()
                .0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            validate_local_api_request(&headers, 4800, "   ")
                .unwrap_err()
                .0,
            StatusCode::UNAUTHORIZED
        );

        let mut basic_auth = headers.clone();
        basic_auth.insert(
            "authorization",
            HeaderValue::from_static("Basic dXNlcjpwYXNz"),
        );
        assert_eq!(
            validate_local_api_request(&basic_auth, 4800, "secret-token-123")
                .unwrap_err()
                .0,
            StatusCode::UNAUTHORIZED
        );
    }

    #[test]
    fn test_temp_audio_file_drop_guard_uses_private_subdir_and_cleans_up() {
        let base_dir = std::env::temp_dir()
            .join(format!("hyperyap-test-app-{}", uuid::Uuid::new_v4()))
            .join("api_uploads");
        let path_copy = {
            let temp =
                TempAudioFile::write_private_in_dir(&base_dir, b"RIFFtest").expect("write wav");
            let p = temp.path().to_path_buf();
            assert!(p.exists());
            assert_eq!(p.parent(), Some(base_dir.as_path()));
            assert_eq!(std::fs::read(&p).expect("read temp wav"), b"RIFFtest");
            p
        };
        assert!(!path_copy.exists());

        let fallback = fallback_process_upload_dir();
        let fallback_name = fallback
            .file_name()
            .and_then(|n| n.to_str())
            .expect("fallback dir name");
        assert!(fallback_name.starts_with(&format!("hyperyap_api_uploads_{}_", std::process::id())));
        assert_ne!(fallback_name, "hyperyap_api_uploads");

        if let Some(root) = base_dir.parent() {
            let _ = std::fs::remove_dir_all(root);
        }
    }

    #[test]
    fn test_upload_concurrency_semaphore_bounds_in_flight_permits() {
        let sem = Arc::new(Semaphore::new(MAX_CONCURRENT_TRANSCRIPTIONS));
        let mut permits = Vec::new();
        for _ in 0..MAX_CONCURRENT_TRANSCRIPTIONS {
            permits.push(sem.clone().try_acquire_owned().expect("permit available"));
        }
        assert!(
            sem.clone().try_acquire_owned().is_err(),
            "extra concurrent upload beyond MAX_CONCURRENT_TRANSCRIPTIONS must be rejected"
        );
        drop(permits);
        assert!(sem.try_acquire_owned().is_ok());
    }

    #[tokio::test]
    async fn test_router_middleware_runs_before_multipart_extraction() {
        let (port, shutdown) = spawn_test_router("secret-token-123").await;

        // 1. Non-multipart probe with NO auth must return 401 (NOT 400 Invalid boundary!)
        let req_no_auth = format!(
            "POST /api/transcribe HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        );
        let (status, _) = send_raw_http(port, &req_no_auth).await;
        assert_eq!(status, 401);

        // 2. Non-multipart probe with wrong Bearer token must return 401
        let req_wrong_token = format!(
            "POST /api/transcribe HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer wrong\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        );
        let (status, _) = send_raw_http(port, &req_wrong_token).await;
        assert_eq!(status, 401);

        // 3. Non-multipart probe with Origin header must return 403 (NOT 400!)
        let req_origin = format!(
            "POST /api/transcribe HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: https://evil.example\r\nAuthorization: Bearer secret-token-123\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        );
        let (status, _) = send_raw_http(port, &req_origin).await;
        assert_eq!(status, 403);

        // 4. Non-multipart probe with Sec-Fetch-Site: cross-site / same-site must return 403
        for site in ["cross-site", "same-site"] {
            let req_site = format!(
                "POST /api/transcribe HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nSec-Fetch-Site: {site}\r\nAuthorization: Bearer secret-token-123\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
            );
            let (status, _) = send_raw_http(port, &req_site).await;
            assert_eq!(status, 403, "expected 403 for Sec-Fetch-Site: {site}");
        }

        // 5. Non-multipart probe with bad Host header must return 403
        let req_bad_host = format!(
            "POST /api/transcribe HTTP/1.1\r\nHost: attacker.example:{port}\r\nAuthorization: Bearer secret-token-123\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        );
        let (status, _) = send_raw_http(port, &req_bad_host).await;
        assert_eq!(status, 403);

        // 6. Missing Host header must return 400
        let req_missing_host = "POST /api/transcribe HTTP/1.1\r\nAuthorization: Bearer secret-token-123\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
        let (status, _) = send_raw_http(port, req_missing_host).await;
        assert_eq!(status, 400);

        // 7. Valid auth + Sec-Fetch-Site: none + lowercase bearer + non-multipart reaches Multipart -> 400
        let req_valid_non_mp = format!(
            "POST /api/transcribe HTTP/1.1\r\nHost: localhost:{port}\r\nSec-Fetch-Site: none\r\nAuthorization: bearer secret-token-123\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        );
        let (status, _) = send_raw_http(port, &req_valid_non_mp).await;
        assert_eq!(status, 400);

        // 8. Valid auth + Sec-Fetch-Site: same-origin + multipart audio -> 200 OK
        let body = "--BOUND\r\nContent-Disposition: form-data; name=\"audio\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFF\r\n--BOUND--\r\n";
        let req_valid_mp = format!(
            "POST /api/transcribe HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nSec-Fetch-Site: same-origin\r\nAuthorization: Bearer secret-token-123\r\nContent-Type: multipart/form-data; boundary=BOUND\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let (status, response) = send_raw_http(port, &req_valid_mp).await;
        assert_eq!(status, 200);
        assert!(response.contains("\"text\":\"ok\""));

        let _ = shutdown.send(());
    }
}
