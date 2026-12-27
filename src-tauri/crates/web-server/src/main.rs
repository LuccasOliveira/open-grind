mod security;

use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tower_http::services::{ServeDir, ServeFile};

const MAX_EXTERNAL_BYTES: usize = 4 * 1024 * 1024;
const MAX_MEDIA_BYTES: usize = 16 * 1024 * 1024;
const SIGNED_UPLOAD_PATHS: [&str; 2] =
	["/v5/media/upload", "/v6/chat/media/upload"];

#[derive(Clone)]
struct AppState {
	client: grindr::GrindrClient,
	data_dir: PathBuf,
	events_tx: broadcast::Sender<EventEnvelope>,
	auth_token: Option<String>,
}

#[derive(Clone, Serialize)]
struct EventEnvelope {
	event: String,
	payload: serde_json::Value,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", content = "message")]
enum WebAppError {
	Http(String),
	Api { code: u16, message: String },
	Auth(String),
	NotSignedIn,
}

impl IntoResponse for WebAppError {
	fn into_response(self) -> Response {
		let status = match &self {
			Self::NotSignedIn | Self::Auth(_) => StatusCode::UNAUTHORIZED,
			Self::Api { code, .. } => {
				StatusCode::from_u16(*code).unwrap_or(StatusCode::BAD_REQUEST)
			}
			Self::Http(_) => StatusCode::BAD_GATEWAY,
		};
		(status, Json(self)).into_response()
	}
}

impl From<grindr::GrindrError> for WebAppError {
	fn from(err: grindr::GrindrError) -> Self {
		Self::Http(err.to_string())
	}
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SignInResult {
	profile_id: String,
	restriction: Option<serde_json::Value>,
}

#[derive(Serialize, Deserialize)]
struct RawResponse {
	status: u16,
	#[serde(with = "serde_bytes")]
	body: Vec<u8>,
}

#[derive(Deserialize)]
struct RequestPayload {
	method: String,
	path: String,
	#[serde(with = "serde_bytes")]
	#[serde(default)]
	body: Option<Vec<u8>>,
}

#[derive(Deserialize)]
struct WsTokenQuery {
	token: Option<String>,
}

fn load_or_create_device(data_dir: &Path) -> grindr::DeviceInfo {
	let path = data_dir.join("device.json");
	if let Ok(bytes) = fs::read(&path) {
		if let Ok(device) = serde_json::from_slice(&bytes) {
			return device;
		}
	}
	let device = grindr::DeviceInfo::generate();
	if let Ok(json) = serde_json::to_vec_pretty(&device) {
		let _ = write_private_file(&path, &json);
	}
	device
}

fn load_credentials(data_dir: &Path) -> Option<grindr::Credentials> {
	let bytes = fs::read(data_dir.join("session.json")).ok()?;
	serde_json::from_slice(&bytes).ok()
}

fn save_credentials(data_dir: &Path, creds: Option<&grindr::Credentials>) {
	let path = data_dir.join("session.json");
	match creds {
		Some(c) => {
			if let Ok(json) = serde_json::to_vec(c) {
				let _ = write_private_file(&path, &json);
			}
		}
		None => {
			let _ = fs::remove_file(&path);
		}
	}
}

fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
	if let Some(parent) = path.parent() {
		fs::create_dir_all(parent)?;
	}
	#[cfg(unix)]
	{
		use std::io::Write;
		use std::os::unix::fs::OpenOptionsExt;
		let tmp = path.with_extension("tmp");
		let mut file = fs::OpenOptions::new()
			.write(true)
			.create(true)
			.truncate(true)
			.mode(0o600)
			.open(&tmp)?;
		file.write_all(bytes)?;
		file.sync_all()?;
		fs::rename(&tmp, path)?;
		Ok(())
	}
	#[cfg(not(unix))]
	{
		fs::write(path, bytes)
	}
}

async fn require_auth(
	State(state): State<Arc<AppState>>,
	headers: HeaderMap,
	request: axum::extract::Request,
	next: Next,
) -> Result<Response, StatusCode> {
	let Some(expected) = &state.auth_token else {
		return Ok(next.run(request).await);
	};
	let provided = headers
		.get(header::AUTHORIZATION)
		.and_then(|v| v.to_str().ok())
		.and_then(|v| v.strip_prefix("Bearer "));
	if provided == Some(expected.as_str()) {
		Ok(next.run(request).await)
	} else {
		Err(StatusCode::UNAUTHORIZED)
	}
}

async fn events_ws(
	State(state): State<Arc<AppState>>,
	Query(query): Query<WsTokenQuery>,
	ws: WebSocketUpgrade,
) -> Result<Response, StatusCode> {
	if let Some(expected) = &state.auth_token {
		if query.token.as_deref() != Some(expected.as_str()) {
			return Err(StatusCode::UNAUTHORIZED);
		}
	}
	Ok(ws.on_upgrade(move |socket| handle_events_socket(socket, state)))
}

async fn handle_events_socket(mut socket: WebSocket, state: Arc<AppState>) {
	let mut rx = state.events_tx.subscribe();
	while let Ok(evt) = rx.recv().await {
		let Ok(text) = serde_json::to_string(&evt) else {
			continue;
		};
		if socket.send(Message::Text(text.into())).await.is_err() {
			break;
		}
	}
}

async fn proxy_media(
	State(state): State<Arc<AppState>>,
	AxumPath(target): AxumPath<String>,
	headers: HeaderMap,
) -> Response {
	let mut chars = target.chars();
	let Some(tag) = chars.next() else {
		return StatusCode::BAD_REQUEST.into_response();
	};
	let fetcher = match tag {
		'i' => grindr::MediaFetcher::ImageLoader,
		'v' => grindr::MediaFetcher::MediaPlayer,
		_ => return StatusCode::BAD_REQUEST.into_response(),
	};
	let Ok(decoded) = URL_SAFE_NO_PAD.decode(chars.as_str()) else {
		return StatusCode::BAD_REQUEST.into_response();
	};
	let Ok(url) = String::from_utf8(decoded) else {
		return StatusCode::BAD_REQUEST.into_response();
	};
	if security::validate_external_https_url(&url).is_err() {
		return StatusCode::FORBIDDEN.into_response();
	}

	let range = headers
		.get(header::RANGE)
		.and_then(|v| v.to_str().ok())
		.map(str::to_owned);

	let resp = match state
		.client
		.fetch_media(grindr::MediaRequest {
			url: &url,
			range: range.as_deref(),
			max_bytes: MAX_MEDIA_BYTES,
			fetcher,
		})
		.await
	{
		Ok(r) => r,
		Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
	};

	let status =
		StatusCode::from_u16(resp.status).unwrap_or(StatusCode::BAD_GATEWAY);
	let mut builder = Response::builder()
		.status(status)
		.header(header::CONTENT_SECURITY_POLICY, "sandbox")
		.header(header::CACHE_CONTROL, "private, max-age=300");
	if let Some(ct) = resp.content_type {
		if let Ok(val) = HeaderValue::from_str(&ct) {
			builder = builder.header(header::CONTENT_TYPE, val);
		}
	}
	builder
		.body(axum::body::Body::from(Bytes::from(resp.body)))
		.unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn invoke_command(
	State(state): State<Arc<AppState>>,
	AxumPath(cmd): AxumPath<String>,
	Json(args): Json<serde_json::Value>,
) -> Result<Response, WebAppError> {
	match cmd.as_str() {
		"backend_ready" => Ok(Json(true).into_response()),
		"storage_backend" => Ok(Json("file").into_response()),
		"google_handoff_pending"
		| "hidden_account_released"
		| "recaptcha_first_party_enabled"
		| "backdrop_filter_renders" => Ok(Json(false).into_response()),
		"webview_engine" => Ok(Json("browser").into_response()),
		"account_restriction" => Ok(Json(serde_json::Value::Null).into_response()),
		"session_feature_flags" => Ok(Json(serde_json::json!({})).into_response()),
		"disguise_state" => Ok(Json(serde_json::json!({
			"available": false,
			"current": "original",
			"presets": [],
			"renameNeedsAdmin": false
		}))
		.into_response()),
		"desktop_entry_state" => Ok(Json(serde_json::json!({
			"available": false,
			"installed": false
		}))
		.into_response()),
		"updater_capability" => Ok(Json(serde_json::json!({
			"state": "unsupported",
			"detail": {
				"reason": "noReleaseArtifacts",
				"detail": { "target": "web" }
			}
		}))
		.into_response()),
		"regional_settings" => Ok(Json(serde_json::json!({
			"usesMetric": true,
			"uses24HourClock": true
		}))
		.into_response()),
		"app_languages" => Ok(Json(serde_json::json!({
			"system": []
		}))
		.into_response()),
		"current_session" => {
			let session = state.client.session_receiver().borrow().clone();
			let profile_id = session
				.and_then(|s| s.credentials.profile_id)
				.and_then(|id| id.parse::<u64>().ok());
			Ok(Json(serde_json::json!({
				"profileId": profile_id,
				"expiresAt": null,
				"stale": false
			}))
			.into_response())
		}
		"sign_in_with_email" => {
			#[derive(Deserialize)]
			#[serde(rename_all = "camelCase")]
			struct Args {
				email: String,
				password: String,
				captcha_token: Option<String>,
			}
			let parsed: Args = serde_json::from_value(args)
				.map_err(|e| WebAppError::Http(e.to_string()))?;
			let res = match parsed.captcha_token {
				Some(token) => {
					state
						.client
						.sign_in_with_email_captcha(
							&parsed.email,
							&parsed.password,
							&token,
						)
						.await?
				}
				None => {
					state
						.client
						.sign_in_with_email(&parsed.email, &parsed.password)
						.await?
				}
			};
			Ok(Json(SignInResult {
				profile_id: res.profile_id,
				restriction: None,
			})
			.into_response())
		}
		"refresh_session" => {
			state.client.refresh_session().await?;
			Ok(StatusCode::NO_CONTENT.into_response())
		}
		"sign_out" => {
			state.client.sign_out().await;
			Ok(StatusCode::NO_CONTENT.into_response())
		}
		"request" => {
			#[derive(Deserialize)]
			struct Args {
				payload: String,
			}
			let parsed: Args = serde_json::from_value(args)
				.map_err(|e| WebAppError::Http(e.to_string()))?;
			let bytes = STANDARD
				.decode(&parsed.payload)
				.map_err(|e| WebAppError::Http(e.to_string()))?;
			let req_payload: RequestPayload = rmp_serde::from_slice(&bytes)
				.map_err(|e| WebAppError::Http(e.to_string()))?;

			if let Err(msg) = security::validate_rest_path(&req_payload.path) {
				return Err(WebAppError::Api {
					code: 400,
					message: msg,
				});
			}
			let clean_path =
				req_payload.path.split(['?', '#']).next().unwrap_or("");
			if SIGNED_UPLOAD_PATHS.contains(&clean_path) {
				return Err(WebAppError::Api {
					code: 400,
					message: "Signed upload path requires upload command"
						.to_owned(),
				});
			}
			let method = grindr::Method::from_str(&req_payload.method)
				.map_err(|_| WebAppError::Api {
					code: 400,
					message: format!("Invalid method: {}", req_payload.method),
				})?;
			let json_body: Option<serde_json::Value> = match req_payload.body {
				Some(b) => Some(
					rmp_serde::from_slice(&b)
						.map_err(|e| WebAppError::Http(e.to_string()))?,
				),
				None => None,
			};

			let req = state.client.request(method, &req_payload.path);
			let req = match &json_body {
				Some(b) => req.json(b),
				None => req,
			};
			let raw = req.send().await?;
			let encoded = rmp_serde::encode::to_vec_named(&RawResponse {
				status: raw.status,
				body: raw.body,
			})
			.map(|b| STANDARD.encode(b))
			.map_err(|e| WebAppError::Http(e.to_string()))?;
			Ok(Json(encoded).into_response())
		}
		"fetch_external" => {
			#[derive(Deserialize)]
			struct Args {
				url: String,
				range: Option<String>,
			}
			let parsed: Args = serde_json::from_value(args)
				.map_err(|e| WebAppError::Http(e.to_string()))?;
			if let Err(msg) = security::validate_external_https_url(&parsed.url)
			{
				return Err(WebAppError::Api {
					code: 403,
					message: msg,
				});
			}
			let resp = state
				.client
				.fetch_media(grindr::MediaRequest {
					url: &parsed.url,
					range: parsed.range.as_deref(),
					max_bytes: MAX_EXTERNAL_BYTES,
					fetcher: grindr::MediaFetcher::Plain,
				})
				.await?;
			let encoded = rmp_serde::encode::to_vec_named(&RawResponse {
				status: resp.status,
				body: Vec::from(resp.body),
			})
			.map(|b| STANDARD.encode(b))
			.map_err(|e| WebAppError::Http(e.to_string()))?;
			Ok(Json(encoded).into_response())
		}
		"ws_connect" => {
			state.client.connect().await;
			Ok(StatusCode::NO_CONTENT.into_response())
		}
		"ws_reconnect" => {
			state.client.set_active(false);
			state.client.set_active(true);
			Ok(StatusCode::NO_CONTENT.into_response())
		}
		"ws_send" => {
			#[derive(Deserialize)]
			struct Args {
				command: grindr::WsCommand,
			}
			let parsed: Args = serde_json::from_value(args)
				.map_err(|e| WebAppError::Http(e.to_string()))?;
			state
				.client
				.ws_sender()
				.try_send(parsed.command)
				.map_err(|e| WebAppError::Http(format!("WS send failed: {e}")))?;
			Ok(StatusCode::NO_CONTENT.into_response())
		}
		"read_app_data" => {
			#[derive(Deserialize)]
			struct Args {
				file: String,
			}
			let parsed: Args = serde_json::from_value(args)
				.map_err(|e| WebAppError::Http(e.to_string()))?;
			let filename = app_data_filename(&parsed.file)?;
			match fs::read(state.data_dir.join(filename)) {
				Ok(bytes) => Ok((
					[(header::CONTENT_TYPE, "application/octet-stream")],
					bytes,
				)
					.into_response()),
				Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
					Ok(Json(serde_json::Value::Null).into_response())
				}
				Err(e) => Err(WebAppError::Http(e.to_string())),
			}
		}
		"write_app_data" => {
			#[derive(Deserialize)]
			struct Args {
				file: String,
				content: String,
			}
			let parsed: Args = serde_json::from_value(args)
				.map_err(|e| WebAppError::Http(e.to_string()))?;
			let filename = app_data_filename(&parsed.file)?;
			let bytes = STANDARD
				.decode(&parsed.content)
				.map_err(|e| WebAppError::Http(e.to_string()))?;
			write_private_file(&state.data_dir.join(filename), &bytes)
				.map_err(|e| WebAppError::Http(e.to_string()))?;
			Ok(StatusCode::NO_CONTENT.into_response())
		}
		"remove_app_data" => {
			#[derive(Deserialize)]
			struct Args {
				file: String,
			}
			let parsed: Args = serde_json::from_value(args)
				.map_err(|e| WebAppError::Http(e.to_string()))?;
			let filename = app_data_filename(&parsed.file)?;
			let _ = fs::remove_file(state.data_dir.join(filename));
			Ok(StatusCode::NO_CONTENT.into_response())
		}
		"set_app_active" | "set_api_language" | "set_app_language"
		| "set_native_language" | "play_haptic" | "voice_cancel" => {
			Ok(StatusCode::NO_CONTENT.into_response())
		}
		_ => Err(WebAppError::Api {
			code: 501,
			message: format!("Command '{cmd}' is not implemented in web mode"),
		}),
	}
}

fn app_data_filename(file: &str) -> Result<&'static str, WebAppError> {
	match file {
		"preferences" => Ok("preferences.data"),
		"hondurasHold" => Ok("honduras-hold.data"),
		_ => Err(WebAppError::Api {
			code: 400,
			message: format!("Unknown app data file: {file}"),
		}),
	}
}

#[tokio::main]
async fn main() {
	tracing_subscriber::fmt()
		.with_env_filter(
			tracing_subscriber::EnvFilter::try_from_default_env()
				.unwrap_or_else(|_| "info".into()),
		)
		.init();

	let bind_addr: SocketAddr = std::env::var("OPEN_GRIND_WEB_ADDR")
		.unwrap_or_else(|_| "127.0.0.1:8080".to_owned())
		.parse()
		.expect("invalid OPEN_GRIND_WEB_ADDR");
	let data_dir = PathBuf::from(
		std::env::var("OPEN_GRIND_DATA_DIR")
			.unwrap_or_else(|_| "./data".to_owned()),
	);
	let static_dir = PathBuf::from(
		std::env::var("OPEN_GRIND_STATIC_DIR")
			.unwrap_or_else(|_| "./build".to_owned()),
	);
	let auth_token = std::env::var("OPEN_GRIND_WEB_TOKEN")
		.ok()
		.filter(|s| !s.is_empty());

	if auth_token.is_none() && !bind_addr.ip().is_loopback() {
		tracing::warn!(
			"OPEN_GRIND_WEB_TOKEN is not set while binding to non-loopback address {bind_addr}!"
		);
	}

	let device = load_or_create_device(&data_dir);
	let credentials = load_credentials(&data_dir);
	let resumed = credentials.clone().map(|credentials| grindr::Session {
		credentials,
		token: None,
	});
	let client = grindr::GrindrClient::new(device, resumed)
		.expect("failed to build GrindrClient");

	let (events_tx, _) = broadcast::channel::<EventEnvelope>(256);

	// Persist session changes
	{
		let mut session_rx = client.session_receiver();
		let dir = data_dir.clone();
		let mut stored = credentials;
		tokio::spawn(async move {
			while session_rx.changed().await.is_ok() {
				let next = session_rx
					.borrow()
					.as_ref()
					.map(|s| s.credentials.clone());
				if next != stored {
					save_credentials(&dir, next.as_ref());
					stored = next;
				}
			}
		});
	}

	// Forward Grindr WebSocket events to browser clients
	{
		let mut ws_rx = client.ws_receiver();
		let tx = events_tx.clone();
		tokio::spawn(async move {
			while let Ok(event) = ws_rx.recv().await {
				let safe_type = event.event_type.replace('.', "_");
				let _ = tx.send(EventEnvelope {
					event: format!("grindr:{safe_type}"),
					payload: event.payload,
				});
			}
		});
	}

	let state = Arc::new(AppState {
		client,
		data_dir,
		events_tx,
		auth_token,
	});

	let protected_api = Router::new()
		.route("/api/invoke/{cmd}", post(invoke_command))
		.route("/media/{target}", get(proxy_media))
		.layer(middleware::from_fn_with_state(state.clone(), require_auth));

	let index_file = static_dir.join("index.html");
	let spa_service =
		ServeDir::new(&static_dir).not_found_service(ServeFile::new(index_file));

	let app = Router::new()
		.merge(protected_api)
		.route("/api/events", get(events_ws))
		.fallback_service(spa_service)
		.with_state(state);

	tracing::info!("Open Grind Web listening on http://{bind_addr}");
	let listener = tokio::net::TcpListener::bind(bind_addr)
		.await
		.expect("failed to bind address");
	axum::serve(listener, app).await.expect("server error");
}
