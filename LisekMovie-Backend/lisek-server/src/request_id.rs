//! Faza 42: an id for every API request, to match what a user sees with the
//! server's log.
//!
//! - Every `/api/` response carries `X-Request-Id`.
//! - A 5xx JSON error body gets `request_id` too, so the web app can show it
//!   ("copy details for the administrator").
//! - Everything logged while the request runs is inside a `request` span
//!   with `request_id`, `method`, `path` and, once signed in, `user_id`; the
//!   log file writes the span with each line (`logging.rs`).
//! - A 5xx answer is logged once, as a warning, with its status.
//!
//! The id is made by the server, never taken from the client, so a client
//! cannot write into the log.

use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::{HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;
use tracing::Instrument;

pub const HEADER: &str = "x-request-id";
/// Bigger error bodies are left as they are (errors are small JSON objects).
const MAX_ERROR_BODY: usize = 64 * 1024;

/// A short random id: 16 hex characters.
pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..16].to_owned()
}

/// Records the signed-in account on the current request's span (auth).
pub fn record_user(user_id: uuid::Uuid) {
    tracing::Span::current().record("user_id", tracing::field::display(user_id));
}

pub async fn assign(request: Request, next: Next) -> Response {
    let path = request.uri().path().to_owned();
    if !path.starts_with("/api/") {
        return next.run(request).await;
    }
    let id = new_id();
    let span = tracing::info_span!("request", request_id = %id, method = %request.method(), path = %path, user_id = tracing::field::Empty);
    let response = next.run(request).instrument(span.clone()).await;
    let status = response.status();
    let mut response = if status.is_server_error() {
        span.in_scope(|| tracing::warn!(status = status.as_u16(), "request failed with a server error"));
        with_id_in_body(response, &id).await
    } else {
        response
    };
    if let Ok(value) = HeaderValue::from_str(&id) {
        response.headers_mut().insert(HEADER, value);
    }
    response
}

/// Adds `request_id` to a JSON object error body; anything else is unchanged.
async fn with_id_in_body(response: Response, id: &str) -> Response {
    let is_json = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("application/json"));
    if !is_json || response.headers().contains_key(header::CONTENT_ENCODING) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, MAX_ERROR_BODY).await else {
        // Too big or broken: the body is gone; say so in a fresh error body.
        parts.headers.remove(header::CONTENT_LENGTH);
        let fresh = serde_json::json!({"error_code": "internal_error", "message": "Internal server error.", "request_id": id});
        return Response::from_parts(parts, Body::from(fresh.to_string()));
    };
    let body = match serde_json::from_slice::<serde_json::Value>(&bytes) {
        Ok(serde_json::Value::Object(mut object)) => {
            object.insert("request_id".into(), serde_json::Value::String(id.to_owned()));
            parts.headers.remove(header::CONTENT_LENGTH);
            Bytes::from(serde_json::Value::Object(object).to_string())
        }
        _ => bytes,
    };
    Response::from_parts(parts, Body::from(body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::http::StatusCode;
    use axum::routing::get;
    use tower::ServiceExt;

    async fn call(uri: &str) -> Response {
        let app = Router::new()
            .route("/api/broken", get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(serde_json::json!({"error_code": "internal_error"}))) }))
            .route("/api/fine", get(|| async { axum::Json(serde_json::json!({"ok": true})) }))
            .route("/api/plain-500", get(|| async { (StatusCode::BAD_GATEWAY, "upstream") }))
            .route("/page", get(|| async { "page" }))
            .layer(axum::middleware::from_fn(assign));
        app.oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap()).await.unwrap()
    }

    async fn json(response: Response) -> serde_json::Value {
        serde_json::from_slice(&axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn every_api_answer_has_an_id_and_errors_carry_it() {
        let broken = call("/api/broken").await;
        let id = broken.headers()[HEADER].to_str().unwrap().to_owned();
        assert_eq!(id.len(), 16);
        let body = json(broken).await;
        assert_eq!(body["request_id"], id.as_str(), "the same id in the body as in the header");
        assert_eq!(body["error_code"], "internal_error", "the error itself is unchanged");

        let fine = call("/api/fine").await;
        assert!(fine.headers().contains_key(HEADER));
        assert_eq!(json(fine).await, serde_json::json!({"ok": true}), "successful bodies are untouched");

        let plain = call("/api/plain-500").await;
        assert!(plain.headers().contains_key(HEADER));
        assert_eq!(axum::body::to_bytes(plain.into_body(), 1024).await.unwrap(), "upstream", "non-JSON bodies are untouched");

        assert!(!call("/page").await.headers().contains_key(HEADER), "only the API");
        assert_ne!(new_id(), new_id());
    }
}
