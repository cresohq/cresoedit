// The relay of Smart Connect. It passes encrypted datagrams between a computer and the devices that computer let in.
// README.md explains how to deploy it and take it down. `/ping`, with which iroh finds its relay, is the file
// `public/ping`: files cost no request of the account.

import { toHex } from "./bytes.js";
import { PROTOCOL } from "./protocol.js";
import { readTicket } from "./ticket.js";

export { Relay } from "./relay.js";

const nowSecs = () => Math.floor(Date.now() / 1000);
const answer = (status) => new Response(null, { status, headers: { "Cache-Control": "no-store" } });

export default {
  async fetch(request, env) {
    // The switch for an emergency: everybody is refused, and nothing reaches an object.
    if (env.CLOSED === "yes") return answer(410);
    const { pathname } = new URL(request.url);
    if (request.method !== "GET" || pathname !== "/relay") return answer(404);
    if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") return answer(426);
    const offered = (request.headers.get("Sec-WebSocket-Protocol") ?? "").split(",").map((name) => name.trim());
    if (!offered.includes(PROTOCOL)) return answer(426);
    const bearer = /^Bearer (\S{1,256})$/.exec(request.headers.get("Authorization") ?? "");
    const ticket = bearer && (await readTicket(bearer[1], nowSecs()));
    if (!ticket) return answer(401);
    const sender = request.headers.get("CF-Connecting-IP") ?? "unknown";
    if (env.PER_SENDER && !(await env.PER_SENDER.limit({ key: sender })).success) return answer(429);
    // Each computer has an object of its own, with its devices. Nobody else is in it or uses up its limits.
    return env.RELAY.get(env.RELAY.idFromName(toHex(ticket.host))).fetch(request);
  },
};
