// Where a computer and its devices meet: one object for each computer. It may sleep between two messages: what it knows about a connection is
// attached to its WebSocket, and only the traffic of the day is stored.

import { DurableObject } from "cloudflare:workers";

import { isSame } from "./bytes.js";
import { Budget, Pace, belongTogether, fitsIn, isBetter, isOver, isSilent, nameOf } from "./limits.js";
import {
  MOST_FRAME_BYTES,
  PROTOCOL,
  STATUS_HEALTHY,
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
import { readTicket } from "./ticket.js";

/** A connection that has not said who it is by then makes room for others. */
const HANDSHAKE_SECS = 10;
/** How exactly it is known when a connection said something last. */
const SEEN_EVERY_SECS = 10;
const nowSecs = () => Math.floor(Date.now() / 1000);

export class Relay extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.budget = new Budget(ctx.storage);
    this.paces = new WeakMap();
  }

  async fetch(request) {
    const now = nowSecs();
    this.dropStale(now);
    // The Worker checked it. This is where its content is needed.
    const ticket = await readTicket(request.headers.get("Authorization").slice(7), now);
    if (!ticket) return new Response(null, { status: 401 });
    if (!this.budget.has(now, nameOf(ticket))) return new Response(null, { status: 429, headers: { "Retry-After": "3600" } });
    if (!fitsIn(ticket, this.open())) this.dropSilent(now);
    if (!fitsIn(ticket, this.open())) return new Response(null, { status: 503 });

    const [client, server] = Object.values(new WebSocketPair());
    const challenge = crypto.getRandomValues(new Uint8Array(16));
    this.ctx.acceptWebSocket(server);
    server.serializeAttachment({
      challenge,
      url: canonicalUrl(request.url),
      seen: now,
      host: ticket.host,
      device: ticket.device,
      expires: ticket.expires,
    });
    server.send(challengeFrame(challenge));
    return new Response(null, { status: 101, webSocket: client, headers: { "Sec-WebSocket-Protocol": PROTOCOL } });
  }

  async webSocketMessage(socket, message) {
    const now = nowSecs();
    const about = socket.deserializeAttachment();
    if (typeof message === "string" || message.byteLength > MOST_FRAME_BYTES || message.byteLength === 0) {
      return this.end(socket, 1008);
    }
    const bytes = new Uint8Array(message);
    if (!about.id) return this.shakeHands(socket, about, bytes, now);
    if (about.seen + SEEN_EVERY_SECS <= now) socket.serializeAttachment({ ...about, seen: now });
    const said = readFrame(bytes);
    if (!said) return this.end(socket, 1008);
    if (isOver(about, now)) return this.end(socket, 1008);
    const name = nameOf(about);
    if (!this.budget.take(bytes.length, now, name)) return this.budget.has(now) ? this.end(socket, 1013) : this.endAll(1013);
    const pace = this.paces.get(socket) ?? new Pace(Date.now());
    this.paces.set(socket, pace);
    if (!pace.take(bytes.length, Date.now())) {
      // QUIC sends lost datagrams again, slower.
      if (pace.tell()) socket.send(statusFrame(STATUS_TOO_FAST));
      return undefined;
    }
    if (said.pong) return send(socket, said.pong);
    if (!said.to) return undefined;
    const other = this.find(said.to, now);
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
    // The one before stays and waits, as in the relay of iroh. Its client would come back at once when it is ended, and
    // two with the same key, as after a copy of the state folder, would throw each other out for ever.
    const before = this.find(id, now);
    if (before) send(before.socket, statusFrame(STATUS_REPLACED));
    const order = 1 + Math.max(0, ...this.allOf(id).map((same) => same.about.order));
    // An invitation says nothing about who it is. Only its own ticket makes a computer one.
    socket.serializeAttachment({ id, host: about.host, device: about.device, expires: about.expires, seen: now, order });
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
    const next = this.find(about.id, nowSecs(), socket);
    if (next) {
      if (next.about.order < about.order) send(next.socket, statusFrame(STATUS_HEALTHY));
      return;
    }
    for (const other of this.ctx.getWebSockets()) {
      const them = other.deserializeAttachment();
      if (other !== socket && them?.id && belongTogether(them, about)) send(other, goneFrame(about.id));
    }
  }

  /** The day is over, so its traffic does not count any more. Nothing stays of a computer that is gone. */
  async alarm() {
    await this.ctx.storage.deleteAll();
  }

  /** The connections that proved this ID. */
  allOf(id, except) {
    const sockets = this.ctx.getWebSockets().filter((socket) => socket !== except && socket.readyState === WebSocket.OPEN);
    const all = sockets.map((socket) => ({ socket, about: socket.deserializeAttachment() }));
    return all.filter(({ about }) => about?.id && isSame(about.id, id));
  }

  /** The one of them that gets what is sent to this ID. */
  find(id, now, except) {
    const better = (best, one) => (best && !isBetter(one.about, best.about, now) ? best : one);
    return this.allOf(id, except).reduce(better, null);
  }

  /** What is known about each connection that is not ending. */
  open() {
    const sockets = this.ctx.getWebSockets().filter((socket) => socket.readyState === WebSocket.OPEN);
    return sockets.map((socket) => socket.deserializeAttachment());
  }

  dropStale(now) {
    for (const socket of this.ctx.getWebSockets()) {
      const about = socket.deserializeAttachment();
      const isLate = !about?.id && (about?.seen ?? 0) + HANDSHAKE_SECS < now;
      if (isLate || isOver(about, now)) this.end(socket, 1008);
    }
  }

  /** Makes room. Who is still there only comes back later. */
  dropSilent(now) {
    for (const socket of this.ctx.getWebSockets()) {
      if (isSilent(socket.deserializeAttachment(), now)) this.end(socket, 1001);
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
