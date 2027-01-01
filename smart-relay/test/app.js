// Starts the relay on this computer in the real runtime of Cloudflare Workers, and lets CresoEdit talk through it and
// nothing else: `npm run test:app`. Nothing leaves this computer.

import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const folder = mkdtempSync(join(tmpdir(), "creso-relay-"));
const stop = join(folder, "stop");

// The computer's key. The relay has never heard of it.
const key = randomBytes(32);

const port = await new Promise((found, failed) => {
  const server = createServer().on("error", failed);
  server.listen(0, "127.0.0.1", () => {
    const { port } = server.address();
    server.close(() => found(port));
  });
});
// Otherwise the relay believes it has the address of `wrangler.toml`, which the clients sign.
const here = ["--local-upstream", `127.0.0.1:${port}`, "--upstream-protocol", "http"];
const args = ["wrangler", "dev", ...here, "--ip", "127.0.0.1", "--port", String(port), "--persist-to", join(folder, "state")];
const relay = spawn("npx", args, {
  // A group of its own, so that the runtime below it ends as well.
  detached: true,
  stdio: ["ignore", "pipe", "pipe"],
  env: { ...process.env, WRANGLER_SEND_METRICS: "false" },
});
let said = "";
for (const from of [relay.stdout, relay.stderr]) from.on("data", (text) => (said += text));
const ended = new Promise((end) => relay.on("exit", end));
let running = true;
const endRelay = async () => {
  if (!running) return;
  running = false;
  process.kill(-relay.pid, "SIGTERM");
  await ended;
};

let status = 1;
try {
  const url = `http://127.0.0.1:${port}`;
  const until = Date.now() + 60_000;
  while (!(await fetch(`${url}/ping`).then((answer) => answer.ok, () => false))) {
    if (Date.now() > until || relay.exitCode !== null) throw new Error(`The relay does not start:\n${said}`);
    await sleep(200);
  }
  const test = spawn("cargo", ["test", "--locked", "-p", "creso-smart", "--test", "relay", "--", "--ignored"], {
    cwd: join(import.meta.dirname, "../.."),
    stdio: "inherit",
    env: { ...process.env, CRESO_TEST_RELAY: url, CRESO_TEST_KEY: key.toString("hex"), CRESO_TEST_STOP: stop },
  });
  const done = new Promise((end) => test.on("exit", end));
  let over = false;
  done.then(() => (over = true));
  while (!over) {
    if (existsSync(stop)) await endRelay();
    await Promise.race([done, sleep(100)]);
  }
  status = (await done) ?? 1;
} finally {
  await endRelay();
  rmSync(folder, { recursive: true, force: true });
}
process.exit(status);
