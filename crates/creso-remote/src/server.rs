//! Axum HTTP + WebSocket server for the CresoEdit remote companion.

mod background;
mod chat_detail;
mod chat_switch;
mod compress;
mod mark;
mod new_chat;
mod origin;
mod prompt;
mod prompt_dedup;
mod queue;
mod routines;
mod schedule;
mod session;
mod themes;
mod usage;
mod usage_limit;

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use creso_agents::ProviderId;
use creso_agents::claude_mode::{MODE_OPTION_ID, PERMISSION_OPTION_ID, PermissionChoice};
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tracing::{info, warn};

use crate::RemoteError;
use crate::assets::serve_asset;
use crate::protocol::{
    API_VERSION, ChatDetailDto, MeResponse, PROMPT_BODY_LIMIT, RemoteCommand, RemoteServerStatus,
    RespondPermissionRequest, RespondPlanRequest, SetConfigOptionRequest,
};
use crate::qr::{detect_lan_ipv4, resolve_access_url};
use crate::state::RemoteBridge;
use crate::ws::run_ws_session;
use background::{handle_cancel_wakeup, handle_stop_background_task};
use chat_detail::handle_chat_detail;
use new_chat::{handle_create_chat, handle_provider_models};
use origin::{normalize_origin, origin_allowed, require_same_origin};
use prompt::handle_send_prompt;
use queue::{
    handle_edit_queued_prompt, handle_remove_queued_prompt, handle_remove_scheduled_prompt,
    handle_send_queued_prompt_now, handle_send_scheduled_prompt_now, handle_steer_queued_prompt,
};
use schedule::handle_schedule_prompt;
use session::{authenticate, handle_logout, handle_pair};
use usage_limit::handle_cancel_usage_limit_continue;

/// Maximum time `axum::serve` waits for in-flight HTTP connections to drain after shutdown is
/// signalled before forcing the server down.
const GRACEFUL_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// Maximum time the server's Tokio runtime waits for blocking pool tasks to exit after the HTTP
/// server finishes.
const RUNTIME_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(1);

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
    /// Configured public URL as `scheme://authority`, accepted as `Origin` (WebSocket and REST).
    public_origin: Option<String>,
    /// Flips to `true` when the server begins shutting down so in-flight host waits can abort.
    shutdown: watch::Receiver<bool>,
    /// Request IDs of recent prompts, so a retried prompt reaches the chat once.
    sent_prompts: Arc<prompt_dedup::SentPrompts>,
}

impl AppRouterState {
    /// Resolves once server shutdown has been signalled (or the shutdown sender is dropped).
    pub(super) async fn wait_for_shutdown(&self) {
        let mut rx = self.shutdown.clone();
        let _ = rx.wait_for(|&stopped| stopped).await;
    }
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
    shutdown_tx: watch::Sender<bool>,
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
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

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
            shutdown_tx,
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

    /// Signals the server to begin shutting down without waiting for its thread to exit.
    pub fn signal_shutdown(&self) {
        let _ = self.shutdown_tx.send_replace(true);
    }

    /// Gracefully stops the server and waits for its runtime thread to exit.
    pub fn stop(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.signal_shutdown();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
            self.bridge.set_server_status(RemoteServerStatus::Stopped);
        }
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
    shutdown_rx: watch::Receiver<bool>,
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
            public_origin: config.public_url.as_deref().and_then(normalize_origin),
            shutdown: shutdown_rx.clone(),
            sent_prompts: Arc::default(),
        });

        let mut serve_shutdown = shutdown_rx.clone();
        let mut deadline_shutdown = shutdown_rx;
        let server = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = serve_shutdown.wait_for(|&stopped| stopped).await;
        });

        let outcome = tokio::select! {
            result = server => Some(result),
            () = async move {
                let _ = deadline_shutdown.wait_for(|&stopped| stopped).await;
                tokio::time::sleep(GRACEFUL_SHUTDOWN_TIMEOUT).await;
            } => None,
        };

        match outcome {
            Some(Err(err)) => {
                warn!(?err, "Remote companion server exited with error");
                bridge.set_server_status(RemoteServerStatus::Failed(err.to_string()));
            }
            Some(Ok(())) => {
                bridge.set_server_status(RemoteServerStatus::Stopped);
                info!("CresoEdit remote companion server stopped");
            }
            None => {
                warn!(
                    timeout_secs = GRACEFUL_SHUTDOWN_TIMEOUT.as_secs(),
                    "Remote companion server graceful shutdown timed out; forcing close"
                );
                bridge.set_server_status(RemoteServerStatus::Stopped);
            }
        }
    });

    runtime.shutdown_timeout(RUNTIME_SHUTDOWN_TIMEOUT);
}

fn build_router(state: AppRouterState) -> Router {
    let state = Arc::new(state);
    Router::new()
        .route("/api/v1/health", get(handle_health))
        .route("/api/v1/pair", post(handle_pair))
        .route("/api/v1/logout", post(handle_logout))
        .route("/api/v1/me", get(handle_me))
        .route("/api/v1/themes", get(themes::handle_themes))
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
            // Only this route takes images; every other one keeps Axum's 2 MiB default.
            post(handle_send_prompt).layer(DefaultBodyLimit::max(PROMPT_BODY_LIMIT)),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/queue/{prompt_id}",
            patch(handle_edit_queued_prompt).delete(handle_remove_queued_prompt),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/queue/{prompt_id}/send",
            post(handle_send_queued_prompt_now),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/queue/{prompt_id}/steer",
            post(handle_steer_queued_prompt),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/scheduled",
            post(handle_schedule_prompt),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/scheduled/{prompt_id}/send",
            post(handle_send_scheduled_prompt_now),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/scheduled/{prompt_id}",
            delete(handle_remove_scheduled_prompt),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/cancel",
            post(handle_cancel_turn),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/background/stop",
            post(handle_stop_background_task),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/wakeup/cancel",
            post(handle_cancel_wakeup),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/chats/{chat_id}/usage-limit/cancel",
            post(handle_cancel_usage_limit_continue),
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
        .merge(chat_detail::list_action_routes())
        .route(
            "/api/v1/workspaces/{workspace_id}/providers/{provider}/models",
            get(handle_provider_models),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/git",
            get(handle_workspace_git),
        )
        .route(
            "/api/v1/workspaces/{workspace_id}/routines",
            get(routines::handle_routines),
        )
        .merge(chat_switch::routes().merge(usage::routes()))
        .route("/api/v1/ws", get(handle_ws))
        .fallback(handle_static)
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            require_same_origin,
        ))
        .layer(axum::middleware::from_fn(compress::compress_response))
        .with_state(state)
}

async fn handle_health() -> impl IntoResponse {
    Json(json!({ "ok": true, "api_version": API_VERSION }))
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
        planned_messages: state.bridge.planned_messages_enabled(),
        host_name: state.bridge.host_name().to_owned(),
        host_theme: state.bridge.host_theme(),
        account_usage: true,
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
    if let Some(resp) = approvals_denied(&state.bridge) {
        return resp;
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
    if let Some(resp) = approvals_denied(&state.bridge) {
        return resp;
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
    let detail = state.bridge.active_chat_detail(&workspace_id, &chat_id);
    if let Some(resp) = permission_change_denied(&state.bridge, detail.as_ref(), &req) {
        return resp;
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

/// Query of the WebSocket route.
#[derive(Debug, serde::Deserialize)]
struct WsQuery {
    /// Present when the client follows its open chat itself (`watch_chat`).
    chat_deltas: Option<String>,
}

async fn handle_ws(
    State(state): State<Arc<AppRouterState>>,
    Query(query): Query<WsQuery>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if !origin_allowed(&headers, state.public_origin.as_deref()) {
        warn!("Rejected Remote WebSocket handshake from a foreign Origin");
        return forbidden_response("Origin not allowed");
    }
    let Some(device) = authenticate(&state.bridge, &headers) else {
        return unauthorized_response();
    };
    let bridge = state.bridge.clone();
    let shutdown = state.shutdown.clone();
    let chat_deltas = query.chat_deltas.is_some();
    ws.on_upgrade(move |socket| run_ws_session(socket, bridge, device, chat_deltas, shutdown))
}

async fn handle_static(State(state): State<Arc<AppRouterState>>, uri: Uri) -> Response {
    if uri.path() == "/host-icon.webp" {
        return crate::assets::host_icon_response(&state.bridge);
    }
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

fn unauthorized_response() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "error": "Authentication required" })),
    )
        .into_response()
}

/// Error response returned when a handler is interrupted by server shutdown.
pub(super) fn shutting_down_response() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "error": "CresoEdit remote server is shutting down." })),
    )
        .into_response()
}

/// A Claude chat's permissions change only through its permission control, and raising them
/// above the workspace's approval mode answers permission prompts, so it follows the approvals
/// setting like an approval does.
fn permission_change_denied(
    bridge: &RemoteBridge,
    detail: Option<&ChatDetailDto>,
    req: &SetConfigOptionRequest,
) -> Option<Response> {
    let claude = detail.is_some_and(|d| d.summary.provider == ProviderId::Claude);
    if claude && req.option_id == MODE_OPTION_ID {
        return Some(forbidden_response(
            "Change a Claude chat's permissions with its Permissions control",
        ));
    }
    if req.option_id != PERMISSION_OPTION_ID {
        return None;
    }
    let current = detail.and_then(|d| d.approval_mode);
    let raises = PermissionChoice::parse(&req.value).is_some_and(|choice| {
        choice.grants_approvals() && current.is_none_or(|mode| choice.raises_above(mode))
    });
    if raises {
        approvals_denied(bridge)
    } else {
        None
    }
}

/// The one check for "Allow approvals from remote devices": every route that answers a
/// permission or plan prompt, or would reject a pending plan, asks here first. Returns the
/// `403` to send when the setting is off.
fn approvals_denied(bridge: &RemoteBridge) -> Option<Response> {
    (!bridge.allow_approvals())
        .then(|| forbidden_response("Remote approvals are disabled in CresoEdit settings"))
}

fn forbidden_response(msg: &str) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "error": msg }))).into_response()
}

fn not_found_response(msg: &str) -> Response {
    (StatusCode::NOT_FOUND, Json(json!({ "error": msg }))).into_response()
}

#[cfg(test)]
mod chat_switch_tests;

#[cfg(test)]
mod origin_rest_tests;

#[cfg(test)]
mod prompt_tests;

#[cfg(test)]
mod queue_tests;

#[cfg(test)]
mod routines_tests;

#[cfg(test)]
mod schedule_tests;

#[cfg(test)]
mod shutdown_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod ws_tests;

#[cfg(test)]
mod permission_tests;
