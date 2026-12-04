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
    throw err;
  }
  return data;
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
  workspaces() {
    return requestJson("/api/v1/workspaces");
  },
  workspaceChats(workspaceId) {
    return requestJson(`/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats`);
  },
  chatDetail(workspaceId, chatId) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}`,
    );
  },
  createChat(workspaceId, payload) {
    return requestJson(`/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats`, {
      method: "POST",
      body: payload,
    });
  },
  sendPrompt(workspaceId, chatId, prompt) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/prompt`,
      { method: "POST", body: { prompt } },
    );
  },
  sendQueuedPromptNow(workspaceId, chatId, promptId) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/queue/${encodeURIComponent(promptId)}/send`,
      { method: "POST" },
    );
  },
  editQueuedPrompt(workspaceId, chatId, promptId, originalText, text) {
    return requestJson(
      `/api/v1/workspaces/${encodeURIComponent(workspaceId)}/chats/${encodeURIComponent(chatId)}/queue/${encodeURIComponent(promptId)}`,
      { method: "PATCH", body: { original_text: originalText, text } },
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
  workspaceGit(workspaceId) {
    return requestJson(`/api/v1/workspaces/${encodeURIComponent(workspaceId)}/git`);
  },
};

export class RemoteSocket {
  constructor({ onEvent, onStatus }) {
    this.onEvent = onEvent;
    this.onStatus = onStatus;
    this.ws = null;
    this.closed = false;
    this.backoffMs = 1000;
    this.timer = null;
  }

  connect() {
    this.closed = false;
    this.openSocket();
  }

  close() {
    this.closed = true;
    if (this.timer) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    if (this.ws) {
      this.ws.close();
      this.ws = null;
    }
    this.onStatus("offline");
  }

  send(cmd) {
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify(cmd));
      return true;
    }
    return false;
  }

  openSocket() {
    if (this.closed) return;
    const proto = window.location.protocol === "https:" ? "wss:" : "ws:";
    const url = `${proto}//${window.location.host}/api/v1/ws`;
    this.onStatus("reconnecting");

    const ws = new WebSocket(url);
    this.ws = ws;

    ws.addEventListener("open", () => {
      this.backoffMs = 1000;
      this.onStatus("online");
    });

    ws.addEventListener("message", (event) => {
      try {
        const parsed = JSON.parse(event.data);
        this.onEvent(parsed);
      } catch {
        // Ignore malformed payloads.
      }
    });

    ws.addEventListener("close", () => {
      if (this.closed) return;
      this.onStatus("reconnecting");
      const delay = this.backoffMs;
      this.backoffMs = Math.min(this.backoffMs * 1.6, 10000);
      this.timer = setTimeout(() => this.openSocket(), delay);
    });

    ws.addEventListener("error", () => {
      ws.close();
    });
  }
}
