/**
 * Versioned /api/v1 REST + auto-reconnecting WebSocket client for CresoEdit Remote.
 */

async function requestJson(path, options = {}) {
  const headers = { ...(options.headers || {}) };
  if (options.body !== undefined) {
    headers["Content-Type"] = "application/json";
  }

  const res = await fetch(path, {
    credentials: "same-origin",
    ...options,
    headers,
    body: options.body !== undefined ? JSON.stringify(options.body) : undefined,
  });

  let data = null;
  try {
    data = await res.json();
  } catch {
    data = null;
  }

  if (!res.ok) {
    const err = new Error(data?.error || `Request failed (${res.status})`);
    err.status = res.status;
    err.code = data?.code;
    throw err;
  }
  return data;
}

function routinesPath(workspaceId, ...rest) {
  return ["/api/v1/workspaces", workspaceId, "routines", ...rest]
    .map((part, index) => (index === 0 ? part : encodeURIComponent(part)))
    .join("/");
}

export const api = {
  pair(code, deviceLabel) {
    return requestJson("/api/v1/pair", {
      method: "POST",
      body: {
        code,
        device_label: deviceLabel || null,
      },
    });
  },
  logout() {
    return requestJson("/api/v1/logout", { method: "POST" });
  },
  me() {
    return requestJson("/api/v1/me");
  },
  themes() {
    return requestJson("/api/v1/themes");
  },
  /** Usage limits of every agent account; the host reads old values again in the background. */
  accountUsage() {
    return requestJson("/api/v1/usage");
  },
  refreshAccountUsage() {
    return requestJson("/api/v1/usage/refresh", { method: "POST" });
  },
  workspaces() {
    return requestJson("/api/v1/workspaces");
  },
  workspaceChats(workspaceId) {
    return requestJson(`/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats`);
  },
  /** The chat, and the `base` to follow its changes from (`null` for archived chats). */
  async chatDetail(workspaceId, chatId) {
    const { live_base: base = null, ...detail } = await requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}?live=1`,
    );
    return { detail, base };
  },
  createChat(workspaceId, payload) {
    return requestJson(`/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats`, {
      method: "POST",
      body: payload,
    });
  },
  providerModels(workspaceId, provider) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/providers/${encodeURIComponent(provider)}/models`,
    );
  },
  /** `requestId` makes a repeat of the same send a no-op on the server. */
  sendPrompt(workspaceId, chatId, prompt, images = [], requestId = null) {
    const body = images.length > 0 ? { prompt, images } : { prompt };
    if (requestId) body.request_id = requestId;
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/prompt`,
      { method: "POST", body },
    );
  },
  sendQueuedPromptNow(workspaceId, chatId, promptId) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/queue/${encodeURIComponent(promptId)}/send`,
      { method: "POST" },
    );
  },
  steerQueuedPrompt(workspaceId, chatId, promptId) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/queue/${encodeURIComponent(promptId)}/steer`,
      { method: "POST" },
    );
  },
  editQueuedPrompt(workspaceId, chatId, promptId, originalText, text) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/queue/${encodeURIComponent(promptId)}`,
      { method: "PATCH", body: { original_text: originalText, text } },
    );
  },
  removeQueuedPrompt(workspaceId, chatId, promptId) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/queue/${encodeURIComponent(promptId)}`,
      { method: "DELETE" },
    );
  },
  schedulePrompt(workspaceId, chatId, text, sendAtSecs) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/scheduled`,
      { method: "POST", body: { text, send_at_secs: sendAtSecs } },
    );
  },
  sendScheduledPromptNow(workspaceId, chatId, promptId) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/scheduled/${encodeURIComponent(promptId)}/send`,
      { method: "POST" },
    );
  },
  removeScheduledPrompt(workspaceId, chatId, promptId) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/scheduled/${encodeURIComponent(promptId)}`,
      { method: "DELETE" },
    );
  },
  cancelTurn(workspaceId, chatId) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/cancel`,
      { method: "POST" },
    );
  },
  stopBackgroundTask(workspaceId, chatId, taskId) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/background/stop`,
      { method: "POST", body: { task_id: taskId } },
    );
  },
  cancelWakeup(workspaceId, chatId) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/wakeup/cancel`,
      { method: "POST" },
    );
  },
  cancelUsageLimitContinue(workspaceId, chatId) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/usage-limit/cancel`,
      { method: "POST" },
    );
  },
  respondPermission(workspaceId, chatId, requestId, optionId) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/permission`,
      { method: "POST", body: { request_id: requestId, option_id: optionId } },
    );
  },
  respondPlan(workspaceId, chatId, requestId, accepted, reason = null) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/plan`,
      { method: "POST", body: { request_id: requestId, accepted, reason } },
    );
  },
  setConfigOption(workspaceId, chatId, optionId, value) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/config`,
      { method: "POST", body: { option_id: optionId, value } },
    );
  },
  switchChatAccount(workspaceId, chatId, body) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/account`,
      { method: "POST", body },
    );
  },
  switchChatProvider(workspaceId, chatId, provider) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/provider`,
      { method: "POST", body: { provider } },
    );
  },
  restoreChat(workspaceId, chatId) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/restore`,
      { method: "POST" },
    );
  },
  archiveChat(workspaceId, chatId) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/archive`,
      { method: "POST" },
    );
  },
  setChatMarked(workspaceId, chatId, marked) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/mark`,
      { method: "POST", body: { marked } },
    );
  },
  workspaceGit(workspaceId) {
    return requestJson(`/api/v1/workspaces/${encodeURIComponent(workspaceId)}/git`);
  },
  workspaceRoutines(workspaceId) {
    return requestJson(routinesPath(workspaceId));
  },
  /** What the form of a new routine starts with. */
  newRoutineForm(workspaceId) {
    return requestJson(routinesPath(workspaceId, "new"));
  },
  routineForm(workspaceId, routineId) {
    return requestJson(routinesPath(workspaceId, routineId));
  },
  /** The `request_id` in `body` makes a repeat of the same request harmless. */
  createRoutine(workspaceId, body) {
    return requestJson(routinesPath(workspaceId), { method: "POST", body });
  },
  editRoutine(workspaceId, routineId, body) {
    return requestJson(routinesPath(workspaceId, routineId), { method: "PUT", body });
  },
  deleteRoutine(workspaceId, routineId) {
    return requestJson(routinesPath(workspaceId, routineId), { method: "DELETE" });
  },
  /** `requestId` makes a repeat of the same press a no-op on the server. */
  runRoutine(workspaceId, routineId, requestId) {
    const body = { request_id: requestId };
    return requestJson(routinesPath(workspaceId, routineId, "run"), { method: "POST", body });
  },
  /** `action` is `stop`, `pause`, or `resume`. */
  controlRoutine(workspaceId, routineId, action) {
    return requestJson(routinesPath(workspaceId, routineId, action), { method: "POST" });
  },
};

/** How long a liveness probe may wait for any message before the socket counts as dead. */
const PROBE_TIMEOUT_MS = 4000;
/** A connect attempt older than this is restarted when the page becomes visible again. */
const STALE_CONNECT_MS = 5000;
/** Close code the server sends when this device was revoked or logged out. */
const REVOKED_CLOSE_CODE = 4401;

export class RemoteSocket {
  constructor({ onEvent, onStatus, onRevoked }) {
    this.onEvent = onEvent;
    this.onStatus = onStatus;
    this.onRevoked = onRevoked;
    this.ws = null;
    this.closed = false;
    this.backoffMs = 1000;
    this.timer = null;
    this.probeTimer = null;
    this.connectStartedAt = 0;
  }

  connect() {
    this.closed = false;
    this.openSocket();
  }

  close() {
    this.closed = true;
    this.clearTimers();
    this.dropSocket();
    this.onStatus("offline");
  }

  send(cmd) {
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify(cmd));
      return true;
    }
    return false;
  }

  /**
   * Makes sure the socket is really alive, e.g. after the page was hidden. A suspended mobile
   * browser may never deliver the close event of a dead socket, so a closed or stuck socket is
   * replaced at once and an open one must answer a ping within PROBE_TIMEOUT_MS.
   */
  checkAlive() {
    if (this.closed) return;
    const ws = this.ws;
    if (!ws || ws.readyState === WebSocket.CLOSING || ws.readyState === WebSocket.CLOSED) {
      this.reconnectNow();
      return;
    }
    if (ws.readyState === WebSocket.CONNECTING) {
      if (Date.now() - this.connectStartedAt > STALE_CONNECT_MS) this.reconnectNow();
      return;
    }
    if (this.probeTimer) return;
    try {
      ws.send(JSON.stringify({ type: "ping" }));
    } catch {
      this.reconnectNow();
      return;
    }
    this.probeTimer = setTimeout(() => {
      this.probeTimer = null;
      if (this.ws === ws) this.reconnectNow();
    }, PROBE_TIMEOUT_MS);
  }

  /** Abandons the current socket (without waiting for its close event) and connects again. */
  reconnectNow() {
    if (this.closed) return;
    this.clearTimers();
    this.dropSocket();
    this.backoffMs = 1000;
    this.openSocket();
  }

  /** Stops reconnecting for good: the device must be paired again. */
  revoked() {
    this.closed = true;
    this.clearTimers();
    this.dropSocket();
    this.onRevoked?.();
  }

  clearTimers() {
    if (this.timer) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    if (this.probeTimer) {
      clearTimeout(this.probeTimer);
      this.probeTimer = null;
    }
  }

  dropSocket() {
    const ws = this.ws;
    this.ws = null;
    if (ws) {
      try {
        ws.close();
      } catch {
        // Already closed.
      }
    }
  }

  openSocket() {
    if (this.closed) return;
    const proto = window.location.protocol === "https:" ? "wss:" : "ws:";
    const url = `${proto}//${window.location.host}/api/v1/ws?chat_deltas=1`;
    this.onStatus("reconnecting");

    const ws = new WebSocket(url);
    this.ws = ws;
    this.connectStartedAt = Date.now();
    let opened = false;

    ws.addEventListener("open", () => {
      if (this.ws !== ws) return;
      opened = true;
      this.backoffMs = 1000;
      this.onStatus("online");
    });

    ws.addEventListener("message", (event) => {
      if (this.ws !== ws) return;
      // Any message proves the socket is alive.
      if (this.probeTimer) {
        clearTimeout(this.probeTimer);
        this.probeTimer = null;
      }
      try {
        const parsed = JSON.parse(event.data);
        this.onEvent(parsed);
      } catch {
        // Ignore malformed payloads.
      }
    });

    ws.addEventListener("close", (event) => {
      if (this.closed || this.ws !== ws) return;
      this.ws = null;
      this.clearTimers();
      if (event.code === REVOKED_CLOSE_CODE) {
        this.revoked();
        return;
      }
      this.onStatus("reconnecting");
      const delay = this.backoffMs;
      this.backoffMs = Math.min(this.backoffMs * 1.6, 10000);
      const retry = () => {
        // A visibility check may have connected again meanwhile.
        if (this.closed || this.ws) return;
        this.timer = setTimeout(() => this.openSocket(), delay);
      };
      if (opened) {
        retry();
        return;
      }
      // The browser hides why a handshake failed: ask the API whether this device still counts.
      api.me().then(retry, (err) => {
        if (err.status === 401) {
          if (!this.closed) this.revoked();
        } else {
          retry();
        }
      });
    });

    ws.addEventListener("error", () => {
      ws.close();
    });
  }
}
