// Browser privacy settings can block even access to the localStorage object.
export function readPreference(key) {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

export function savePreference(key, value) {
  try {
    localStorage.setItem(key, value);
  } catch {
    // The current page keeps its own state when persistence is unavailable.
  }
}
