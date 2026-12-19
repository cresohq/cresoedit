// Provider, profile, model, and thinking level for new chats: what this device remembers per
// workspace and how the New Chat sheet picks its starting values. A remembered value that no
// longer exists falls back to the desktop's preferred one, then to the provider default.

const STORAGE_PREFIX = "creso_remote_new_chat:";

/** Remembered choice for `workspaceId`: `{ provider, byProvider: { [provider]: {...} } }`. */
export function loadChoice(workspaceId) {
  try {
    const saved = JSON.parse(localStorage.getItem(STORAGE_PREFIX + workspaceId) || "null");
    return saved && typeof saved === "object" ? saved : {};
  } catch {
    return {};
  }
}

/** Remembers `provider` as the last one and merges `picked` into what it remembers for it. */
export function saveChoice(workspaceId, provider, picked) {
  const saved = loadChoice(workspaceId);
  const byProvider = { ...(saved.byProvider || {}) };
  byProvider[provider] = { ...(byProvider[provider] || {}), ...picked };
  try {
    localStorage.setItem(STORAGE_PREFIX + workspaceId, JSON.stringify({ provider, byProvider }));
  } catch {
    // Private mode or full storage: the sheet keeps working without remembering.
  }
}

/** The remembered provider when it is still installed, else the first installed one. */
export function pickProvider(installed, saved) {
  const known = installed.find((p) => p.provider === saved.provider);
  return (known || installed[0])?.provider || "";
}

/** Select value of the profile: the remembered one when it still exists, else the first. */
export function pickProfile(profiles, remembered) {
  const wanted = remembered?.profile_id ?? null;
  const known = profiles.find((p) => (p.id ?? null) === wanted);
  return (known || profiles[0])?.id || "";
}

/**
 * Select value of the model (`""` = provider default). `models` is `null` while the list is not
 * known: then only an explicit "provider default" is taken from what was remembered.
 */
export function pickModel(models, remembered, preferred) {
  const listed = (id) => models?.some((m) => m.id === id);
  if (remembered && "model_id" in remembered) {
    if (remembered.model_id === null) return "";
    if (listed(remembered.model_id)) return remembered.model_id;
  }
  if (preferred && (models === null || listed(preferred))) return preferred;
  return "";
}

/** Thinking levels offered for `modelId` (`""` = the provider's default model). */
export function thinkingLevels(catalog, modelId) {
  if (!catalog) return [];
  const model = modelId ? catalog.models.find((m) => m.id === modelId) : null;
  return model ? model.thinking : catalog.default_thinking || [];
}

/** Index of `thinking` in `levels`: same option and value, else the same value; `-1` if absent. */
export function findThinking(levels, thinking) {
  if (!thinking) return -1;
  const exact = levels.findIndex((l) => l.option === thinking.option && l.value === thinking.value);
  return exact >= 0 ? exact : levels.findIndex((l) => l.value === thinking.value);
}

/** Index of the level to preselect (`-1` = "Default"): remembered, else the preferred one. */
export function pickThinking(levels, remembered, preferred) {
  if (remembered && "thinking" in remembered) {
    if (remembered.thinking === null) return -1;
    const known = findThinking(levels, remembered.thinking);
    if (known >= 0) return known;
  }
  return findThinking(levels, preferred);
}

/** Same rule as the desktop's `ConfigOption::is_thought_option`. */
export function isThoughtOption(opt) {
  const category = opt.category || "";
  return (
    ["thought_level", "thinking", "reasoning"].includes(category) ||
    ["reasoning_effort", "thought_level", "thinking", "effort"].includes(opt.id)
  );
}

/** Same rule as the desktop's `ConfigOption::is_model_option`. */
export function isModelOption(opt) {
  return opt.id === "model" || opt.category === "model";
}

/** The host's single permission control of Claude chats, not an option the agent reported. */
export function isPermissionOption(opt) {
  return opt.id === "creso_permission";
}

/** Whether a chat reported its own options: more than thinking levels and the permission control. */
export function reportsOptions(options, models) {
  return (
    options.some((opt) => !isThoughtOption(opt) && !isPermissionOption(opt)) ||
    (models?.length ?? 0) > 0
  );
}
