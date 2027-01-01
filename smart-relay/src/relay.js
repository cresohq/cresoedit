// The one object all connections meet in. It may sleep between two messages: what it knows about a connection is
// attached to its WebSocket, and only the traffic of the day is stored.

import { DurableObject } from "cloudflare:workers";

import { isSame } from "./bytes.js";
import { Budget, Pace, belongTogether } from "./limits.js";
import {
  MOST_FRAME_BYTES,
  PROTOCOL,
  STATUS_REPLACED,
  STATUS_TOO_FAST,
  canonicalUrl,
  challengeFrame,
  confirmsFrame,
  deniesFrame,
  forwardFrame,
  goneFrame,
  readAuth,
  readFrame,
  statusFrame,
} from "./protocol.js";
import { readSettings } from "./settings.js";
import { readTicket } from "./ticket.js";

const MOST_CONNECTIONS = 24;
/** A connection that has not said who it is by then makes room for others. */
const HANDSHAKE_SECS = 10;
const nowSecs = () => Math.floor(Date.now() / 1000);

export class Relay extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.budget = new Budget(ctx.storage.kv);
    this.paces = new WeakMap();
  }

  async fetch(request) {
    const now = nowSecs();
    const settings = readSettings(this.env, now);
    if (!settings) return new Response(null, { status: 410 });
    this.dropStale(now);
    if (!this.budget.has(now)) return new Response(null, { status: 429, headers: { "Retry-After": "3600" } });
    if (this.ctx.getWebSockets().length >= MOST_CONNECTIONS) return new Response(null, { status: 503 });
    // The Worker checked it. This is where its content is needed.
    const ticket = await readTicket(request.headers.get("Authorization").slice(7), settings.hosts, now);
    if (!ticket) return new Response(null, { status: 401 });

    const [client, server] = Object.values(new WebSocketPair());
    const challenge = crypto.getRandomValues(new Uint8Array(16));
    this.ctx.acceptWebSocket(server);
    server.serializeAttachment({
      challenge,
      url: canonicalUrl(request.url),
      since: now,
      host: ticket.host,
      device: ticket.device,
      expires: Math.min(ticket.expires, settings.expires),
    });
    // Ends everything when the week is over, also connections that never pause.
    if ((await this.ctx.storage.getAlarm()) === null) await this.ctx.storage.setAlarm(settings.expires * 1000);
    server.send(challengeFrame(challenge));
    return new Response(null, { status: 101, webSocket: client, headers: { "Sec-WebSocket-Protocol": PROTOCOL } });
  }

  async webSocketMessage(socket, message) {
    const now = nowSecs();
    const about = socket.deserializeAttachment();
    if (typeof message === "string" || message.byteLength > MOST_FRAME_BYTES || message.byteLength === 0) {
      return this.end(socket, 1008);
    }
    if (!readSettings(this.env, now)) return this.end(socket, 1001);
    const bytes = new Uint8Array(message);
    if (!about.id) return this.shakeHands(socket, about, bytes, now);
    const said = readFrame(bytes);
    if (!said) return this.end(socket, 1008);
    // An invitation ends, a connection made with it goes on for its pairing and a little more.
    if (about.expires + (about.device ? 0 : 300) <= now) return this.end(socket, 1008);
    if (!this.budget.take(bytes.length, now)) return this.endAll(1013);
    if (said.pong) return socket.send(said.pong);
    if (!said.to) return undefined;
    const pace = this.paces.get(socket) ?? new Pace(Date.now());
    this.paces.set(socket, pace);
    if (!pace.take(bytes.length, Date.now())) {
      // QUIC sends lost datagrams again, slower.
      if (pace.tell()) socket.send(statusFrame(STATUS_TOO_FAST));
      return undefined;
    }
    const other = this.find(said.to);
    // A device reaches its computer only, and a computer only its devices.
    if (!other || !belongTogether(other.about, about)) return undefined;
    return send(other.socket, forwardFrame(bytes, about.id));
  }

  async shakeHands(socket, about, bytes, now) {
    const id = await readAuth(bytes, about.challenge, about.url);
    if (!id || (about.device && !isSame(id, about.device)) || about.expires <= now) {
      send(socket, deniesFrame("This device has no access to the relay."));
      return this.end(socket, 1008);
    }
    const before = this.find(id);
    if (before) {
      send(before.socket, statusFrame(STATUS_REPLACED));
      this.end(before.socket, 1000);
    }
    // An invitation says nothing about who it is. Only its own ticket makes a computer one.
    socket.serializeAttachment({ id, host: about.host, device: about.device, expires: about.expires });
    return send(socket, confirmsFrame());
  }

  webSocketClose(socket) {
    this.left(socket);
  }

  webSocketError(socket) {
    this.left(socket);
  }

  left(socket) {
    const about = socket.deserializeAttachment();
    this.budget.save();
    if (!about?.id) return;
    const same = this.find(about.id, socket);
    if (same) return;
    for (const other of this.ctx.getWebSockets()) {
      const them = other.deserializeAttachment();
      if (other !== socket && them?.id && belongTogether(them, about)) send(other, goneFrame(about.id));
    }
  }

  async alarm() {
    this.endAll(1001);
    await this.ctx.storage.deleteAll();
  }

  find(id, except) {
    for (const socket of this.ctx.getWebSockets()) {
      if (socket === except || socket.readyState !== WebSocket.OPEN) continue;
      const about = socket.deserializeAttachment();
      if (about?.id && isSame(about.id, id)) return { socket, about };
    }
    return null;
  }

  dropStale(now) {
    for (const socket of this.ctx.getWebSockets()) {
      const about = socket.deserializeAttachment();
      if (!about?.id && (about?.since ?? 0) + HANDSHAKE_SECS < now) this.end(socket, 1008);
    }
  }

  endAll(code) {
    for (const socket of this.ctx.getWebSockets()) this.end(socket, code);
  }

  end(socket, code) {
    try {
      socket.close(code);
    } catch {
      // It closed by itself meanwhile.
    }
  }
}


function send(socket, bytes) {
  try {
    socket.send(bytes);
  } catch {
    // It closed by itself meanwhile, which `webSocketClose` handles.
  }
}
