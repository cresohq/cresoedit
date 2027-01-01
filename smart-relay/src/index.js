// A private relay for a one-week test of Smart Connect. It passes encrypted datagrams between a computer and the
// devices that computer let in. README.md explains how to deploy it and take it down.

import { PROTOCOL } from "./protocol.js";
import { readSettings } from "./settings.js";
import { readTicket } from "./ticket.js";

export { Relay } from "./relay.js";

const nowSecs = () => Math.floor(Date.now() / 1000);
const answer = (status) => new Response(null, { status, headers: { "Cache-Control": "no-store" } });

export default {
  async fetch(request, env) {
    const settings = readSettings(env, nowSecs());
    if (!settings) return answer(410);
    const { pathname } = new URL(request.url);
    // iroh finds its relay with this one.
    if (request.method === "GET" && pathname === "/ping") return answer(200);
    if (request.method !== "GET" || pathname !== "/relay") return answer(404);
    if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") return answer(426);
    const offered = (request.headers.get("Sec-WebSocket-Protocol") ?? "").split(",").map((name) => name.trim());
    if (!offered.includes(PROTOCOL)) return answer(426);
    // Strangers end here and never reach the one object that does the work.
    const bearer = /^Bearer (\S{1,256})$/.exec(request.headers.get("Authorization") ?? "");
    const ticket = bearer && (await readTicket(bearer[1], settings.hosts, nowSecs()));
    if (!ticket) return answer(401);
    return env.RELAY.get(env.RELAY.idFromName("relay")).fetch(request);
  },
};
