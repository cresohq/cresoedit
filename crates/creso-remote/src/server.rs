//! Axum HTTP + WebSocket server for the CresoEdit remote companion.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tracing::{info, warn};

use crate::RemoteError;
use crate::assets::serve_asset;
use crate::auth::{AuthenticatedDevice, PairFailure};
use crate::protocol::{
    API_VERSION, CreateChatRequest, EditQueuedPromptRequest, MeResponse, PairRequest, PairResponse,
    QueuedPromptEditError, QueuedPromptEditReply, RemoteCommand, RemoteServerStatus,
    RespondPermissionRequest, RespondPlanRequest, SendPromptRequest, SetConfigOptionRequest,
};
use crate::qr::{detect_lan_ipv4, resolve_access_url};
use crate::state::RemoteBridge;
use crate::ws::run_ws_session;

/// Cookie name used to store the paired device token in browser/PWA clients.
const SESSION_COOKIE_NAME: &str = "creso_remote_token";

/// One year in seconds for persistent paired-device cookies.
const COOKIE_MAX_AGE_SECS: u64 = 31_536_000;

/// Runtime parameters for starting the remote companion HTTP/WS server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteServerConfig {
    /// IP address to bind (e.g. `"0.0.0.0"` for LAN or `"127.0.0.1"` for local proxy).
    pub bind_addr: String,
    /// TCP port to listen on (`0` chooses an ephemeral port, useful for tests).
    pub port: u16,
    /// Optional external base URL (e.g. `"https://creso.example.com"` behind nginx/Tailscale).
    pub public_url: Option<String>,
}

/// Shared state passed to Axum route handlers.
#[derive(Debug, Clone)]
struct AppRouterState {
    bridge: RemoteBridge,
    public_url_is_https: bool,
}

/// Handle to a running background remote companion server thread.
///
/// Dropping the handle triggers graceful shutdown and resets the bridge status to
/// [`RemoteServerStatus::Stopped`].
#[derive(Debug)]
pub struct RemoteServerHandle {
    bound_addr: SocketAddr,
    access_url: String,
    bridge: RemoteBridge,
    shutdown_tx: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl RemoteServerHandle {
    /// Starts the HTTP/WS server on a dedicated background Tokio thread.
    ///
    /// Returns immediately once the TCP socket is bound (or with an error if binding fails).
    ///
    /// # Errors
    ///
    /// Returns [`RemoteError::InvalidBindAddr`], [`RemoteError::Bind`], or [`RemoteError::Runtime`].
    pub fn start(config: &RemoteServerConfig, bridge: RemoteBridge) -> Result<Self, RemoteError> {
        let ip: IpAddr = config
            .bind_addr
            .trim()
            .parse()
            .map_err(|_| RemoteError::InvalidBindAddr(config.bind_addr.clone()))?;
        let requested_addr = SocketAddr::new(ip, config.port);
        let public_url_is_https = config
            .public_url
            .as_deref()
            .is_some_and(|u| u.trim().to_ascii_lowercase().starts_with("https://"));

        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<SocketAddr, RemoteError>>();
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

        let thread_cfg = config.clone();
        let thread_bridge = bridge.clone();

        let join = thread::Builder::new()
            .name(String::from("creso-remote-server"))
            .spawn(move || {
                run_server_thread(
                    requested_addr,
                    &thread_cfg,
                    public_url_is_https,
                    thread_bridge,
                    ready_tx,
                    shutdown_rx,
                );
            })
            .map_err(|err| RemoteError::Runtime(err.to_string()))?;

        let bound_addr = ready_rx
            .recv()
            .map_err(|_| RemoteError::Runtime(String::from("server thread terminated early")))??;

        let access_url = resolve_access_url(
            &config.bind_addr,
            bound_addr.port(),
            config.public_url.as_deref(),
            detect_lan_ipv4(),
        );

        Ok(Self {
            bound_addr,
            access_url,
            bridge,
            shutdown_tx: Some(shutdown_tx),
            thread: Some(join),
        })
    }

    /// Actual local socket address the server is bound to.
    #[must_use]
    pub const fn bound_addr(&self) -> SocketAddr {
        self.bound_addr
    }

    /// Resolved base URL for QR codes and browser links.
    #[must_use]
    pub fn access_url(&self) -> &str {
        &self.access_url
    }

    /// Gracefully stops the server and waits for its runtime thread to exit.
    pub fn stop(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        self.bridge.set_server_status(RemoteServerStatus::Stopped);
    }
}

impl Drop for RemoteServerHandle {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn run_server_thread(
    requested_addr: SocketAddr,
    config: &RemoteServerConfig,
    public_url_is_https: bool,
    bridge: RemoteBridge,
    ready_tx: std::sync::mpsc::Sender<Result<SocketAddr, RemoteError>>,
    shutdown_rx: oneshot::Receiver<()>,
) {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            let _ = ready_tx.send(Err(RemoteError::Runtime(err.to_string())));
            return;
        }
    };

    runtime.block_on(async move {
        let listener = match TcpListener::bind(requested_addr).await {
            Ok(l) => l,
            Err(source) => {
                let err = RemoteError::Bind {
                    addr: requested_addr.to_string(),
                    source,
                };
                bridge.set_server_status(RemoteServerStatus::Failed(err.to_string()));
                let _ = ready_tx.send(Err(err));
                return;
            }
        };

        let local_addr = match listener.local_addr() {
            Ok(addr) => addr,
            Err(source) => {
                let err = RemoteError::Bind {
                    addr: requested_addr.to_string(),
                    source,
                };
                bridge.set_server_status(RemoteServerStatus::Failed(err.to_string()));
                let _ = ready_tx.send(Err(err));
                return;
            }
        };

        let access_url = resolve_access_url(
            &config.bind_addr,
            local_addr.port(),
            config.public_url.as_deref(),
            detect_lan_ipv4(),
        );

        bridge.set_server_status(RemoteServerStatus::Running {
            bound_addr: local_addr.to_string(),
            access_url: access_url.clone(),
            connected_clients: 0,
        });
        info!(%local_addr, %access_url, "CresoEdit remote companion server started");

        let _ = ready_tx.send(Ok(local_addr));

        let router = build_router(AppRouterState {
            bridge: bridge.clone(),
            public_url_is_https,
        });

        let server = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        });

        if let Err(err) = server.await {
            warn!(?err, "Remote companion server exited with error");
            bridge.set_server_status(RemoteServerStatus::Failed(err.to_string()));
        } else {
            bridge.set_server_status(RemoteServerStatus::Stopped);
            info!("CresoEdit remote companion server stopped");
        }
    });
}

fn build_router(state: AppRouterState) -> Router {
    Router::new()
        .route("/api/v1/health", get(handle_health))
        .route("/api/v1/pair", post(handle_pair))
        .route("/api/v1/logout", post(handle_logout))
        .route("/api/v1/me", get(handle_me))
        .route("/api/v1/workspaces", get(handle_workspaces))
        .route(
            "/api/v1/workspaces/{workspace_id}/chats",
            get(handle_workspace_chats).post(handle_create_chat),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}",
            get(handle_chat_detail),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/prompt",
            post(handle_send_prompt),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/queue/{prompt_id}",
            patch(handle_edit_queued_prompt),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/queue/{prompt_id}/send",
            post(handle_send_queued_prompt_now),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/cancel",
            post(handle_cancel_turn),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/permission",
            post(handle_respond_permission),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/plan",
            post(handle_respond_plan),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/config",
            post(handle_set_config_option),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/restore",
            post(handle_restore_chat),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/archive",
            post(handle_archive_chat),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/git",
            get(handle_workspace_git),
        )
        .route("/api/v1/ws", get(handle_ws))
        .fallback(handle_static)
        .with_state(Arc::new(state))
}

async fn handle_health() -> impl IntoResponse {
    Json(json!({ "ok": true, "api_version": API_VERSION }))
}

async fn handle_pair(
    State(state): State<Arc<AppRouterState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<PairRequest>,
) -> Response {
    let client_ip = resolve_client_ip(peer.ip(), &headers);
    let label = req
        .device_label
        .as_deref()
        .or_else(|| infer_device_label_from_ua(&headers));

    match state.bridge.redeem_pairing(client_ip, &req.code, label) {
        Ok((device, token)) => {
            let secure = is_https_request(&headers, state.public_url_is_https);
            let cookie = build_session_cookie(&token, secure);
            let body = PairResponse {
                device_id: device.id,
                device_label: device.label,
                token,
            };
            let mut resp = (StatusCode::OK, Json(body)).into_response();
            if let Ok(val) = HeaderValue::from_str(&cookie) {
                resp.headers_mut().insert(header::SET_COOKIE, val);
            }
            resp
        }
        Err(PairFailure::RateLimited) => (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "Too many pairing attempts. Please wait a minute." })),
        )
            .into_response(),
        Err(PairFailure::InvalidOrExpired) => (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Invalid or expired pairing code." })),
        )
            .into_response(),
    }
}

async fn handle_logout(State(state): State<Arc<AppRouterState>>, headers: HeaderMap) -> Response {
    let secure = is_https_request(&headers, state.public_url_is_https);
    let clear_cookie = if secure {
        format!("{SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Strict; Secure; Path=/; Max-Age=0")
    } else {
        format!("{SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0")
    };
    let mut resp = (StatusCode::OK, Json(json!({ "ok": true }))).into_response();
    if let Ok(val) = HeaderValue::from_str(&clear_cookie) {
        resp.headers_mut().insert(header::SET_COOKIE, val);
    }
    resp
}

async fn handle_me(State(state): State<Arc<AppRouterState>>, headers: HeaderMap) -> Response {
    let Some(device) = authenticate(&state.bridge, &headers) else {
        return unauthorized_response();
    };
    Json(MeResponse {
        api_version: API_VERSION,
        device_id: device.id,
        device_label: device.label,
        allow_approvals: state.bridge.allow_approvals(),
        host_name: state.bridge.host_name().to_owned(),
    })
    .into_response()
}

async fn handle_workspaces(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    Json(json!({ "workspaces": state.bridge.list_workspaces() })).into_response()
}

async fn handle_workspace_chats(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let Some(payload) = state.bridge.workspace_chats(&workspace_id) else {
        return not_found_response("Workspace not found");
    };
    Json(payload).into_response()
}

async fn handle_chat_detail(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id)): Path<(String, String)>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let Some(detail) = state.bridge.chat_detail(&workspace_id, &chat_id) else {
        return not_found_response("Chat not found");
    };
    Json(detail).into_response()
}

async fn handle_create_chat(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
    Json(req): Json<CreateChatRequest>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::CreateChat {
            workspace_id,
            provider: req.provider,
            profile_id: req.profile_id,
            model_id: req.model_id,
            initial_prompt: req.initial_prompt,
        },
    )
}

async fn handle_send_prompt(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    Json(req): Json<SendPromptRequest>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    if req.prompt.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Prompt cannot be empty" })),
        )
            .into_response();
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::SendPrompt {
            workspace_id,
            chat_id,
            prompt: req.prompt,
        },
    )
}

async fn handle_edit_queued_prompt(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id, prompt_id)): Path<(String, String, u64)>,
    Json(edit): Json<EditQueuedPromptRequest>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let (reply, result) = QueuedPromptEditReply::new();
    if let Err(err) = state.bridge.send_command(RemoteCommand::EditQueuedPrompt {
        workspace_id,
        chat_id,
        prompt_id,
        edit,
        reply,
    }) {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": err })),
        )
            .into_response();
    }
    let (status, error) = match tokio::time::timeout(Duration::from_secs(5), result.recv()).await {
        Ok(Ok(Ok(()))) => return Json(json!({ "ok": true })).into_response(),
        Ok(Ok(Err(QueuedPromptEditError::Missing))) => (
            StatusCode::NOT_FOUND,
            "This message has already left the queue.",
        ),
        Ok(Ok(Err(QueuedPromptEditError::Changed))) => (
            StatusCode::CONFLICT,
            "The message changed. Reopen it to see the latest text.",
        ),
        Ok(Ok(Err(QueuedPromptEditError::Sending))) => {
            (StatusCode::CONFLICT, "This message is already being sent.")
        }
        Ok(Ok(Err(QueuedPromptEditError::Empty))) => {
            (StatusCode::BAD_REQUEST, "Add a message before saving.")
        }
        _ => (
            StatusCode::SERVICE_UNAVAILABLE,
            "CresoEdit took too long to save the edit. Try again.",
        ),
    };
    (status, Json(json!({ "error": error }))).into_response()
}

async fn handle_send_queued_prompt_now(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id, prompt_id)): Path<(String, String, u64)>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let Some(detail) = state.bridge.chat_detail(&workspace_id, &chat_id) else {
        return not_found_response("Chat not found");
    };
    if detail.summary.archived || !detail.queue_items.iter().any(|item| item.id == prompt_id) {
        return not_found_response("Message is no longer queued");
    }
    let allow_plan_rejection = state.bridge.allow_approvals();
    if detail.summary.has_pending_plan && !allow_plan_rejection {
        return forbidden_response("Remote approvals are disabled in CresoEdit settings");
    }
    if detail.queue_items.iter().any(|item| item.sending) {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "A queued message is already being sent" })),
        )
            .into_response();
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::SendQueuedPromptNow {
            workspace_id,
            chat_id,
            prompt_id,
            allow_plan_rejection,
        },
    )
}

async fn handle_cancel_turn(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id)): Path<(String, String)>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::CancelTurn {
            workspace_id,
            chat_id,
        },
    )
}

async fn handle_respond_permission(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    Json(req): Json<RespondPermissionRequest>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    if !state.bridge.allow_approvals() {
        return forbidden_response("Remote approvals are disabled in CresoEdit settings");
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::RespondPermission {
            workspace_id,
            chat_id,
            request_id: req.request_id,
            option_id: req.option_id,
        },
    )
}

async fn handle_respond_plan(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    Json(req): Json<RespondPlanRequest>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    if !state.bridge.allow_approvals() {
        return forbidden_response("Remote approvals are disabled in CresoEdit settings");
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::RespondPlan {
            workspace_id,
            chat_id,
            request_id: req.request_id,
            accepted: req.accepted,
            reason: req.reason,
        },
    )
}

async fn handle_set_config_option(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id)): Path<(String, String)>,
    Json(req): Json<SetConfigOptionRequest>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::SetConfigOption {
            workspace_id,
            chat_id,
            option_id: req.option_id,
            value: req.value,
        },
    )
}

async fn handle_restore_chat(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id)): Path<(String, String)>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::RestoreArchivedChat {
            workspace_id,
            chat_id,
        },
    )
}

async fn handle_archive_chat(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path((workspace_id, chat_id)): Path<(String, String)>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    dispatch_command(
        &state.bridge,
        RemoteCommand::ArchiveChat {
            workspace_id,
            chat_id,
        },
    )
}

async fn handle_workspace_git(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    Path(workspace_id): Path<String>,
) -> Response {
    if authenticate(&state.bridge, &headers).is_none() {
        return unauthorized_response();
    }
    let Some(git) = state.bridge.workspace_git(&workspace_id) else {
        return not_found_response("Workspace not found");
    };
    Json(git).into_response()
}

async fn handle_ws(
    State(state): State<Arc<AppRouterState>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let Some(device) = authenticate(&state.bridge, &headers) else {
        return unauthorized_response();
    };
    let bridge = state.bridge.clone();
    ws.on_upgrade(move |socket| run_ws_session(socket, bridge, device))
}

async fn handle_static(uri: Uri) -> Response {
    serve_asset(uri.path())
}

fn dispatch_command(bridge: &RemoteBridge, cmd: RemoteCommand) -> Response {
    match bridge.send_command(cmd) {
        Ok(()) => (StatusCode::ACCEPTED, Json(json!({ "ok": true }))).into_response(),
        Err(err) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

fn authenticate(bridge: &RemoteBridge, headers: &HeaderMap) -> Option<AuthenticatedDevice> {
    let token = extract_bearer_token(headers).or_else(|| extract_cookie_token(headers))?;
    bridge.verify_token(token)
}

fn extract_bearer_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let stripped = raw.strip_prefix("Bearer ")?.trim();
    if stripped.is_empty() {
        None
    } else {
        Some(stripped)
    }
}

fn extract_cookie_token(headers: &HeaderMap) -> Option<&str> {
    for val in headers.get_all(header::COOKIE) {
        let Ok(raw) = val.to_str() else {
            continue;
        };
        for pair in raw.split(';') {
            let trimmed = pair.trim();
            if let Some(rest) = trimmed.strip_prefix(SESSION_COOKIE_NAME)
                && let Some(token) = rest.strip_prefix('=')
                && !token.is_empty()
            {
                return Some(token.trim());
            }
        }
    }
    None
}

fn build_session_cookie(token: &str, secure: bool) -> String {
    if secure {
        format!(
            "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Strict; Secure; Path=/; Max-Age={COOKIE_MAX_AGE_SECS}"
        )
    } else {
        format!(
            "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={COOKIE_MAX_AGE_SECS}"
        )
    }
}

fn is_https_request(headers: &HeaderMap, public_url_is_https: bool) -> bool {
    if public_url_is_https {
        return true;
    }
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|proto| {
            proto
                .split(',')
                .next()
                .is_some_and(|first| first.trim().eq_ignore_ascii_case("https"))
        })
}

fn resolve_client_ip(peer_ip: IpAddr, headers: &HeaderMap) -> IpAddr {
    // Only trust X-Forwarded-For when the immediate peer is localhost (local reverse proxy like nginx).
    if peer_ip.is_loopback()
        && let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok())
        && let Some(last_hop) = xff.rsplit(',').next()
        && let Ok(parsed) = last_hop.trim().parse::<IpAddr>()
    {
        return parsed;
    }
    peer_ip
}

fn infer_device_label_from_ua(headers: &HeaderMap) -> Option<&'static str> {
    let ua = headers.get(header::USER_AGENT)?.to_str().ok()?;
    let lower = ua.to_ascii_lowercase();
    if lower.contains("android") {
        Some("Android Phone")
    } else if lower.contains("iphone") {
        Some("iPhone")
    } else if lower.contains("ipad") {
        Some("iPad")
    } else if lower.contains("macintosh") {
        Some("Mac Browser")
    } else if lower.contains("windows") {
        Some("Windows Browser")
    } else if lower.contains("linux") {
        Some("Linux Browser")
    } else {
        None
    }
}

fn unauthorized_response() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "error": "Authentication required" })),
    )
        .into_response()
}

fn forbidden_response(msg: &str) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "error": msg }))).into_response()
}

fn not_found_response(msg: &str) -> Response {
    (StatusCode::NOT_FOUND, Json(json!({ "error": msg }))).into_response()
}

#[cfg(test)]
mod queue_tests;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::net::SocketAddr;
    use std::path::PathBuf;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    use crate::protocol::{
        RemoteCommand, RemoteServerStatus, WorkspaceOverviewDto, WorkspaceSnapshot,
    };
    use crate::{RemoteBridge, RemoteServerConfig, RemoteServerHandle};

    pub(super) async fn http_request(
        addr: SocketAddr,
        raw_request: &str,
    ) -> Result<String, Box<dyn std::error::Error>> {
        let mut stream = TcpStream::connect(addr).await?;
        stream.write_all(raw_request.as_bytes()).await?;
        stream.flush().await?;
        let mut response = String::new();
        stream.read_to_string(&mut response).await?;
        Ok(response)
    }

    fn seed_workspace(bridge: &RemoteBridge) {
        let mut workspaces = BTreeMap::new();
        workspaces.insert(
            String::from("ws-1"),
            WorkspaceSnapshot {
                overview: Some(WorkspaceOverviewDto {
                    id: String::from("ws-1"),
                    name: String::from("cresoedit"),
                    path: String::from("/tmp/cresoedit"),
                    active_chat_count: 1,
                    archived_chat_count: 0,
                    working_count: 0,
                    approval_count: 0,
                    error_count: 0,
                    git_branch: Some(String::from("main")),
                    git_dirty_count: 2,
                    window_open: true,
                    pinned: false,
                }),
                root_path: PathBuf::from("/tmp/cresoedit"),
                active_chats: Vec::new(),
                archived_chats: std::sync::Arc::default(),
                git: None,
                providers: Vec::new(),
            },
        );
        bridge.sync_workspaces(workspaces);
    }

    pub(super) async fn pair_device(
        addr: SocketAddr,
        bridge: &RemoteBridge,
        extra_headers: &str,
    ) -> Result<(String, String), Box<dyn std::error::Error>> {
        let challenge = bridge.start_pairing()?;
        let body = format!(
            r#"{{"code":"{}","device_label":"Test Phone"}}"#,
            challenge.code
        );
        let req = format!(
            "POST /api/v1/pair HTTP/1.1\r\nHost: localhost\r\n{extra_headers}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let resp = http_request(addr, &req).await?;
        let (_, json_body) = resp
            .split_once("\r\n\r\n")
            .ok_or("missing HTTP body separator")?;
        let parsed: serde_json::Value = serde_json::from_str(json_body)?;
        let token = parsed
            .get("token")
            .and_then(serde_json::Value::as_str)
            .ok_or("missing token in pair response")?
            .to_owned();
        Ok((resp, token))
    }

    #[test]
    fn server_auth_pairing_and_commands_work_end_to_end() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let bridge = RemoteBridge::new(dir.path().join("devices.json"), true);
        seed_workspace(&bridge);

        let cfg = RemoteServerConfig {
            bind_addr: String::from("127.0.0.1"),
            port: 0,
            public_url: None,
        };
        let handle = RemoteServerHandle::start(&cfg, bridge.clone())?;
        let addr = handle.bound_addr();
        assert!(matches!(
            bridge.server_status(),
            RemoteServerStatus::Running { .. }
        ));

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;

        rt.block_on(async {
            let unauth = http_request(
                addr,
                "GET /api/v1/workspaces HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
            )
            .await?;
            assert!(unauth.starts_with("HTTP/1.1 401"));

            let (pair_resp, token) = pair_device(addr, &bridge, "").await?;
            assert!(pair_resp.starts_with("HTTP/1.1 200"));
            let pair_lower = pair_resp.to_ascii_lowercase();
            assert!(pair_lower.contains("set-cookie: creso_remote_token="));
            // Plain HTTP in LAN must NOT set Secure so local networks work without nginx.
            assert!(!pair_lower.contains("; secure;"));

            // Reverse proxy HTTPS header MUST set Secure on cookie.
            let (https_pair_resp, _) =
                pair_device(addr, &bridge, "X-Forwarded-Proto: https\r\n").await?;
            assert!(https_pair_resp.to_ascii_lowercase().contains("; secure;"));

            let ws_req = format!(
                "GET /api/v1/workspaces HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
            );
            let ws_resp = http_request(addr, &ws_req).await?;
            assert!(ws_resp.starts_with("HTTP/1.1 200"));
            assert!(ws_resp.contains("cresoedit"));

            let prompt_body = r#"{"prompt":"Hello from phone"}"#;
            let prompt_req = format!(
                "POST /api/v1/workspaces/ws-1/chats/chat-1/prompt HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{prompt_body}",
                prompt_body.len()
            );
            assert!(
                http_request(addr, &prompt_req)
                    .await?
                    .starts_with("HTTP/1.1 202")
            );
            assert_eq!(
                bridge.command_receiver().try_recv()?,
                RemoteCommand::SendPrompt {
                    workspace_id: String::from("ws-1"),
                    chat_id: String::from("chat-1"),
                    prompt: String::from("Hello from phone"),
                }
            );

            bridge.set_allow_approvals(false);
            let perm_body = r#"{"request_id":"req-1","option_id":"allow"}"#;
            let perm_req = format!(
                "POST /api/v1/workspaces/ws-1/chats/chat-1/permission HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{perm_body}",
                perm_body.len()
            );
            assert!(
                http_request(addr, &perm_req)
                    .await?
                    .starts_with("HTTP/1.1 403")
            );
            Ok::<(), Box<dyn std::error::Error>>(())
        })?;

        handle.stop();
        assert_eq!(bridge.server_status(), RemoteServerStatus::Stopped);
        Ok(())
    }
}
