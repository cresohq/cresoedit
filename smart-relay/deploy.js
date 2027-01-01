// Deploys the relay for a limited time. Only the maintainer runs it (README.md).
//
//   npm run deploy -- <days, 1 to 7> <ID of a computer> [<ID of another one> ...]

import { spawnSync } from "node:child_process";

import { readSettings } from "./src/settings.js";

const [days, ...hosts] = process.argv.slice(2);
const now = Math.floor(Date.now() / 1000);
const env = { HOSTS: hosts.join(","), DEPLOYED_AT: String(now), EXPIRES_AT: String(now + Number(days) * 86_400) };
if (!readSettings(env, now)) {
  console.error("Usage: npm run deploy -- <days, 1 to 7> <ID of a computer> [<ID of another one> ...]");
  process.exit(2);
}
const set = Object.entries(env).flatMap(([name, value]) => ["--var", `${name}:${value}`]);
const { status } = spawnSync("npx", ["wrangler", "deploy", ...set], { stdio: "inherit", shell: process.platform === "win32" });
if (status === 0) console.log(`The relay ends by itself at ${new Date(Number(env.EXPIRES_AT) * 1000).toISOString()}.`);
process.exit(status ?? 1);
