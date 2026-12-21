//! Adaptateur API HTTP de pagette (spec §9.3), via `axum` épinglé.
//! Aucune logique métier : chaque route traduit son enveloppe JSON vers
//! `pagette-service` et renvoie le même payload que le CLI/MCP.
//!
//! Sécurité : écoute localhost par défaut ; jeton `PAGETTE_API_TOKEN`
//! exigé sur toutes les routes sauf `/v1/health` dès qu'il est défini,
//! et obligatoire pour écouter hors localhost (sinon refus de
//! démarrage) ; comparaison à temps constant ; corps borné (413),
//! timeout par requête (504), concurrence bornée (429) ; assets
//! résolus sous `--root` par le World confiné, aucun écrit serveur
//! (exports et aperçus en base64 dans la réponse) ; journaux sans
//! contenu de document. TLS non inclus : reverse proxy attendu.
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use pagette_service::{Outcome, Status};
use serde_json::{json, Value};
use tokio::sync::Semaphore;

const HELP: &str = "\
pagette serve [--host 127.0.0.1] [--port 8787] [--root <dossier>]
              [--max-body-bytes 12582912] [--timeout-secs 30] [--max-concurrency 4]

API HTTP /v1 : POST validate|audit|fix|apply|export|merge|preview|inspect,
GET health|schema|diagnostics|doctor. Jeton : variable PAGETTE_API_TOKEN
(en-tête Authorization: Bearer <jeton>), obligatoire hors localhost.
Assets résolus sous --root ; exports renvoyés en base64, aucun écrit serveur.";

#[derive(Clone)]
struct AppState {
    root: Arc<PathBuf>,
    token: Option<Arc<String>>,
    max_body_bytes: usize,
    timeout: Duration,
    semaphore: Arc<Semaphore>,
}

struct Config {
    host: String,
    port: u16,
    root: PathBuf,
    max_body_bytes: usize,
    timeout_secs: u64,
    max_concurrency: usize,
}

/// Point d'entrée `pagette serve …`. Bloquant.
pub fn run(argv: &[String]) -> i32 {
    let mut config = Config {
        host: "127.0.0.1".into(),
        port: 8787,
        root: PathBuf::from("."),
        max_body_bytes: 12 * 1024 * 1024,
        timeout_secs: 30,
        max_concurrency: 4,
    };
    let mut i = 0;
    while i < argv.len() {
        let flag = argv[i].as_str();
        if matches!(flag, "--help" | "-h") {
            println!("{HELP}");
            return 0;
        }
        let Some(value) = argv.get(i + 1) else {
            eprintln!("pagette serve : {flag} exige une valeur.");
            return 3;
        };
        let parsed = match flag {
            "--host" => {
                config.host = value.clone();
                Ok(())
            }
            "--port" => value.parse().map(|port| config.port = port).map_err(|_| ()),
            "--root" => {
                config.root = PathBuf::from(value);
                Ok(())
            }
            "--max-body-bytes" => value
                .parse()
                .map(|n| config.max_body_bytes = n)
                .map_err(|_| ()),
            "--timeout-secs" => value
                .parse()
                .map(|n| config.timeout_secs = n)
                .map_err(|_| ()),
            "--max-concurrency" => value
                .parse()
                .map(|n| config.max_concurrency = n)
                .map_err(|_| ()),
            other => {
                eprintln!("pagette serve : option inconnue « {other} ».");
                return 3;
            }
        };
        if parsed.is_err() {
            eprintln!("pagette serve : valeur invalide pour {flag} : « {value} ».");
            return 3;
        }
        i += 2;
    }
    if config.max_concurrency == 0 || config.max_body_bytes == 0 || config.timeout_secs == 0 {
        eprintln!("pagette serve : limites strictement positives requises.");
        return 3;
    }
    let root = match config.root.canonicalize() {
        Ok(root) => root,
        Err(e) => {
            eprintln!("pagette serve : espace de travail illisible : {e}");
            return 3;
        }
    };
    let token = std::env::var("PAGETTE_API_TOKEN")
        .ok()
        .filter(|token| !token.is_empty());
    let loopback = config
        .host
        .parse::<IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(config.host == "localhost");
    if !loopback && token.is_none() {
        eprintln!(
            "pagette serve : refus d'écouter hors localhost ({}) sans PAGETTE_API_TOKEN.",
            config.host
        );
        return 3;
    }
    if token.is_none() {
        eprintln!(
            "pagette serve : aucun PAGETTE_API_TOKEN défini, API sans authentification (localhost uniquement)."
        );
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("pagette serve : runtime impossible : {e}");
            return 4;
        }
    };
    runtime.block_on(serve(config, root, token))
}

async fn serve(config: Config, root: PathBuf, token: Option<String>) -> i32 {
    let state = AppState {
        root: Arc::new(root),
        token: token.map(Arc::new),
        max_body_bytes: config.max_body_bytes,
        timeout: Duration::from_secs(config.timeout_secs),
        semaphore: Arc::new(Semaphore::new(config.max_concurrency)),
    };
    let app = Router::new()
        .route("/v1/health", get(health))
        .route("/v1/schema", get(schema))
        .route("/v1/diagnostics", get(diagnostics))
        .route("/v1/doctor", get(doctor))
        .route("/v1/validate", post(validate))
        .route("/v1/audit", post(audit))
        .route("/v1/fix", post(fix))
        .route("/v1/apply", post(apply))
        .route("/v1/export", post(export))
        .route("/v1/merge", post(merge))
        .route("/v1/preview", post(preview))
        .route("/v1/inspect", post(inspect))
        .fallback(not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(axum::middleware::from_fn(log_request))
        .with_state(state);
    let listener = match tokio::net::TcpListener::bind((config.host.as_str(), config.port)).await {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!(
                "pagette serve : écoute {}:{} impossible : {e}",
                config.host, config.port
            );
            return 4;
        }
    };
    if let Ok(addr) = listener.local_addr() {
        eprintln!(
            "pagette serve : http://{addr} (root {})",
            config.root.display()
        );
    }
    let shutdown = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    match axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await
    {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("pagette serve : {e}");
            4
        }
    }
}

async fn log_request(request: Request<Body>, next: axum::middleware::Next) -> Response {
    let started = Instant::now();
    let method = request.method().clone();
    let path = request.uri().path().to_string();
    let response = next.run(request).await;
    // Journal sans contenu de document : méthode, chemin, statut, durée.
    eprintln!(
        "pagette serve : {method} {path} {} {}ms",
        response.status().as_u16(),
        started.elapsed().as_millis()
    );
    response
}

// ---------------------------------------------------------------- auth et bornes

/// Comparaison à temps constant (longueur incluse dans le pliage).
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = (a.len() ^ b.len()) as u32;
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0) as u32;
        let y = b.get(i).copied().unwrap_or(0) as u32;
        diff |= x ^ y;
    }
    diff == 0
}

fn authorized(state: &AppState, headers: &HeaderMap) -> bool {
    let Some(expected) = &state.token else {
        return true; // localhost sans jeton : averti au démarrage
    };
    let provided = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .or_else(|| {
            headers
                .get("x-pagette-token")
                .and_then(|value| value.to_str().ok())
        });
    match provided {
        Some(provided) => constant_time_eq(provided.as_bytes(), expected.as_bytes()),
        None => false,
    }
}

fn json_response(code: u16, payload: Value) -> Response {
    (
        StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        Json(payload),
    )
        .into_response()
}

fn outcome_response(outcome: Outcome) -> Response {
    json_response(outcome.status.http_code(), outcome.payload)
}

fn error_response(code: u16, message: &str) -> Response {
    json_response(code, json!({"ok": false, "error": message}))
}

/// Lit le corps borné, vérifie l'auth, exécute le travail CPU en
/// `spawn_blocking` sous sémaphore et timeout.
async fn handle<F>(state: AppState, request: Request<Body>, work: F) -> Response
where
    F: FnOnce(&AppState, &Value) -> Outcome + Send + 'static,
{
    if !authorized(&state, request.headers()) {
        return error_response(401, "jeton d'authentification requis ou invalide.");
    }
    let body = match axum::body::to_bytes(request.into_body(), state.max_body_bytes + 1).await {
        Ok(body) => body,
        Err(_) => {
            return error_response(
                413,
                &format!(
                    "corps trop volumineux (maximum {} octets).",
                    state.max_body_bytes
                ),
            )
        }
    };
    if body.len() > state.max_body_bytes {
        return error_response(
            413,
            &format!(
                "corps trop volumineux (maximum {} octets).",
                state.max_body_bytes
            ),
        );
    }
    let envelope: Value = if body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&body) {
            Ok(value) => value,
            Err(e) => return error_response(400, &format!("JSON invalide : {e}")),
        }
    };
    let permit = match state.semaphore.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            return error_response(429, "concurrence maximale atteinte, réessayez.");
        }
    };
    let task_state = state.clone();
    let task = tokio::task::spawn_blocking(move || {
        let _permit = permit; // libéré à la fin du travail, même après timeout
        work(&task_state, &envelope)
    });
    match tokio::time::timeout(state.timeout, task).await {
        Ok(Ok(outcome)) => outcome_response(outcome),
        Ok(Err(e)) => error_response(500, &format!("tâche interrompue : {e}")),
        Err(_) => error_response(504, "délai de traitement dépassé."),
    }
}

/// Document de l'enveloppe : `{"document": {…}, …options}` ou document
/// nu en corps de requête.
fn document_of(envelope: &Value) -> Option<Value> {
    if let Some(document) = envelope.get("document") {
        return Some(document.clone());
    }
    if envelope.get("schema").is_some() || envelope.get("sections").is_some() {
        return Some(envelope.clone());
    }
    None
}

fn invalid(message: String) -> Outcome {
    Outcome {
        payload: json!({"ok": false, "error": message}),
        status: Status::Invalid,
    }
}

fn with_document<F>(envelope: &Value, work: F) -> Outcome
where
    F: FnOnce(&Value) -> Outcome,
{
    match document_of(envelope) {
        Some(document) => work(&document),
        None => invalid("document requis (enveloppe {\"document\": {…}} ou document nu).".into()),
    }
}

fn bool_option(envelope: &Value, name: &str) -> bool {
    envelope.get(name).and_then(Value::as_bool).unwrap_or(false)
}

// ---------------------------------------------------------------- routes

async fn health(State(state): State<AppState>) -> Response {
    let _ = &state;
    json_response(
        200,
        json!({
            "ok": true,
            "engine": "pagette",
            "version": pagette_service::VERSION,
            "schema": pagette_core::SCHEMA_ID,
        }),
    )
}

async fn schema(State(state): State<AppState>, request: Request<Body>) -> Response {
    if !authorized(&state, request.headers()) {
        return error_response(401, "jeton d'authentification requis ou invalide.");
    }
    let summary = request
        .uri()
        .query()
        .map(|query| {
            query
                .split('&')
                .any(|pair| pair == "summary=1" || pair == "summary=true")
        })
        .unwrap_or(false);
    outcome_response(pagette_service::schema(summary))
}

async fn diagnostics(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if !authorized(&state, &headers) {
        return error_response(401, "jeton d'authentification requis ou invalide.");
    }
    outcome_response(pagette_service::diagnostics_catalogue())
}

async fn doctor(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if !authorized(&state, &headers) {
        return error_response(401, "jeton d'authentification requis ou invalide.");
    }
    outcome_response(pagette_service::doctor())
}

async fn validate(State(state): State<AppState>, request: Request<Body>) -> Response {
    handle(state, request, |_, envelope| {
        with_document(envelope, pagette_service::validate)
    })
    .await
}

async fn audit(State(state): State<AppState>, request: Request<Body>) -> Response {
    handle(state, request, |state, envelope| {
        with_document(envelope, |document| {
            pagette_service::audit(document, &state.root)
        })
    })
    .await
}

async fn fix(State(state): State<AppState>, request: Request<Body>) -> Response {
    handle(state, request, |state, envelope| {
        with_document(envelope, |document| {
            let (mut outcome, corrected) = pagette_service::fix(document, &state.root);
            if let Some(corrected) = corrected {
                outcome.payload["document"] = corrected;
            }
            if bool_option(envelope, "dry_run") {
                outcome.payload["dry_run"] = json!(true);
            }
            outcome
        })
    })
    .await
}

async fn apply(State(state): State<AppState>, request: Request<Body>) -> Response {
    handle(state, request, |state, envelope| {
        let Some(patch) = envelope.get("patch") else {
            return invalid("patch requis.".into());
        };
        with_document(envelope, |document| {
            let (mut outcome, patched) = pagette_service::apply_patch(
                document,
                patch,
                &state.root,
                bool_option(envelope, "permissive"),
                bool_option(envelope, "dry_run"),
            );
            if let Some(patched) = patched {
                outcome.payload["document"] = patched;
            }
            outcome
        })
    })
    .await
}

async fn export(State(state): State<AppState>, request: Request<Body>) -> Response {
    handle(state, request, |state, envelope| {
        let formats: Vec<String> = match envelope.get("to") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(|f| f.to_ascii_lowercase())
                .collect(),
            Some(Value::String(text)) => text
                .split(',')
                .map(|f| f.trim().to_ascii_lowercase())
                .filter(|f| !f.is_empty())
                .collect(),
            _ => vec!["pdf".into(), "docx".into()],
        };
        with_document(envelope, |document| {
            // Aucun écrit serveur : contenus base64 dans la réponse.
            pagette_service::export(
                document,
                &state.root,
                &formats,
                bool_option(envelope, "force"),
                None,
            )
        })
    })
    .await
}

async fn merge(State(state): State<AppState>, request: Request<Body>) -> Response {
    handle(state, request, |state, envelope| {
        let records = match (
            envelope.get("records"),
            envelope.get("records_csv").and_then(Value::as_str),
        ) {
            (Some(records), None) => pagette_service::RecordsInput::Json(records.clone()),
            (None, Some(csv)) => pagette_service::RecordsInput::Csv(csv.to_string()),
            _ => {
                return invalid(
                    "une seule source d'enregistrements requise : records ou records_csv.".into(),
                )
            }
        };
        let formats: Vec<String> = match envelope.get("to") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(|f| f.to_ascii_lowercase())
                .collect(),
            Some(Value::String(text)) => text
                .split(',')
                .map(|f| f.trim().to_ascii_lowercase())
                .filter(|f| !f.is_empty())
                .collect(),
            _ => vec!["pdf".into(), "docx".into()],
        };
        with_document(envelope, |document| {
            // Aucun écrit serveur : fichiers base64 / documents inline.
            pagette_service::merge(
                document,
                match &records {
                    pagette_service::RecordsInput::Json(value) => {
                        pagette_service::RecordsInput::Json(value.clone())
                    }
                    pagette_service::RecordsInput::Csv(text) => {
                        pagette_service::RecordsInput::Csv(text.clone())
                    }
                },
                &state.root,
                &pagette_service::MergeOptions {
                    mode: envelope
                        .get("mode")
                        .and_then(Value::as_str)
                        .unwrap_or("separate")
                        .to_string(),
                    formats: formats.clone(),
                    force: bool_option(envelope, "force"),
                    now: envelope
                        .get("now")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    delimiter: match envelope.get("delimiter").and_then(Value::as_str) {
                        Some(";") => Some(';'),
                        Some(",") => Some(','),
                        Some("tab") => Some('\t'),
                        _ => None,
                    },
                },
                None,
            )
        })
    })
    .await
}

async fn preview(State(state): State<AppState>, request: Request<Body>) -> Response {
    handle(state, request, |state, envelope| {
        let dpi = envelope.get("dpi").and_then(Value::as_f64).unwrap_or(150.0);
        let pages = envelope.get("pages").and_then(Value::as_str);
        with_document(envelope, |document| {
            pagette_service::preview(document, &state.root, pages, dpi, None)
        })
    })
    .await
}

async fn inspect(State(state): State<AppState>, request: Request<Body>) -> Response {
    handle(state, request, |state, envelope| {
        with_document(envelope, |document| {
            pagette_service::inspect(document, &state.root)
        })
    })
    .await
}

async fn not_found() -> Response {
    error_response(404, "route inconnue (voir /v1/health).")
}

async fn method_not_allowed() -> Response {
    error_response(405, "méthode non autorisée sur cette route.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparaison_temps_constant() {
        assert!(constant_time_eq(b"secret", b"secret"));
        assert!(!constant_time_eq(b"secret", b"secreu"));
        assert!(!constant_time_eq(b"secret", b"secret-long"));
        assert!(!constant_time_eq(b"", b"x"));
        assert!(constant_time_eq(b"", b""));
    }

    #[test]
    fn enveloppe_ou_document_nu() {
        let document = json!({"schema": "pagette/0.1", "sections": []});
        assert_eq!(
            document_of(&json!({"document": document.clone()})),
            Some(document.clone())
        );
        assert_eq!(document_of(&document), Some(document));
        assert_eq!(document_of(&json!({"autre": 1})), None);
    }
}
