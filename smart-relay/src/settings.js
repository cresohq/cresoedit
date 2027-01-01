// What `deploy.js` sets. Anything missing or wrong closes the relay.

import { fromHex } from "./bytes.js";

/** No relay runs longer than this after it was deployed. */
export const LONGEST_RUN_SECS = 7 * 24 * 60 * 60;

/** Returns `{ hosts, expires }`, or `null` when the relay is closed. */
export function readSettings(env, now) {
  const deployed = Number(env.DEPLOYED_AT);
  const expires = Number(env.EXPIRES_AT);
  if (!Number.isSafeInteger(deployed) || !Number.isSafeInteger(expires)) return null;
  if (deployed <= 0 || expires > deployed + LONGEST_RUN_SECS || now >= expires) return null;
  const names = String(env.HOSTS ?? "").split(",").map((name) => name.trim()).filter(Boolean);
  const hosts = names.map(fromHex);
  if (hosts.length === 0 || hosts.length > 8 || hosts.some((host) => host?.length !== 32)) return null;
  return { hosts, expires };
}
