//! Faza 49 (DOC-001, RES-003): the JSON body of a request, with an error the
//! clients can read. `axum::Json` refuses a wrong body with 422 and a line
//! of plain text; every other error of this API is JSON with `error_code`.
//! Here a body that does not fit is 400 `bad_request`, a missing
//! Content-Type 415 `unsupported_media_type`, a body over the limit 413
//! `payload_too_large`; `detail` says what is wrong, in English.
//!
//! A NUL character (`\u0000`) in a text is refused too: PostgreSQL cannot
//! store it, so it used to end as a 500 in whichever query came first, the
//! sign-in included. `no_nul_in_path` does the same for paths and queries.

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, JsonRejection};
use axum::extract::{FromRequest, OptionalFromRequest, Request};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub struct Json<T>(pub T);

fn refused(status: StatusCode, code: &str, detail: &str) -> Response {
    let (message, message_pl) = match status {
        StatusCode::PAYLOAD_TOO_LARGE => ("The request is too large.", "Żądanie jest za duże."),
        StatusCode::UNSUPPORTED_MEDIA_TYPE => ("The request must be JSON.", "Żądanie musi być w formacie JSON."),
        _ => ("The request is not valid.", "Nieprawidłowe żądanie."),
    };
    let body = serde_json::json!({"error_code": code, "message": message, "message_pl": message_pl, "detail": detail.chars().take(300).collect::<String>()});
    (status, axum::Json(body)).into_response()
}

const NUL: &str = "a text contains a NUL character";

fn has_nul(value: &serde_json::Value) -> bool {
    use serde_json::Value;
    match value {
        Value::String(s) => s.contains('\0'),
        Value::Array(items) => items.iter().any(has_nul),
        Value::Object(fields) => fields.iter().any(|(k, v)| k.contains('\0') || has_nul(v)),
        _ => false,
    }
}

impl<S, T> FromRequest<S> for Json<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Response> {
        let is_json = req.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| {
            let mime = v.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
            mime == "application/json" || (mime.starts_with("application/") && mime.ends_with("+json"))
        });
        if !is_json {
            return Err(refused(StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_media_type", "expected Content-Type: application/json"));
        }
        let bytes = Bytes::from_request(req, state).await.map_err(|e: BytesRejection| match e.status() {
            StatusCode::PAYLOAD_TOO_LARGE => refused(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large", "the body is over the limit"),
            _ => refused(StatusCode::BAD_REQUEST, "bad_request", "the body could not be read"),
        })?;
        // Cheap first: the escape is rare, and only then is the body parsed twice.
        if bytes.windows(6).any(|w| w == b"\\u0000") && serde_json::from_slice(&bytes).is_ok_and(|v| has_nul(&v)) {
            return Err(refused(StatusCode::BAD_REQUEST, "bad_request", NUL));
        }
        match axum::Json::<T>::from_bytes(&bytes) {
            Ok(axum::Json(value)) => Ok(Self(value)),
            Err(e) => Err(refused(StatusCode::BAD_REQUEST, "bad_request", &describe(&e))),
        }
    }
}

/// What does not fit, without the values: "…: missing field `name` at line 1".
fn describe(e: &JsonRejection) -> String {
    let text = e.body_text();
    text.split_once(": ").map_or(text.clone(), |(_, rest)| rest.to_owned())
}

/// `Option<Json<T>>`: no Content-Type means no body.
impl<S, T> OptionalFromRequest<S> for Json<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Option<Self>, Response> {
        if req.headers().get(header::CONTENT_TYPE).is_none() {
            return Ok(None);
        }
        <Self as FromRequest<S>>::from_request(req, state).await.map(Some)
    }
}

impl<T: Serialize> IntoResponse for Json<T> {
    fn into_response(self) -> Response {
        axum::Json(self.0).into_response()
    }
}

/// `%00` in a path or a query: 400 before any handler.
pub async fn no_nul_in_path(req: Request, next: Next) -> Response {
    let uri = req.uri();
    if uri.path().contains("%00") || uri.query().is_some_and(|q| q.contains("%00")) {
        return refused(StatusCode::BAD_REQUEST, "bad_request", NUL);
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::Body;
    use axum::routing::{get, post};
    use tower::ServiceExt;

    #[derive(serde::Deserialize)]
    struct Wanted {
        name: String,
    }

    async fn ask(req: Request<Body>) -> (StatusCode, serde_json::Value) {
        let app: Router = Router::new()
            .route("/one", post(|Json(w): Json<Wanted>| async move { w.name }))
            .route("/maybe", post(|w: Option<Json<Wanted>>| async move { w.map_or("nothing".into(), |Json(w)| w.name) }))
            .route("/find", get(|| async { "found" }))
            .layer(axum::extract::DefaultBodyLimit::max(200))
            .layer(axum::middleware::from_fn(no_nul_in_path));
        let response = app.oneshot(req).await.unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 10_000).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or_else(|_| String::from_utf8_lossy(&body).into_owned().into()))
    }

    fn post_json(path: &str, body: &str) -> Request<Body> {
        Request::post(path).header("content-type", "application/json; charset=utf-8").body(Body::from(body.to_owned())).unwrap()
    }

    #[tokio::test]
    async fn a_wrong_body_is_a_400_the_clients_can_read() {
        assert_eq!(ask(post_json("/one", r#"{"name":"Lis"}"#)).await, (StatusCode::OK, "Lis".into()));
        // A backslash before u0000 is only text.
        assert_eq!(ask(post_json("/one", r#"{"name":"\\u0000"}"#)).await, (StatusCode::OK, "\\u0000".into()));
        for bad in ["", "{", "{}", r#"{"name":5}"#, r#"{"name":"a\u0000b"}"#, r#"{"name":"a","x":["\u0000"]}"#] {
            let (status, body) = ask(post_json("/one", bad)).await;
            assert_eq!((status, &body["error_code"]), (StatusCode::BAD_REQUEST, &"bad_request".into()), "{bad}: {body}");
            assert!(body["message_pl"].is_string() && body["detail"].is_string(), "{body}");
        }
        assert!(ask(post_json("/one", "{}")).await.1["detail"].as_str().unwrap().contains("missing field `name`"));
        let (status, body) = ask(post_json("/one", &format!(r#"{{"name":"{}"}}"#, "x".repeat(300)))).await;
        assert_eq!((status, &body["error_code"]), (StatusCode::PAYLOAD_TOO_LARGE, &"payload_too_large".into()));
        let (status, body) = ask(Request::post("/one").body(Body::from("{}")).unwrap()).await;
        assert_eq!((status, &body["error_code"]), (StatusCode::UNSUPPORTED_MEDIA_TYPE, &"unsupported_media_type".into()));
    }

    #[tokio::test]
    async fn an_optional_body_and_a_nul_in_the_address() {
        assert_eq!(ask(Request::post("/maybe").body(Body::empty()).unwrap()).await.1, "nothing");
        assert_eq!(ask(post_json("/maybe", r#"{"name":"Lis"}"#)).await.1, "Lis");
        assert_eq!(ask(post_json("/maybe", "[]")).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(ask(Request::get("/find?q=a%20b").body(Body::empty()).unwrap()).await.1, "found");
        assert_eq!(ask(Request::get("/find?q=a%00b").body(Body::empty()).unwrap()).await.0, StatusCode::BAD_REQUEST);
    }
}
