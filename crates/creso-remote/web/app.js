import { api, RemoteSocket } from "/api.js";
import { createNotice } from "/notice.js";
import { readPreference, savePreference } from "/preferences.js";
import { buildBackgroundBadge, fillBackgroundSlot, runStatus } from "/background.js";
import {
  isModelOption,
  isThoughtOption,
  loadChoice,
  pickModel,
  pickProfile,
  pickProvider,
  pickThinking,
  reportsOptions,
  saveChoice,
  thinkingLevels,
} from "/chat_choice.js";
import { LiveChat } from "/chat_live.js";
import { autoScrollAfterScroll, jumpButtonHidden, pinToBottom } from "/chat_scroll.js";
import { fillSwitchSlot } from "/chat_switch.js";
import {
  THEME_MODE_KEY,
  THEME_VARIABLES,
  parseThemeMode,
  refreshChosenTheme,
  resolveAppearance,
} from "/host_theme.js";
import { renderMarkdown } from "/markdown.js";
import {
  groupToolCalls,
  splitToolCalls,
  subagentActivity,
  subagentHeading,
  subagentStatus,
} from "/subagents.js";
import { renderPilotTab } from "/pilot.js";
import { openRoutineSheet, routineProblem } from "/routine_sheet.js";
import { renderRoutinesTab } from "/routines.js";
import { runRestore } from "/restore.js";
import { buildThemePicker } from "/theme_picker.js";
import { messageAuthor } from "/message_author.js";
import { MESSAGE_TIMES_KEY, formatMessageTime, messageTimesEnabled } from "/message_time.js";
import { attachPlanToolbar } from "/schedule.js";
import { archiveNeedsConfirm, deferWhileSwiping, swipeableChat } from "/swipe_archive.js";
import {
  isLikelyRepeat,
  isRefillOfSent,
  isUnanswered,
  newRequestId,
  sendWithRetry,
} from "/send_guard.js";
import { fillUsageLine, openUsageSheet } from "/usage.js";
import { appendContextChips, attachImagePicker, imagesPayload, sendBlockedReason } from "/images.js";

const systemColorQuery = window.matchMedia("(prefers-color-scheme: light)");
const desktopLayoutQuery = window.matchMedia("(min-width: 900px)");

function isDesktopLayout() {
  return desktopLayoutQuery.matches;
}

const state = {
  authed: false,
  me: null,
  connStatus: "offline",
  workspaces: [],
  selectedWorkspaceId: null,
  activeTab: "chats", // "chats" | "archive" | "git" | "pilot" | "routines"
  chatsByWs: new Map(), // wsId -> { active, archived, providers }
  gitByWs: new Map(), // wsId -> GitOverviewDto
  pilotByWs: new Map(), // wsId -> PilotStatusDto
  pilotOpenedFor: null, // wsId whose Pilot screen already asked for a fresh queue
  routinesByWs: new Map(), // wsId -> RoutineDto[] (absent while Routines are off)
  gitRefreshing: false,
  openChat: null, // { workspaceId, chatId, detail }
  draftByChat: new Map(),
  lastSentByChat: new Map(), // chatId -> { text, at } of the last message sent from the composer
  expandedDetails: new Set(),
  chatAutoScroll: true,
  lastChatScrollTop: 0,
  pairError: null,
  pairingBusy: false,
  themeMode: parseThemeMode(readPreference(THEME_MODE_KEY)),
  hostTheme: loadStoredTheme("creso_remote_host_theme"), // the desktop's theme, cached
  chosenTheme: loadStoredTheme("creso_remote_chosen_theme"), // theme picked under Choose
  themeList: null, // every desktop theme, fetched when Choose is opened
  themeListLoading: false,
  alertsEnabled: readPreference("creso_remote_alerts") === "1",
  messageTimes: messageTimesEnabled(readPreference(MESSAGE_TIMES_KEY)),
  resyncSeq: 0, // bumped per reconnect resync; older resyncs drop their results
  openChatRevision: 0, // bumped per live update of the open chat
};

const queueRenderKeys = new WeakMap();

const appRoot = document.getElementById("app");
const notice = createNotice();
const toastRoot = document.getElementById("toast-root");
const sheetRoot = document.getElementById("sheet-root");
const socket = new RemoteSocket({
  onEvent: handleServerEvent,
  onRevoked: handleUnauthorized,
  onStatus: (status) => {
    state.connStatus = status;
    updateConnDot();
  },
});
const liveChat = new LiveChat((command) => socket.send(command));

applyEffectiveTheme();
systemColorQuery.addEventListener("change", () => {
  applyEffectiveTheme();
});
desktopLayoutQuery.addEventListener("change", () => {
  render();
});
// A suspended mobile browser may never report that the socket died: check it on return.
document.addEventListener("visibilitychange", checkConnectionOnReturn);
window.addEventListener("pageshow", checkConnectionOnReturn);
window.addEventListener("online", checkConnectionOnReturn);
registerServiceWorker();
bootstrap();

async function bootstrap() {
  const params = new URLSearchParams(window.location.search);
  const pairCode = params.get("pair");

  if (pairCode) {
    window.history.replaceState({}, "", "/");
    state.pairingBusy = true;
    render();
    try {
      await api.pair(pairCode, defaultDeviceLabel());
      state.pairingBusy = false;
      await enterAuthenticatedApp();
      showToast("Paired with CresoEdit", "turn_completed");
      return;
    } catch (err) {
      state.pairingBusy = false;
      state.pairError = err.message;
    }
  }

  try {
    await enterAuthenticatedApp();
  } catch {
    state.authed = false;
    render();
  }
}

async function enterAuthenticatedApp() {
  state.me = await api.me();
  setHostTheme(state.me.host_theme);
  state.authed = true;
  state.pairError = null;
  const wsRes = await api.workspaces();
  state.workspaces = wsRes.workspaces || [];
  ensureValidWorkspaceSelection();
  socket.connect();
  if (state.selectedWorkspaceId) {
    await loadWorkspaceData(state.selectedWorkspaceId);
  }
  render();
}

function ensureValidWorkspaceSelection() {
  if (
    state.selectedWorkspaceId &&
    state.workspaces.some((w) => w.id === state.selectedWorkspaceId)
  ) {
    return;
  }
  state.selectedWorkspaceId = state.workspaces[0]?.id || null;
}

async function loadWorkspaceData(wsId) {
  if (!wsId) return;
  try {
    const [chatsRes, gitRes, routinesRes] = await Promise.all([
      api.workspaceChats(wsId),
      api.workspaceGit(wsId).catch(() => null),
      // 404 means Routines are off on the desktop (no tab); other errors keep what is shown.
      api.workspaceRoutines(wsId).catch((err) => (err.status === 404 ? { routines: null } : null)),
    ]);
    state.chatsByWs.set(wsId, {
      active: chatsRes.active || [],
      archived: chatsRes.archived || [],
      providers: chatsRes.providers || [],
    });
    if (gitRes) {
      state.gitByWs.set(wsId, gitRes);
    }
    if (chatsRes.pilot) {
      state.pilotByWs.set(wsId, chatsRes.pilot);
    } else {
      // Creso Pilot is off, or no editor is open that could run it.
      state.pilotByWs.delete(wsId);
    }
    if (routinesRes) setRoutines(wsId, routinesRes.routines);
  } catch (err) {
    if (err.status === 401) {
      handleUnauthorized();
    }
  }
}

async function openChatView(workspaceId, chatId) {
  try {
    const { detail, base } = await api.chatDetail(workspaceId, chatId);
    // Opened from a message of another project: its lists may not be loaded yet.
    if (state.selectedWorkspaceId !== workspaceId) {
      loadWorkspaceData(workspaceId).then(renderHomePreservingScroll);
    }
    state.selectedWorkspaceId = workspaceId;
    state.openChat = { workspaceId, chatId, detail };
    liveChat.follow(workspaceId, chatId, detail, base);
    state.chatAutoScroll = true;
    state.lastChatScrollTop = 0;
    state.expandedDetails.clear();
    if (isDesktopLayout() && document.getElementById("desktop-main")) {
      renderHomePreservingScroll();
      fillDesktopMain(document.getElementById("desktop-main"));
    } else {
      render();
    }
    scrollChatToBottom(true);
  } catch (err) {
    if (err.status === 401) {
      handleUnauthorized();
    } else {
      showToast(err.message, "error");
    }
  }
}

function handleUnauthorized() {
  socket.close();
  state.authed = false;
  state.openChat = null;
  state.pairError =
    "Session revoked or expired. Pair this device again from CresoEdit Settings → Remote.";
  render();
}

function checkConnectionOnReturn() {
  if (state.authed && document.visibilityState === "visible") {
    socket.checkAlive();
  }
}

/**
 * Reloads everything the client shows after the server's `resync` event (sent on every connect
 * and when this client fell behind), so updates missed while disconnected are not lost.
 */
async function resyncAfterReconnect() {
  const seq = ++state.resyncSeq;
  const open = state.openChat;
  const chatRevision = state.openChatRevision;
  const [me, loaded] = await Promise.all([
    api.me().catch(() => null),
    open ? api.chatDetail(open.workspaceId, open.chatId).catch(() => null) : null,
    loadWorkspaceData(state.selectedWorkspaceId),
  ]);
  if (seq !== state.resyncSeq || !state.authed) return;
  const approvalsChanged = Boolean(me) && me.allow_approvals !== state.me?.allow_approvals;
  if (me) state.me = me;
  if (me) setHostTheme(me.host_theme);
  if (me && composerPlan) composerPlan.sync();

  const current = state.openChat;
  const sameChat =
    current && open && current.workspaceId === open.workspaceId && current.chatId === open.chatId;
  // A live `chat_updated` that arrived during the request is newer than this snapshot.
  const unchanged = sameChat && state.openChatRevision === chatRevision;
  const detail = loaded?.detail;
  if (unchanged) liveChat.follow(open.workspaceId, open.chatId, detail, loaded?.base);
  const freshDetail =
    detail &&
    unchanged &&
    JSON.stringify(detail) !== JSON.stringify(current.detail);
  if (freshDetail) current.detail = detail;
  // Re-render only on a real change, so the scroll position stays put otherwise.
  if (current && (freshDetail || approvalsChanged)) {
    renderChatTimelineOnly();
  }
  renderHomePreservingScroll();
}

function handleServerEvent(ev) {
  if (!ev || !ev.type) return;

  switch (ev.type) {
    case "resync": {
      state.pilotOpenedFor = null;
      liveChat.supported = Boolean(ev.chat_deltas);
      state.workspaces = ev.workspaces || [];
      ensureValidWorkspaceSelection();
      resyncAfterReconnect();
      break;
    }
    case "workspaces_updated": {
      const prevSelected = state.selectedWorkspaceId;
      state.workspaces = ev.workspaces || [];
      ensureValidWorkspaceSelection();
      // On mobile, never disturb an open chat view on workspace badge updates.
      if (!isDesktopLayout() && state.openChat) return;
      if (state.selectedWorkspaceId && state.selectedWorkspaceId !== prevSelected) {
        loadWorkspaceData(state.selectedWorkspaceId).then(() => renderHomePreservingScroll());
      } else {
        renderHomePreservingScroll();
      }
      break;
    }
    case "workspace_chats_changed": {
      const prev = state.chatsByWs.get(ev.workspace_id) || { providers: [] };
      const prevActiveIds = new Set((prev.active || []).map((c) => c.chat_id));
      state.chatsByWs.set(ev.workspace_id, {
        ...prev,
        active: ev.active || [],
        archived: ev.archived || prev.archived || [], // absent: unchanged
        providers: ev.providers || prev.providers || [],
      });
      if (state.pendingOpenNewChatWs === ev.workspace_id) {
        const added = (ev.active || []).find((c) => !prevActiveIds.has(c.chat_id));
        if (added) {
          state.pendingOpenNewChatWs = null;
          openChatView(ev.workspace_id, added.chat_id);
          return;
        }
      }
      if ((isDesktopLayout() || !state.openChat) && state.selectedWorkspaceId === ev.workspace_id) {
        renderHomePreservingScroll();
      }
      break;
    }
    case "chat_delta": {
      const detail = liveChat.receive(ev, state.openChat);
      if (detail) {
        state.openChat.detail = detail;
        state.openChatRevision += 1;
        renderChatTimelineOnly();
      }
      break;
    }
    // Hosts without `chat_deltas` send every changed chat in full.
    case "chat_updated": {
      if (
        state.openChat &&
        state.openChat.workspaceId === ev.workspace_id &&
        state.openChat.chatId === ev.chat?.summary?.chat_id
      ) {
        state.openChat.detail = ev.chat;
        state.openChatRevision += 1;
        renderChatTimelineOnly();
      }
      break;
    }
    case "git_updated": {
      state.gitByWs.set(ev.workspace_id, ev.git);
      if (
        (isDesktopLayout() || !state.openChat) &&
        state.activeTab === "git" &&
        state.selectedWorkspaceId === ev.workspace_id
      ) {
        renderHomePreservingScroll();
      }
      break;
    }
    case "routines_updated": {
      setRoutines(ev.workspace_id, ev.routines);
      if (
        (isDesktopLayout() || !state.openChat) &&
        state.selectedWorkspaceId === ev.workspace_id
      ) {
        renderHomePreservingScroll();
      }
      break;
    }
    case "pilot_updated": {
      state.pilotByWs.set(ev.workspace_id, ev.pilot);
      if (
        (isDesktopLayout() || !state.openChat) &&
        state.activeTab === "pilot" &&
        state.selectedWorkspaceId === ev.workspace_id
      ) {
        renderHomePreservingScroll();
      }
      break;
    }
    case "host_settings_updated": {
      if (state.me) {
        state.me.allow_approvals = Boolean(ev.allow_approvals);
        state.me.planned_messages = Boolean(ev.planned_messages);
        if (composerPlan?.sync) composerPlan.sync();
        // Which buttons a routine has follows Allow remote approvals.
        if (state.activeTab === "routines") renderHomePreservingScroll();
        if (state.openChat) {
          renderChatTimelineOnly();
        }
      }
      break;
    }
    case "host_theme_updated": {
      setHostTheme(ev.theme);
      break;
    }
    case "notification_hint": {
      const isCurrentChat =
        state.openChat &&
        state.openChat.workspaceId === ev.workspace_id &&
        state.openChat.chatId === ev.chat_id;
      const isPilot = String(ev.kind || "").startsWith("pilot");
      if (!isCurrentChat || ev.kind === "approval") {
        showToast(
          `${ev.workspace_name} · ${ev.chat_title}: ${ev.message}`,
          ev.kind,
          () => (isPilot ? openPilotTab(ev.workspace_id) : openChatView(ev.workspace_id, ev.chat_id)),
        );
      }
      maybeNotifyBrowser(ev);
      break;
    }
    case "command_error": {
      showToast(ev.message || "Command failed", "error");
      break;
    }
  }
}

function render() {
  notice.setSignedIn(appRoot, state.authed);
  if (!state.authed) {
    renderPairScreen();
    return;
  }
  if (isDesktopLayout()) {
    renderDesktopShell();
    return;
  }
  if (state.openChat) {
    renderChatScreen();
    return;
  }
  renderHomeScreen();
}

function renderHomePreservingScroll() {
  if (!state.authed) return;
  if (deferWhileSwiping(renderHomePreservingScroll)) return;
  if (isDesktopLayout()) {
    const sidebar = document.getElementById("desktop-sidebar");
    if (!sidebar) {
      renderDesktopShell();
      return;
    }
    const mainEl = sidebar.querySelector(".main-scroll");
    const stripEl = sidebar.querySelector(".workspace-strip");
    const savedScrollTop = mainEl ? mainEl.scrollTop : 0;
    const savedStripLeft = stripEl ? stripEl.scrollLeft : 0;

    fillDesktopSidebar(sidebar);

    const nextMain = sidebar.querySelector(".main-scroll");
    const nextStrip = sidebar.querySelector(".workspace-strip");
    if (nextMain) nextMain.scrollTop = savedScrollTop;
    if (nextStrip) nextStrip.scrollLeft = savedStripLeft;
    return;
  }
  if (state.openChat) return;
  const mainEl = document.querySelector(".main-scroll");
  const stripEl = document.querySelector(".workspace-strip");
  const savedScrollTop = mainEl ? mainEl.scrollTop : 0;
  const savedStripLeft = stripEl ? stripEl.scrollLeft : 0;

  renderHomeScreen();

  const nextMain = document.querySelector(".main-scroll");
  const nextStrip = document.querySelector(".workspace-strip");
  if (nextMain) nextMain.scrollTop = savedScrollTop;
  if (nextStrip) nextStrip.scrollLeft = savedStripLeft;
}

function renderDesktopShell() {
  appRoot.replaceChildren();
  const shell = el("div", "desktop-shell");

  const sidebar = el("aside", "desktop-sidebar");
  sidebar.id = "desktop-sidebar";
  fillDesktopSidebar(sidebar);

  const mainPane = el("section", "desktop-main");
  mainPane.id = "desktop-main";
  fillDesktopMain(mainPane);

  shell.append(sidebar, mainPane);
  appRoot.append(shell);
}

function fillDesktopSidebar(sidebar) {
  sidebar.replaceChildren();

  const topBar = el("header", "top-bar");
  const left = el("div", "top-bar-left");
  const brandIcon = document.createElement("img");
  brandIcon.src = "/host-icon.webp";
  brandIcon.alt = "";
  brandIcon.className = "brand-icon-sm";
  left.append(
    brandIcon,
    buildConnDot(),
    el("div", "top-bar-title", state.me?.host_name || "CresoEdit"),
  );
  const actions = el("div", "top-bar-actions");
  const menuBtn = el("button", "icon-btn");
  menuBtn.append(svgIcon("settings"));
  menuBtn.title = "App Settings & Account";
  menuBtn.setAttribute("aria-label", "App Settings");
  menuBtn.addEventListener("click", openAppMenuSheet);
  if (state.me?.account_usage) actions.append(buildUsageButton());
  actions.append(menuBtn);
  topBar.append(left, actions);
  sidebar.append(topBar);

  if (state.workspaces.length > 0) {
    const strip = el("div", "workspace-strip");
    for (const ws of state.workspaces) {
      const pill = el(
        "button",
        `ws-pill${ws.id === state.selectedWorkspaceId ? " active" : ""}`,
      );
      pill.append(el("span", "", ws.name));
      if (!ws.window_open) {
        const bgBadge = el("span", "badge badge-bg", "BG");
        bgBadge.title = "Available in background (no desktop window open)";
        pill.append(bgBadge);
      }
      if (ws.approval_count > 0) {
        pill.append(el("span", "badge badge-approval", `${ws.approval_count}!`));
      }
      if (ws.working_count > 0) {
        pill.append(el("span", "badge badge-working", String(ws.working_count)));
      }
      pill.addEventListener("click", async () => {
        state.selectedWorkspaceId = ws.id;
        renderHomePreservingScroll();
        await loadWorkspaceData(ws.id);
        renderHomePreservingScroll();
      });
      strip.append(pill);
    }
    sidebar.append(strip);
  }

  const wsData = state.chatsByWs.get(state.selectedWorkspaceId) || {
    active: [],
    archived: [],
    providers: [],
  };
  const selectedWs = state.workspaces.find((w) => w.id === state.selectedWorkspaceId);

  const tabBar = el("nav", "desktop-sidebar-tabs");
  tabBar.setAttribute("aria-label", "Primary navigation");
  tabBar.append(...buildNavButtons(wsData, selectedWs, renderHomePreservingScroll));
  sidebar.append(tabBar);

  if (state.selectedWorkspaceId && state.activeTab === "chats") {
    const actionWrap = el("div", "desktop-sidebar-action");
    const newBtn = el("button", "btn btn-primary w-full");
    newBtn.append(svgIcon("plus", "ui-icon ui-icon-sm"), el("span", "", "New Chat"));
    newBtn.addEventListener("click", () => openNewChatSheet(state.selectedWorkspaceId));
    actionWrap.append(newBtn);
    sidebar.append(actionWrap);
  }

  const list = el("div", "main-scroll");
  if (!state.selectedWorkspaceId) {
    list.append(el("div", "empty-state", "No open or pinned CresoEdit projects found."));
  } else if (state.activeTab === "chats") {
    renderChatList(list, wsData.active, false);
  } else if (state.activeTab === "archive") {
    renderChatList(list, wsData.archived, true);
  } else if (state.activeTab === "git") {
    renderGitTab(list, state.selectedWorkspaceId);
  } else if (state.activeTab === "pilot") {
    renderPilotInto(list, state.selectedWorkspaceId);
  } else if (state.activeTab === "routines") {
    renderRoutinesInto(list, state.selectedWorkspaceId);
  }
  sidebar.append(list);
}

function fillDesktopMain(container) {
  container.replaceChildren();
  if (state.openChat) {
    renderChatInto(container, false);
    return;
  }

  const empty = el("div", "desktop-empty");
  const icon = document.createElement("img");
  icon.src = "/host-icon.webp";
  icon.alt = "CresoEdit";
  empty.append(
    icon,
    el("h2", "", "CresoEdit Remote"),
    el(
      "p",
      "",
      "Select an active or archived chat from the sidebar to monitor live streaming, approve permissions and plans, or start a new agent session.",
    ),
  );
  if (state.selectedWorkspaceId) {
    const startBtn = el("button", "btn btn-primary");
    startBtn.append(svgIcon("plus", "ui-icon ui-icon-sm"), el("span", "", "New Agent Chat"));
    startBtn.addEventListener("click", () => openNewChatSheet(state.selectedWorkspaceId));
    empty.append(startBtn);
  }
  container.append(empty);
}

function formatPairingCode(raw) {
  const clean = raw
    .toUpperCase()
    .replace(/[^A-Z0-9]/g, "")
    .slice(0, 12);
  const parts = [];
  for (let i = 0; i < clean.length; i += 4) {
    parts.push(clean.slice(i, i + 4));
  }
  return parts.join("-");
}

function renderPairScreen() {
  appRoot.replaceChildren();
  const screen = el("div", "pair-screen");
  const card = el("form", "pair-card");

  const brand = el("div", "pair-brand");
  const logo = document.createElement("img");
  logo.src = "/host-icon.webp";
  logo.alt = "CresoEdit";
  const brandText = el("div");
  brandText.append(
    el("h1", "pair-title", "CresoEdit Remote"),
    el(
      "p",
      "pair-subtitle",
      "Open Settings → Remote in CresoEdit and scan the QR code or enter the one-time code.",
    ),
  );
  brand.append(logo, brandText);
  card.append(brand, notice.information());

  if (state.pairError) {
    card.append(el("div", "error-banner", state.pairError));
  }

  const codeLabel = el("label", "field-label", "One-time pairing code");
  const codeInput = document.createElement("input");
  codeInput.className = "text-input code-input";
  codeInput.type = "text";
  codeInput.placeholder = "XXXX-XXXX-XXXX";
  codeInput.autocomplete = "off";
  codeInput.spellcheck = false;
  codeInput.maxLength = 14;
  codeInput.required = true;
  codeInput.addEventListener("input", () => {
    const start = codeInput.selectionStart ?? codeInput.value.length;
    const rawBeforeCaret = codeInput.value
      .slice(0, start)
      .replace(/[^a-zA-Z0-9]/g, "").length;
    const formatted = formatPairingCode(codeInput.value);
    codeInput.value = formatted;

    // Place caret right after the same number of alphanumeric characters.
    let nextPos = formatted.length;
    let seen = 0;
    for (let i = 0; i < formatted.length; i += 1) {
      if (seen === rawBeforeCaret) {
        nextPos = i;
        break;
      }
      if (formatted[i] !== "-") seen += 1;
    }
    codeInput.setSelectionRange(nextPos, nextPos);
  });
  codeLabel.append(codeInput);

  const nameLabel = el("label", "field-label", "Device name (optional)");
  const nameInput = document.createElement("input");
  nameInput.className = "text-input";
  nameInput.type = "text";
  nameInput.value = defaultDeviceLabel();
  nameInput.maxLength = 48;
  nameLabel.append(nameInput);

  const submit = el(
    "button",
    "btn btn-primary",
    state.pairingBusy ? "Pairing…" : "Connect Device",
  );
  submit.type = "submit";
  submit.disabled = state.pairingBusy;

  card.addEventListener("submit", async (e) => {
    e.preventDefault();
    const code = codeInput.value.trim();
    if (!code) return;
    state.pairingBusy = true;
    state.pairError = null;
    render();
    try {
      await api.pair(code, nameInput.value.trim());
      state.pairingBusy = false;
      await enterAuthenticatedApp();
      showToast("Connected to CresoEdit", "turn_completed");
    } catch (err) {
      state.pairingBusy = false;
      state.pairError = err.message;
      render();
    }
  });

  card.append(codeLabel, nameLabel, submit);
  screen.append(card);
  appRoot.append(screen);
}

function renderHomeScreen() {
  appRoot.replaceChildren();

  // Top Bar
  const topBar = el("header", "top-bar");
  const left = el("div", "top-bar-left");
  const brandIcon = document.createElement("img");
  brandIcon.src = "/host-icon.webp";
  brandIcon.alt = "";
  brandIcon.className = "brand-icon-sm";
  left.append(
    brandIcon,
    buildConnDot(),
    el("div", "top-bar-title", state.me?.host_name || "CresoEdit"),
  );

  const actions = el("div", "top-bar-actions");
  const menuBtn = el("button", "icon-btn");
  menuBtn.append(svgIcon("settings"));
  menuBtn.title = "App Settings & Account";
  menuBtn.setAttribute("aria-label", "App Settings");
  menuBtn.addEventListener("click", openAppMenuSheet);
  if (state.me?.account_usage) actions.append(buildUsageButton());
  actions.append(menuBtn);

  topBar.append(left, actions);
  appRoot.append(topBar);

  // Workspace Pills
  if (state.workspaces.length > 0) {
    const strip = el("div", "workspace-strip");
    for (const ws of state.workspaces) {
      const pill = el(
        "button",
        `ws-pill${ws.id === state.selectedWorkspaceId ? " active" : ""}`,
      );
      pill.append(el("span", "", ws.name));
      if (!ws.window_open) {
        const bgBadge = el("span", "badge badge-bg", "BG");
        bgBadge.title = "Available in background (no desktop window open)";
        pill.append(bgBadge);
      }
      if (ws.approval_count > 0) {
        pill.append(el("span", "badge badge-approval", `${ws.approval_count}!`));
      }
      if (ws.working_count > 0) {
        pill.append(el("span", "badge badge-working", String(ws.working_count)));
      }
      pill.addEventListener("click", async () => {
        state.selectedWorkspaceId = ws.id;
        render();
        await loadWorkspaceData(ws.id);
        renderHomePreservingScroll();
      });
      strip.append(pill);
    }
    appRoot.append(strip);
  }

  // Main Body
  const wsData = state.chatsByWs.get(state.selectedWorkspaceId) || {
    active: [],
    archived: [],
    providers: [],
  };
  const selectedWs = state.workspaces.find((w) => w.id === state.selectedWorkspaceId);

  const main = el("main", "main-scroll");
  if (!state.selectedWorkspaceId) {
    main.append(el("div", "empty-state", "No open or pinned CresoEdit projects found."));
  } else if (state.activeTab === "chats") {
    renderChatList(main, wsData.active, false);
    const fab = el("button", "fab");
    fab.append(svgIcon("plus", "ui-icon ui-icon-sm"), el("span", "", "New Chat"));
    fab.addEventListener("click", () => openNewChatSheet(state.selectedWorkspaceId));
    appRoot.append(fab);
  } else if (state.activeTab === "archive") {
    renderChatList(main, wsData.archived, true);
  } else if (state.activeTab === "git") {
    renderGitTab(main, state.selectedWorkspaceId);
  } else if (state.activeTab === "pilot") {
    renderPilotInto(main, state.selectedWorkspaceId);
  } else if (state.activeTab === "routines") {
    renderRoutinesInto(main, state.selectedWorkspaceId);
  }
  appRoot.append(main);

  // App-Style Bottom Navigation Bar
  const bottomNav = el("nav", "bottom-nav");
  bottomNav.setAttribute("aria-label", "Primary navigation");
  bottomNav.append(...buildNavButtons(wsData, selectedWs, render));
  appRoot.append(bottomNav);
}

/** The section buttons of the phone's bottom bar and the desktop sidebar; `redraw` shows the picked section. */
function buildNavButtons(wsData, selectedWs, redraw) {
  const tabs = [
    { id: "chats", label: "Chats", icon: "chat", count: wsData.active.length },
    { id: "archive", label: "Archive", icon: "archive", count: wsData.archived.length },
    { id: "git", label: "Git", icon: "git", count: selectedWs?.git_dirty_count || 0 },
    { id: "pilot", label: "Pilot", icon: "pilot", count: pilotBadge(state.selectedWorkspaceId) },
  ];
  if (state.routinesByWs.has(state.selectedWorkspaceId)) {
    tabs.push({ id: "routines", label: "Routines", icon: "routines", count: 0 });
  }
  return tabs.map((t) => {
    const btn = el("button", `nav-btn${state.activeTab === t.id ? " active" : ""}`);
    const iconWrap = el("span", "nav-icon-wrap");
    iconWrap.append(svgIcon(t.icon));
    if (t.count > 0) {
      iconWrap.append(el("span", "nav-badge", String(t.count)));
    }
    btn.append(iconWrap, el("span", "", t.label));
    btn.addEventListener("click", async () => {
      state.activeTab = t.id;
      state.pilotOpenedFor = null;
      redraw();
      if (state.selectedWorkspaceId) {
        await loadWorkspaceData(state.selectedWorkspaceId);
        renderHomePreservingScroll();
      }
    });
    return btn;
  });
}

function openAppMenuSheet() {
  const sheet = el("div", "sheet");
  const header = el("div", "sheet-header");
  header.append(el("div", "sheet-title", "Settings & Connection"));
  const closeBtn = el("button", "icon-btn", "✕");
  closeBtn.addEventListener("click", closeSheet);
  header.append(closeBtn);
  sheet.append(header);

  // Connection info
  const infoCard = el("div", "menu-info-card");
  infoCard.append(
    el("strong", "", state.me?.host_name || "CresoEdit"),
    el(
      "div",
      "chat-card-meta",
      `Device: ${state.me?.device_label || "Mobile Browser"} · Status: ${state.connStatus}`,
    ),
  );
  sheet.append(infoCard, notice.menuEntry());

  // Appearance (Desktop / System / Choose)
  const themeLabel = el("div", "field-label", "Appearance");
  fillAppearance(themeLabel, state.themeMode === "theme");
  sheet.append(themeLabel);

  // Alerts row
  const alertRow = el("div", "menu-row");
  alertRow.append(el("span", "", "In-App & Browser Alerts"));
  const alertToggle = el(
    "button",
    `btn btn-sm ${state.alertsEnabled ? "btn-primary" : "btn-secondary"}`,
    state.alertsEnabled ? "On" : "Off",
  );
  alertToggle.addEventListener("click", async () => {
    await toggleAlerts();
    openAppMenuSheet();
  });
  alertRow.append(alertToggle);
  sheet.append(alertRow);

  // Message times row
  const timesRow = el("div", "menu-row");
  timesRow.append(el("span", "", "Message Times"));
  const timesToggle = el(
    "button",
    `btn btn-sm ${state.messageTimes ? "btn-primary" : "btn-secondary"}`,
    state.messageTimes ? "On" : "Off",
  );
  timesToggle.addEventListener("click", () => {
    state.messageTimes = !state.messageTimes;
    savePreference(MESSAGE_TIMES_KEY, state.messageTimes ? "1" : "0");
    const timeline = document.getElementById("chat-timeline");
    if (timeline && state.openChat?.detail) fillChatTimeline(timeline, state.openChat.detail);
    openAppMenuSheet();
  });
  timesRow.append(timesToggle);
  sheet.append(timesRow);

  // Disconnect with in-app confirmation sheet (no browser popup)
  const disconnectBtn = el("button", "btn btn-danger", "Disconnect This Device…");
  disconnectBtn.addEventListener("click", () => {
    openConfirmSheet({
      title: "Disconnect Device?",
      message:
        "You will need to scan a new QR code or enter a pairing code from CresoEdit Settings → Remote to reconnect.",
      confirmLabel: "Disconnect",
      confirmClass: "btn-danger",
      onConfirm: async () => {
        // Closed first: the server also closes it as revoked, which is no error here.
        socket.close();
        await api.logout().catch(() => {});
        state.authed = false;
        state.openChat = null;
        render();
      },
    });
  });
  sheet.append(disconnectBtn);

  showSheet(sheet);
}

function renderChatList(container, chats, isArchive) {
  if (!chats || chats.length === 0) {
    container.append(
      el(
        "div",
        "empty-state",
        isArchive
          ? "No archived chats in this workspace."
          : "No active agent chats yet. Tap + New Chat to start one.",
      ),
    );
    return;
  }

  for (const chat of chats) {
    const needsApproval = chat.has_pending_permission || chat.has_pending_plan;
    const isSelected =
      isDesktopLayout() &&
      state.openChat &&
      state.openChat.workspaceId === chat.workspace_id &&
      state.openChat.chatId === chat.chat_id;
    const card = el(
      "button",
      `chat-card${needsApproval ? " needs-approval" : ""}${isSelected ? " selected" : ""}${chat.marked && !isArchive ? " marked" : ""}`,
    );

    const waitingUsageLimit = !isArchive && chat.usage_limit_continue_at_secs != null;
    const top = el("div", "chat-card-top");
    top.append(el("div", "chat-card-title", chat.title || "Untitled chat"));
    if (!isArchive) {
      top.append(buildRunStatePill(chat, needsApproval));
    }

    const meta = el("div", "chat-card-meta");
    meta.append(el("span", "chip", chat.provider_label));
    if (chat.selected_model) {
      meta.append(el("span", "chip", chat.selected_model));
    }
    meta.append(el("span", "", `${chat.message_count} msg`));
    if (waitingUsageLimit) {
      meta.append(
        el(
          "span",
          "usage-limit-badge",
          `Continues ${formatScheduledSendAt(chat.usage_limit_continue_at_secs)}`,
        ),
      );
    }
    const background = isArchive ? null : buildBackgroundBadge(chat);
    if (background) meta.append(background);

    card.append(top, meta);
    if (chat.last_error && !waitingUsageLimit) {
      card.append(el("div", "error-banner", chat.last_error));
    }
    card.addEventListener("click", () => openChatView(chat.workspace_id, chat.chat_id));
    if (isArchive) {
      container.append(card);
      continue;
    }
    const confirmFirst = archiveNeedsConfirm(chat);
    container.append(
      swipeableChat(card, {
        key: `${chat.workspace_id}\n${chat.chat_id}`,
        icon: svgIcon("archive"),
        confirmFirst,
        onArchive: () => (confirmFirst ? confirmArchiveFromList(chat) : archiveFromList(chat)),
        // Hosts that cannot mark chats do not send the field.
        mark:
          typeof chat.marked === "boolean"
            ? {
                icon: svgIcon("bookmark"),
                label: chat.marked ? "Remove mark" : "Mark",
                onMark: () => setChatMarked(chat.workspace_id, chat.chat_id, !chat.marked),
              }
            : null,
      }),
    );
  }
}

/** Shows a chat's mark in the list and the open chat. */
function showChatMarked(workspaceId, chatId, marked) {
  const data = state.chatsByWs.get(workspaceId);
  if (data) {
    const active = data.active.map((c) => (c.chat_id === chatId ? { ...c, marked } : c));
    state.chatsByWs.set(workspaceId, { ...data, active });
  }
  const open = state.openChat;
  if (open?.detail && open.workspaceId === workspaceId && open.chatId === chatId) {
    open.detail = { ...open.detail, summary: { ...open.detail.summary, marked } };
    updateMarkButton(open.detail.summary);
  }
  if (isDesktopLayout() || !open) renderHomePreservingScroll();
}

/** Marks a chat to come back to it, or removes the mark: shown at once, undone when it fails. */
async function setChatMarked(workspaceId, chatId, marked) {
  showChatMarked(workspaceId, chatId, marked);
  try {
    await api.setChatMarked(workspaceId, chatId, marked);
  } catch (err) {
    showChatMarked(workspaceId, chatId, !marked);
    showToast(err.message || "Could not change the mark", "error");
  }
}

/** `button` is passed while the chat is built, because it is not in the document yet. */
function updateMarkButton(summary, button = document.getElementById("chat-mark-btn")) {
  if (!button) return;
  const label = summary.marked ? "Remove Mark" : "Mark Chat";
  button.classList.toggle("marked", summary.marked);
  button.title = label;
  button.setAttribute("aria-label", label);
}

function confirmArchiveFromList(chat) {
  openConfirmSheet({
    title: "Archive Chat?",
    message:
      "This chat still has work running or waiting. Archiving stops it and moves the conversation to this workspace's Archive.",
    confirmLabel: "Archive",
    onConfirm: () => archiveFromList(chat),
  });
}

/** Archives a chat from the list: the card goes away at once and the toast offers to undo it. */
async function archiveFromList(chat) {
  const { workspace_id: workspaceId, chat_id: chatId } = chat;
  const data = state.chatsByWs.get(workspaceId);
  if (data) {
    const active = data.active.filter((c) => c.chat_id !== chatId);
    state.chatsByWs.set(workspaceId, { ...data, active });
  }
  renderHomePreservingScroll();
  const reload = async () => {
    await loadWorkspaceData(workspaceId);
    renderHomePreservingScroll();
  };
  try {
    await api.archiveChat(workspaceId, chatId);
  } catch (err) {
    showToast(err.message || "Could not archive the chat", "error");
    await reload();
    return;
  }
  const open = state.openChat;
  if (open && open.workspaceId === workspaceId && open.chatId === chatId) {
    state.openChat = null;
    render();
  }
  // The host answers before it archives; show its real list in case it kept the chat.
  setTimeout(reload, 1500);
  // Chats without messages are closed, not archived.
  if (chat.message_count === 0) {
    showToast("Empty chat closed");
    return;
  }
  showToast("Chat archived. Tap to undo.", "", async () => {
    try {
      await api.restoreChat(workspaceId, chatId);
      await reload();
    } catch (err) {
      showToast(err.message || "Could not restore the chat", "error");
    }
  });
}

function renderGitTab(container, workspaceId) {
  const git = state.gitByWs.get(workspaceId);
  if (!git) {
    container.append(el("div", "empty-state", "Loading Git status…"));
    return;
  }
  if (!git.is_repo) {
    container.append(el("div", "empty-state", "This workspace is not a Git repository."));
    return;
  }

  const header = el("div", "git-header-card");
  const info = el("div");
  const branchLine = el(
    "div",
    "git-branch",
    git.detached ? `DETACHED (${git.branch})` : git.branch,
  );
  const subParts = [];
  if (git.upstream) subParts.push(git.upstream);
  if (git.ahead > 0) subParts.push(`↑${git.ahead}`);
  if (git.behind > 0) subParts.push(`↓${git.behind}`);
  if (git.in_merge) subParts.push("MERGING");
  if (git.in_rebase) subParts.push("REBASING");
  info.append(branchLine, el("div", "chat-card-meta", subParts.join(" · ") || "Up to date"));

  const refreshBtn = el("button", "btn btn-secondary btn-sm");
  refreshBtn.disabled = state.gitRefreshing;
  if (state.gitRefreshing) {
    refreshBtn.append(el("span", "spin-inline"), el("span", "", "Refreshing…"));
  } else {
    refreshBtn.textContent = "Refresh";
  }
  refreshBtn.addEventListener("click", async () => {
    if (state.gitRefreshing) return;
    state.gitRefreshing = true;
    renderHomePreservingScroll();
    socket.send({ type: "refresh_git", workspace_id: workspaceId });
    await new Promise((resolve) => setTimeout(resolve, 450));
    await loadWorkspaceData(workspaceId);
    state.gitRefreshing = false;
    renderHomePreservingScroll();
    showToast("Git status updated", "turn_completed");
  });
  header.append(info, refreshBtn);
  container.append(header);

  const groups = [
    { title: "Conflicted", files: git.conflicted },
    { title: "Staged Changes", files: git.staged },
    { title: "Modified (Unstaged)", files: git.unstaged },
    { title: "Untracked", files: git.untracked },
  ].filter((g) => g.files && g.files.length > 0);

  if (groups.length === 0) {
    container.append(el("div", "empty-state", "Working tree clean — no uncommitted files."));
    return;
  }

  for (const group of groups) {
    const box = el("section", "git-group");
    box.append(el("div", "git-group-title", `${group.title} (${group.files.length})`));
    for (const file of group.files) {
      const row = el("div", "git-file-row");
      const badgeClass = file.badge === "!" ? "excl" : file.badge;
      row.append(el("span", `git-badge git-badge-${badgeClass}`, file.badge));

      const pathWrap = el("div", "git-path-wrap");
      const { filename, dir } = splitGitPath(file.path);
      pathWrap.append(el("span", "git-filename", filename));
      if (file.original_path) {
        pathWrap.append(el("span", "git-dir", `from ${file.original_path}`));
      } else if (dir) {
        pathWrap.append(el("span", "git-dir", dir));
      }
      row.append(pathWrap);
      box.append(row);
    }
    container.append(box);
  }
}

function renderPilotInto(container, workspaceId) {
  // Opening the screen reloads a stale queue once (the desktop decides whether it is stale).
  // Wait for the first overview: before it, the desktop has no Pilot to ask yet.
  if (state.pilotOpenedFor !== workspaceId && state.pilotByWs.has(workspaceId)) {
    const sent = socket.send({
      type: "pilot_control",
      workspace_id: workspaceId,
      action: "refresh_if_stale",
    });
    if (sent) state.pilotOpenedFor = workspaceId;
  }
  renderPilotTab(container, state.pilotByWs.get(workspaceId), state.chatsByWs.has(workspaceId), {
    openChat: (chatId) => openChatView(workspaceId, chatId),
    control: (action) => socket.send({ type: "pilot_control", workspace_id: workspaceId, action }),
  });
}

/** Stores a workspace's routines; `null` means Routines are off, which hides the tab. */
function setRoutines(workspaceId, routines) {
  if (routines) {
    state.routinesByWs.set(workspaceId, routines);
    return;
  }
  state.routinesByWs.delete(workspaceId);
  if (state.activeTab === "routines" && state.selectedWorkspaceId === workspaceId) {
    state.activeTab = "chats";
  }
}

function renderRoutinesInto(container, workspaceId) {
  renderRoutinesTab(container, state.routinesByWs.get(workspaceId), {
    openChat: (chatId) => openChatView(workspaceId, chatId),
    create: () => editRoutine(workspaceId, null),
    act: (action, routine) => runRoutineAction(workspaceId, action, routine),
    canStart: state.me?.allow_approvals !== false,
    computer: { timeZone: state.me?.time_zone, offsetSecs: state.me?.utc_offset_secs },
  });
}

/** Opens the form for a routine, or for a new one (`null`). */
function editRoutine(workspaceId, routineId) {
  openRoutineSheet({
    api,
    workspaceId,
    routineId,
    providers: state.chatsByWs.get(workspaceId)?.providers || [],
    show: (sheet) => showSheet(sheet, { closeOnBackdrop: false }),
    close: closeSheet,
    saved: () => {
      showToast("Routine saved", "turn_completed");
      refreshRoutines(workspaceId);
    },
  });
}

/**
 * Button presses on their way (`<id> <action>`), so a double tap does not count twice. Another
 * action of the same routine still goes out: Stop must work while Pause waits for its answer.
 */
const busyRoutines = new Set();

function runRoutineAction(workspaceId, action, routine) {
  if (action === "edit") {
    editRoutine(workspaceId, routine.id);
    return;
  }
  if (action !== "delete") {
    sendRoutineAction(workspaceId, action, routine);
    return;
  }
  const stops = routine.last_run?.result === "running" ? " The run in progress is stopped." : "";
  openConfirmSheet({
    title: "Delete this routine?",
    message: `“${routine.name}” is deleted. Its chats stay.${stops}`,
    confirmLabel: "Delete",
    confirmClass: "btn-danger",
    onConfirm: () => sendRoutineAction(workspaceId, action, routine),
  });
}

async function sendRoutineAction(workspaceId, action, { id }) {
  const press = `${id} ${action}`;
  if (busyRoutines.has(press)) return;
  busyRoutines.add(press);
  const requestId = newRequestId();
  const send = {
    run: () => api.runRoutine(workspaceId, id, requestId),
    delete: () => api.deleteRoutine(workspaceId, id),
  }[action];
  try {
    await sendWithRetry(send || (() => api.controlRoutine(workspaceId, id, action)));
  } catch (err) {
    // Deleted already, here or elsewhere: that is what was asked for.
    if (action !== "delete" || err.code !== "gone") showToast(routineProblem(err), "error");
  } finally {
    busyRoutines.delete(press);
  }
  refreshRoutines(workspaceId);
}

/** Without a live connection no `routines_updated` arrives: load the list. */
async function refreshRoutines(workspaceId) {
  if (state.connStatus === "online") return;
  const loaded = await api.workspaceRoutines(workspaceId).catch(() => null);
  if (!loaded) return;
  setRoutines(workspaceId, loaded.routines);
  renderHomePreservingScroll();
}

/** Untested manual tests, shown as the Pilot tab badge. */
function pilotBadge(workspaceId) {
  const pilot = state.pilotByWs.get(workspaceId);
  return pilot ? pilot.manual_tests.filter((t) => !t.tested).length : 0;
}

function openPilotTab(workspaceId) {
  state.selectedWorkspaceId = workspaceId;
  state.openChat = null;
  state.activeTab = "pilot";
  state.pilotOpenedFor = null;
  render();
}

function splitGitPath(path) {
  const idx = path.lastIndexOf("/");
  if (idx === -1) {
    return { filename: path, dir: "" };
  }
  return {
    filename: path.slice(idx + 1),
    dir: path.slice(0, idx),
  };
}

function renderChatScreen() {
  appRoot.replaceChildren();
  renderChatInto(appRoot, true);
}

function renderChatInto(container, showBackButton) {
  const { workspaceId, chatId, detail } = state.openChat;
  const summary = detail.summary;
  const isArchived = Boolean(summary.archived);
  const needsApproval = Boolean(detail.pending_permission || detail.pending_plan);

  // Top Bar with Back button on mobile + title/model subtitle
  const topBar = el("header", "top-bar");
  const left = el("div", "top-bar-left");

  if (showBackButton) {
    const backBtn = el("button", "back-btn");
    backBtn.append(svgIcon("chevron-left", "ui-icon ui-icon-sm"), el("span", "", "Back"));
    backBtn.addEventListener("click", async () => {
      state.openChat = null;
      render();
      await loadWorkspaceData(workspaceId);
      renderHomePreservingScroll();
    });
    left.append(backBtn);
  }

  const titleGroup = el("div", "top-bar-title-group");
  titleGroup.append(el("div", "top-bar-title", summary.title || "Chat"));
  const sub = [summary.provider_label, summary.selected_model].filter(Boolean).join(" · ");
  if (sub) {
    titleGroup.append(el("div", "top-bar-subtitle", sub));
  }

  left.append(titleGroup);

  const actions = el("div", "top-bar-actions");
  if (!isArchived) {
    actions.append(buildRunStatePill(summary, needsApproval));
    const optBtn = el("button", "icon-btn");
    optBtn.append(svgIcon("sliders"));
    optBtn.title = "Model & Options";
    optBtn.setAttribute("aria-label", "Model & Options");
    optBtn.addEventListener("click", () =>
      openOptionsSheet(workspaceId, chatId, state.openChat.detail),
    );
    actions.append(optBtn);

    if (typeof summary.marked === "boolean") {
      const markBtn = el("button", "icon-btn");
      markBtn.id = "chat-mark-btn";
      markBtn.append(svgIcon("bookmark"));
      updateMarkButton(summary, markBtn);
      markBtn.addEventListener("click", () => {
        const current = state.openChat?.detail?.summary;
        if (current) setChatMarked(workspaceId, chatId, !current.marked);
      });
      actions.append(markBtn);
    }

    const archBtn = el("button", "icon-btn");
    archBtn.append(svgIcon("archive"));
    archBtn.title = "Archive Chat";
    archBtn.setAttribute("aria-label", "Archive Chat");
    archBtn.addEventListener("click", () => {
      openConfirmSheet({
        title: "Archive Chat?",
        message:
          "The conversation will be moved to this workspace's Archive. You can read or restore it anytime.",
        confirmLabel: "Archive",
        confirmClass: "btn-primary",
        onConfirm: async () => {
          await api.archiveChat(workspaceId, chatId);
          state.openChat = null;
          await loadWorkspaceData(workspaceId);
          render();
          showToast("Chat archived");
        },
      });
    });
    actions.append(archBtn);
  }
  topBar.append(left, actions);
  container.append(topBar);

  // One row: usage limit of the chat's account on the left (empty when it has none), provider and
  // account controls on the right (empty for archived chats and older hosts)
  const infoBar = el("div", "chat-info-bar");
  const usageSlot = el("div");
  usageSlot.id = "chat-usage-slot";
  fillUsageLine(usageSlot, detail, usageUi());
  const switchSlot = el("div");
  switchSlot.id = "chat-switch-slot";
  fillSwitchSlot(switchSlot, detail, switchUi(workspaceId, chatId));
  infoBar.append(usageSlot, switchSlot);
  container.append(infoBar);

  // Messages Container with Scroll Tracking + Jump-to-Bottom Button
  const timelineWrap = el("div", "chat-timeline-wrap");
  const timeline = el("div", "chat-messages");
  timeline.id = "chat-timeline";

  const jumpBtn = el("button", "jump-bottom-btn", "↓ Latest");
  jumpBtn.id = "chat-jump-bottom";
  jumpBtn.hidden = true;
  jumpBtn.addEventListener("click", () => {
    state.chatAutoScroll = true;
    jumpBtn.hidden = true;
    scrollChatToBottom(false);
  });

  timeline.addEventListener("scroll", () => {
    state.chatAutoScroll = autoScrollAfterScroll(
      timeline,
      state.lastChatScrollTop,
      state.chatAutoScroll,
    );
    state.lastChatScrollTop = timeline.scrollTop;
    jumpBtn.hidden = jumpButtonHidden(timeline);
  });

  fillChatTimeline(timeline, detail);
  timelineWrap.append(timeline, jumpBtn);
  container.append(timelineWrap);

  // Pinned Approval / Plan Bar
  const approvalContainer = el("div");
  approvalContainer.id = "chat-approval-slot";
  fillApprovalSlot(approvalContainer, workspaceId, chatId, detail);
  container.append(approvalContainer);

  // Usage-limit auto-continue strip (empty when not waiting)
  const usageLimitSlot = el("div");
  usageLimitSlot.id = "chat-usage-limit-slot";
  if (!isArchived) fillUsageLimitSlot(usageLimitSlot, detail);
  container.append(usageLimitSlot);

  // Background tasks and wake-up of the agent (empty when there are none)
  const backgroundSlot = el("div");
  backgroundSlot.id = "chat-background-slot";
  if (!isArchived) fillBackgroundSlot(backgroundSlot, detail, backgroundActions());
  container.append(backgroundSlot);

  // Scheduled + Queued Prompt Strips
  const scheduledSlot = el("div");
  scheduledSlot.id = "chat-scheduled-slot";
  fillScheduledSlot(scheduledSlot, detail);
  container.append(scheduledSlot);

  const queueSlot = el("div");
  queueSlot.id = "chat-queue-slot";
  fillQueueSlot(queueSlot, detail);
  container.append(queueSlot);

  // Footer
  if (isArchived) {
    const footer = el("div", "composer");
    const restoreBtn = el("button", "btn btn-primary flex-1", "Restore Chat to Active");
    restoreBtn.addEventListener("click", async () => {
      const restored = await runRestore(
        restoreBtn,
        () => api.restoreChat(workspaceId, chatId),
        (message) => showToast(message, "error"),
      );
      if (!restored) return;
      state.activeTab = "chats";
      showToast("Restoring chat…", "turn_completed");
      setTimeout(async () => {
        await loadWorkspaceData(workspaceId);
        openChatView(workspaceId, chatId);
      }, 450);
    });
    footer.append(restoreBtn);
    container.append(footer);
  } else {
    container.append(buildComposer(workspaceId, chatId, detail));
  }
}

/** What the provider and account controls of the open chat need from the app. */
function switchUi(workspaceId, chatId) {
  return {
    el,
    showSheet,
    closeSheet,
    showToast,
    switchAccount: (body) => api.switchChatAccount(workspaceId, chatId, body),
    switchProvider: (provider) => api.switchChatProvider(workspaceId, chatId, provider),
  };
}

/** What the usage line and the Usage sheet need from the app. */
function usageUi() {
  return {
    el,
    showSheet,
    closeSheet,
    load: () => api.accountUsage(),
    refresh: () => api.refreshAccountUsage(),
  };
}

function buildUsageButton() {
  const button = el("button", "icon-btn");
  button.append(svgIcon("usage"));
  button.title = "Usage Limits";
  button.setAttribute("aria-label", "Usage Limits");
  button.addEventListener("click", () => openUsageSheet(usageUi()));
  return button;
}

function renderChatTimelineOnly() {
  const { workspaceId, chatId, detail } = state.openChat;
  const timeline = document.getElementById("chat-timeline");
  if (!timeline) {
    render();
    return;
  }
  const prevScroll = timeline.scrollTop;
  fillChatTimeline(timeline, detail);
  updateMarkButton(detail.summary);

  const approvalSlot = document.getElementById("chat-approval-slot");
  if (approvalSlot) fillApprovalSlot(approvalSlot, workspaceId, chatId, detail);

  const usageLimitSlot = document.getElementById("chat-usage-limit-slot");
  if (usageLimitSlot && !detail.summary.archived) {
    fillUsageLimitSlot(usageLimitSlot, detail);
  }

  const backgroundSlot = document.getElementById("chat-background-slot");
  if (backgroundSlot && !detail.summary.archived) {
    fillBackgroundSlot(backgroundSlot, detail, backgroundActions());
  }

  const switchSlot = document.getElementById("chat-switch-slot");
  if (switchSlot) fillSwitchSlot(switchSlot, detail, switchUi(workspaceId, chatId));

  const usageSlot = document.getElementById("chat-usage-slot");
  if (usageSlot) fillUsageLine(usageSlot, detail, usageUi());

  const scheduledSlot = document.getElementById("chat-scheduled-slot");
  if (scheduledSlot) fillScheduledSlot(scheduledSlot, detail);

  const queueSlot = document.getElementById("chat-queue-slot");
  if (queueSlot) fillQueueSlot(queueSlot, detail);

  const pill = document.querySelector(".top-bar .status-pill");
  if (pill) {
    const needsApproval = Boolean(detail.pending_permission || detail.pending_plan);
    pill.replaceWith(buildRunStatePill(detail.summary, needsApproval));
  }
  const subtitle = document.querySelector(".top-bar-subtitle");
  if (subtitle) {
    subtitle.textContent = [detail.summary.provider_label, detail.summary.selected_model]
      .filter(Boolean)
      .join(" · ");
  }
  const cancelBtn = document.getElementById("composer-cancel-btn");
  if (cancelBtn) {
    cancelBtn.hidden =
      !isBusyState(detail.summary.run_state) &&
      detail.summary.usage_limit_continue_at_secs == null;
  }
  composerImages?.sync(detail);

  if (state.chatAutoScroll) {
    // Pin at once so no scroll event sees the rebuilt timeline away from the bottom, then
    // again after layout settles.
    pinToBottom(state, timeline, null);
    scrollChatToBottom(true);
  } else {
    timeline.scrollTop = prevScroll;
    state.lastChatScrollTop = prevScroll;
  }
}

function fillChatTimeline(container, detail) {
  container.replaceChildren();
  const messages = detail.messages || [];
  const connectingPrompt = detail.queue_items?.find((item) => item.id === detail.connecting_prompt_id);
  if (
    messages.length === 0 &&
    !connectingPrompt &&
    !detail.summary.last_error &&
    detail.summary.usage_limit_continue_at_secs == null
  ) {
    container.append(el("div", "empty-state", "Send a prompt below to start chatting."));
    return;
  }

  const providerLabel = detail.summary.provider_label;

  for (const msg of messages) {
    const role = (msg.role || "System").toLowerCase();
    const wrap = el("article", `msg msg-${role}`);

    if (role === "user" || role === "assistant") {
      const label = el("div", "msg-role-label", messageAuthor(msg, providerLabel));
      const time = state.messageTimes ? formatMessageTime(msg.created_at_secs) : "";
      if (time) label.append(el("span", "msg-time", time));
      wrap.append(label);
    }

    appendContextChips(wrap, msg.context_chips);

    if (msg.thinking && msg.thinking.trim()) {
      const key = `${msg.id}:thinking`;
      const details = document.createElement("details");
      details.className = "collapsible";
      details.open = state.expandedDetails.has(key);
      details.addEventListener("toggle", () => trackDetailToggle(key, details.open));
      const sum = document.createElement("summary");
      sum.textContent = "💭 Thinking";
      const body = el("div", "collapsible-body", msg.thinking);
      details.append(sum, body);
      wrap.append(details);
    }

    if (msg.tool_calls && msg.tool_calls.length > 0) {
      // Subagents are their own cards; only plain calls collapse into "N tool calls".
      const { calls, subagents } = splitToolCalls(groupToolCalls(msg.tool_calls));
      if (calls.length > 2) {
        wrap.append(buildToolCallGroup(msg.id, calls));
      } else {
        for (const tc of calls) {
          wrap.append(buildToolCallElement(msg.id, tc));
        }
      }
      for (const entry of subagents) {
        wrap.append(buildSubagentElement(msg.id, entry.launch, entry.children));
      }
    }

    if (msg.plan) {
      wrap.append(buildPlanElement(msg.plan, detail.pending_plan ? {
        workspaceId: state.openChat.workspaceId,
        chatId: state.openChat.chatId,
        allowApprovals: state.me?.allow_approvals !== false,
      } : null));
    }

    if (msg.text && msg.text.trim()) {
      const bubble = el("div", "msg-bubble");
      if (role === "assistant") {
        bubble.append(renderMarkdown(msg.text));
      } else {
        bubble.textContent = msg.text;
      }

      if (role === "user" && userMessageIsCollapsible(msg.text)) {
        const key = `${msg.id}:user`;
        const expanded = state.expandedDetails.has(key);
        if (!expanded) {
          bubble.classList.add("collapsed");
        }
        wrap.append(bubble);
        const toggle = el(
          "button",
          "msg-expand-btn",
          expanded ? "Show less" : "Show more",
        );
        toggle.type = "button";
        toggle.setAttribute("aria-expanded", expanded ? "true" : "false");
        toggle.addEventListener("click", () => {
          trackDetailToggle(key, !expanded);
          const liveDetail = state.openChat?.detail;
          if (!liveDetail) return;
          const prevScroll = container.scrollTop;
          const wasAuto = state.chatAutoScroll;
          fillChatTimeline(container, liveDetail);
          if (wasAuto) {
            scrollChatToBottom(true);
          } else {
            container.scrollTop = prevScroll;
            state.lastChatScrollTop = prevScroll;
          }
        });
        wrap.append(toggle);
      } else {
        wrap.append(bubble);
      }
    }

    container.append(wrap);
  }

  if (connectingPrompt) {
    container.append(buildConnectingPrompt(connectingPrompt));
  }
  if (detail.summary.last_error && detail.summary.usage_limit_continue_at_secs == null) {
    container.append(el("div", "error-banner", detail.summary.last_error));
  }
}

function buildConnectingPrompt(item) {
  const chat = state.openChat;
  const message = el("article", "msg msg-user");
  message.append(el("div", "msg-role-label", "You · Connecting to agent…"));
  if (item.attachment_count) {
    const chips = el("div", "chip-row");
    chips.append(el("span", "chip", queuedAttachmentLabel(item.attachment_count)));
    message.append(chips);
  }
  if (item.text) {
    const bubble = el("div", "msg-bubble", item.text);
    if (userMessageIsCollapsible(item.text)) bubble.classList.add("collapsed");
    message.append(bubble);
  }
  const removing = isRemovingQueuedPrompt(chat, item.id);
  const actions = el("div", "msg-actions");
  const edit = el("button", "btn btn-sm btn-secondary queue-action", "Edit");
  edit.type = "button";
  edit.disabled = item.sending || removing;
  edit.addEventListener("click", () => openQueuedPromptEditor(chat, item));
  const remove = el("button", "btn btn-sm btn-secondary queue-action", removing ? "Removing…" : "Remove");
  remove.type = "button";
  remove.disabled = item.sending || removing;
  remove.setAttribute("aria-label", "Remove unsent message");
  remove.addEventListener("click", () => removeQueuedPromptFromChat(chat, item.id));
  actions.append(edit, remove);
  message.append(actions);
  return message;
}

function toolStatusIcon(status) {
  return status === "Completed" ? "✓" : status === "Failed" ? "✕" : status === "Running" ? "⟳" : "…";
}

function buildSubagentElement(msgId, launch, children) {
  const info = launch.subagent || {};
  const key = `${msgId}:subagent:${launch.call_id}`;
  const details = document.createElement("details");
  details.className = "collapsible subagent-card";
  details.open = state.expandedDetails.has(key);
  details.addEventListener("toggle", () => trackDetailToggle(key, details.open));

  const { title, detail } = subagentHeading(launch, children);

  const status = subagentStatus(launch, children);
  const sum = document.createElement("summary");
  const head = el("div", "subagent-head");
  head.append(
    el("span", "tool-name", `🤖 ${title}`),
    el("span", "tool-desc", detail),
    el("span", `subagent-status subagent-status-${status.toLowerCase()}`, subagentStatusLabel(status)),
  );
  sum.append(head);
  const activity = subagentActivity(children);
  if (activity) sum.append(el("div", "subagent-activity", activity));
  details.append(sum);

  const body = el("div", "collapsible-body subagent-body");
  if (info.prompt) {
    body.append(el("div", "subagent-section", `Prompt\n${info.prompt}`));
  }
  for (const child of children) {
    body.append(buildToolCallElement(msgId, child));
  }
  const answer = info.answer || launch.output;
  if (answer) {
    body.append(el("div", "subagent-section", `Answer\n${answer}`));
  }
  details.append(body);
  return details;
}

function subagentStatusLabel(status) {
  return status === "Completed" ? "Done" : status === "Pending" ? "Queued" : status;
}

function buildToolCallGroup(msgId, toolCalls) {
  const key = `${msgId}:toolgroup`;
  const group = document.createElement("details");
  group.className = "tool-group";
  group.open = state.expandedDetails.has(key);
  group.addEventListener("toggle", () => trackDetailToggle(key, group.open));

  const statuses = toolCalls.map((tc) => tc.status);
  const running = statuses.filter((s) => s === "Running" || s === "Pending").length;
  const failed = statuses.filter((s) => s === "Failed").length;
  const latest = toolCalls[toolCalls.length - 1];

  const sum = document.createElement("summary");
  const statusHint =
    running > 0
      ? `⟳ ${running} running`
      : failed > 0
        ? `✕ ${failed} failed`
        : "✓ all done";
  sum.append(
    el("span", "", `🛠 ${toolCalls.length} tool calls (${statusHint})`),
    el("span", "tool-desc", latest?.name || ""),
  );
  group.append(sum);

  const list = el("div", "tool-group-list");
  for (const tc of toolCalls) {
    list.append(buildToolCallElement(msgId, tc));
  }
  group.append(list);
  return group;
}

function buildToolCallElement(msgId, tc) {
  const key = `${msgId}:tool:${tc.call_id || tc.name}`;
  const details = document.createElement("details");
  details.className = "collapsible";
  details.open = state.expandedDetails.has(key);
  details.addEventListener("toggle", () => trackDetailToggle(key, details.open));

  const sum = document.createElement("summary");
  const left = el("div", "tool-summary-left");
  left.append(
    el("span", "", toolStatusIcon(tc.status)),
    el("span", "tool-name", tc.name || "tool"),
    el("span", "tool-desc", tc.summary || ""),
  );
  sum.append(left);
  details.append(sum);

  const body = el("div", "collapsible-body");
  if (tc.touched_files && tc.touched_files.length > 0) {
    body.append(el("div", "", `Files: ${tc.touched_files.join(", ")}\n`));
  }
  body.append(document.createTextNode(tc.output || tc.summary || "(no output)"));
  details.append(body);
  return details;
}

function trackDetailToggle(key, isOpen) {
  if (isOpen) {
    state.expandedDetails.add(key);
  } else {
    state.expandedDetails.delete(key);
  }
}

/** Own prompts longer than ~5 lines / 360 chars start collapsed. */
const USER_MESSAGE_COLLAPSE_MAX_LINES = 5;
const USER_MESSAGE_COLLAPSE_MAX_CHARS = 360;

function userMessageIsCollapsible(text) {
  const trimmed = String(text || "").replace(/\s+$/u, "");
  if (!trimmed) return false;
  if ([...trimmed].length > USER_MESSAGE_COLLAPSE_MAX_CHARS) return true;
  return trimmed.split(/\r\n|\r|\n/u).length > USER_MESSAGE_COLLAPSE_MAX_LINES;
}

function buildPlanElement(plan, approvalCtx = null) {
  const card = el("div", "plan-card");
  const header = el("div", "plan-card-header");
  const headerLeft = el("div", "plan-card-header-left");
  headerLeft.append(el("strong", "", plan.name || "Plan"));
  const badge = buildPlanDecisionBadge(plan.decision);
  if (badge) headerLeft.append(badge);
  header.append(headerLeft);

  const hasDetails = Boolean(
    (plan.plan_markdown && plan.plan_markdown.trim()) ||
      (plan.overview && plan.overview.trim()) ||
      (plan.todos && plan.todos.length > 0) ||
      (plan.phases && plan.phases.length > 0),
  );
  if (hasDetails) {
    const isPending = plan.decision === "pending" && approvalCtx;
    const openBtn = el("button", "btn btn-secondary btn-sm", "Open Plan");
    openBtn.addEventListener("click", () => {
      openPlanViewerSheet(plan, isPending ? approvalCtx : null);
    });
    header.append(openBtn);
  }
  card.append(header);

  if (plan.overview) {
    card.append(el("div", "chat-card-meta", plan.overview));
  }
  const todos = [...(plan.todos || [])];
  for (const phase of plan.phases || []) {
    todos.push(...(phase.todos || []));
  }
  const previewTodos = todos.slice(0, 6);
  for (const todo of previewTodos) {
    const item = el("div", `todo-item ${todo.status || ""}`);
    const mark =
      todo.status === "completed"
        ? "☑"
        : todo.status === "in_progress"
          ? "◐"
          : todo.status === "cancelled"
            ? "⊘"
            : "☐";
    item.append(el("span", "", mark), el("span", "", todo.content));
    card.append(item);
  }
  if (todos.length > previewTodos.length) {
    card.append(
      el("div", "chat-card-meta", `+ ${todos.length - previewTodos.length} more steps — tap Open Plan`),
    );
  }
  return card;
}

function openPlanViewerSheet(plan, approvalCtx = null) {
  const sheet = el("div", "sheet sheet-full");
  const header = el("div", "sheet-header");
  const titleGroup = el("div", "top-bar-title-group");
  titleGroup.append(el("div", "sheet-title", plan.name || "Execution Plan"));
  if (plan.decision && plan.decision !== "informational") {
    titleGroup.append(el("div", "top-bar-subtitle", `Status: ${plan.decision}`));
  }
  const closeBtn = el("button", "icon-btn", "✕");
  closeBtn.addEventListener("click", closeSheet);
  header.append(titleGroup, closeBtn);
  sheet.append(header);

  const body = el("div", "plan-viewer-body");
  if (plan.overview && plan.overview.trim()) {
    body.append(el("div", "plan-viewer-overview", plan.overview));
  }
  if (plan.plan_markdown && plan.plan_markdown.trim()) {
    body.append(renderMarkdown(plan.plan_markdown));
  }

  const phases = plan.phases || [];
  const flatTodos = plan.todos || [];
  if (phases.length > 0) {
    for (const phase of phases) {
      const box = el("div", "plan-card");
      box.append(el("strong", "", phase.name));
      for (const todo of phase.todos || []) {
        box.append(renderTodoItem(todo));
      }
      body.append(box);
    }
  } else if (flatTodos.length > 0) {
    const box = el("div", "plan-card");
    box.append(el("strong", "", "Checklist"));
    for (const todo of flatTodos) {
      box.append(renderTodoItem(todo));
    }
    body.append(box);
  }

  if (
    !(plan.plan_markdown && plan.plan_markdown.trim()) &&
    !(plan.overview && plan.overview.trim()) &&
    phases.length === 0 &&
    flatTodos.length === 0
  ) {
    body.append(el("div", "empty-state", "No plan content provided."));
  }
  sheet.append(body);

  if (approvalCtx) {
    const footer = el("div", "plan-viewer-footer");
    if (!approvalCtx.allowApprovals) {
      footer.append(
        el(
          "div",
          "chat-card-meta",
          "Remote approvals are disabled in CresoEdit Settings → Remote.",
        ),
      );
    } else {
      const accept = el("button", "btn btn-ok flex-1", "Approve Plan");
      const reject = el("button", "btn btn-danger flex-1", "Reject");
      accept.addEventListener("click", async () => {
        accept.disabled = true;
        reject.disabled = true;
        try {
          await api.respondPlan(approvalCtx.workspaceId, approvalCtx.chatId, plan.request_id, true);
          closeSheet();
          showToast("Plan approved", "turn_completed");
        } catch (err) {
          accept.disabled = false;
          reject.disabled = false;
          showToast(err.message, "error");
        }
      });
      reject.addEventListener("click", async () => {
        accept.disabled = true;
        reject.disabled = true;
        try {
          await api.respondPlan(approvalCtx.workspaceId, approvalCtx.chatId, plan.request_id, false);
          closeSheet();
          showToast("Plan rejected");
        } catch (err) {
          accept.disabled = false;
          reject.disabled = false;
          showToast(err.message, "error");
        }
      });
      footer.append(accept, reject);
    }
    sheet.append(footer);
  }

  showSheet(sheet);
}

function buildPlanDecisionBadge(decision) {
  if (!decision || decision === "informational") return null;
  const label =
    decision === "accepted"
      ? "Approved"
      : decision === "rejected"
        ? "Rejected"
        : decision === "pending"
          ? "Pending"
          : "Cancelled";
  return el("span", `plan-decision-pill plan-decision-${decision}`, label);
}

function openConfirmSheet({ title, message, confirmLabel, confirmClass = "btn-primary", onConfirm }) {
  const sheet = el("div", "sheet");
  const header = el("div", "sheet-header");
  header.append(el("div", "sheet-title", title));
  const closeBtn = el("button", "icon-btn", "✕");
  closeBtn.addEventListener("click", closeSheet);
  header.append(closeBtn);
  sheet.append(header);

  sheet.append(el("div", "chat-card-meta", message));

  const actions = el("div", "confirm-actions");
  const cancelBtn = el("button", "btn btn-secondary flex-1", "Cancel");
  cancelBtn.addEventListener("click", closeSheet);

  const confirmBtn = el("button", `btn ${confirmClass} flex-1`, confirmLabel);
  confirmBtn.addEventListener("click", async () => {
    confirmBtn.disabled = true;
    closeSheet();
    try {
      await onConfirm();
    } catch (err) {
      showToast(err.message || "Action failed", "error");
    }
  });
  actions.append(cancelBtn, confirmBtn);
  sheet.append(actions);
  showSheet(sheet);
}

function renderTodoItem(todo) {
  const item = el("div", `todo-item ${todo.status || ""}`);
  const mark =
    todo.status === "completed"
      ? "☑"
      : todo.status === "in_progress"
        ? "◐"
        : todo.status === "cancelled"
          ? "⊘"
          : "☐";
  item.append(el("span", "", mark), el("span", "", todo.content));
  return item;
}

function fillApprovalSlot(container, workspaceId, chatId, detail) {
  container.replaceChildren();
  const allowApprovals = state.me?.allow_approvals !== false;

  if (detail.pending_permission) {
    const perm = detail.pending_permission;
    const bar = el("div", "approval-bar");
    bar.append(el("div", "approval-title", `Approval Needed: ${perm.title}`));
    const detailText = perm.command || perm.detail || perm.file_path || "";
    if (detailText) {
      bar.append(el("div", "approval-detail", detailText));
    }

    if (!allowApprovals) {
      bar.append(
        el(
          "div",
          "chat-card-meta",
          "Remote approvals are disabled in CresoEdit Settings → Remote.",
        ),
      );
    } else {
      const actions = el("div", "approval-actions");
      for (const opt of perm.options || []) {
        const isAllow = opt.kind === "AllowOnce" || opt.kind === "AllowAlways";
        const btn = el(
          "button",
          `btn btn-sm ${isAllow ? "btn-ok" : "btn-danger"}`,
          opt.label,
        );
        btn.addEventListener("click", async () => {
          btn.disabled = true;
          try {
            await api.respondPermission(workspaceId, chatId, perm.request_id, opt.option_id);
          } catch (err) {
            showToast(err.message, "error");
          }
        });
        actions.append(btn);
      }
      bar.append(actions);
    }
    container.append(bar);
  }

  if (detail.pending_plan) {
    const plan = detail.pending_plan;
    const bar = el("div", "approval-bar");
    bar.append(el("div", "approval-title", `Plan Approval: ${plan.name || "Review Plan"}`));
    if (plan.overview) {
      bar.append(el("div", "approval-detail", plan.overview));
    }
    const actions = el("div", "approval-actions");
    const openPlanBtn = el("button", "btn btn-sm btn-secondary", "Open Plan");
    openPlanBtn.addEventListener("click", () => {
      openPlanViewerSheet(plan, { workspaceId, chatId, allowApprovals });
    });
    actions.append(openPlanBtn);

    if (!allowApprovals) {
      bar.append(
        actions,
        el(
          "div",
          "chat-card-meta",
          "Remote approvals are disabled in CresoEdit Settings → Remote.",
        ),
      );
    } else {
      const accept = el("button", "btn btn-sm btn-ok", "Approve Plan");
      accept.addEventListener("click", async () => {
        accept.disabled = true;
        await api.respondPlan(workspaceId, chatId, plan.request_id, true).catch((err) => {
          showToast(err.message, "error");
        });
      });
      const reject = el("button", "btn btn-sm btn-danger", "Reject");
      reject.addEventListener("click", async () => {
        reject.disabled = true;
        await api.respondPlan(workspaceId, chatId, plan.request_id, false).catch((err) => {
          showToast(err.message, "error");
        });
      });
      actions.append(accept, reject);
      bar.append(actions);
    }
    container.append(bar);
  }
}

function fillQueueSlot(container, detail) {
  const chat = state.openChat;
  const queue = detail.queue_items?.length
    ? detail.queue_items
    : (detail.queued_prompts || []).map((text) => ({ text }));
  const items = detail.connecting_prompt_id == null
    ? queue
    : queue.filter((item) => item.id !== detail.connecting_prompt_id);
  const planBlocked = Boolean(detail.pending_plan && state.me?.allow_approvals === false);
  const runState = detail.summary.run_state;
  const action = runState === "connecting" ? "Send Next" : isBusyState(runState) ? "Stop & Send" : "Send Now";
  const sending = chat.sendingQueuedPrompt != null
    || chat.steeringQueuedPrompt != null
    || queue.some((item) => item.sending);
  // Steer shows and is enabled exactly when the desktop would show and enable it.
  const offersSteering = Boolean(detail.offers_steering);
  const canSteer = Boolean(detail.can_steer);
  const key = JSON.stringify([
    items,
    chat.sendingQueuedPrompt,
    chat.steeringQueuedPrompt,
    [...(chat.removingQueuedPrompts || [])],
    sending,
    planBlocked,
    action,
    offersSteering,
    canSteer,
  ]);
  if (queueRenderKeys.get(container) === key) return;
  queueRenderKeys.set(container, key);

  const scrollTop = container.firstElementChild?.scrollTop || 0;
  container.replaceChildren();
  if (items.length === 0) return;

  const strip = el("div", "queue-strip queue-strip-actions");
  strip.append(el("div", "queue-count", `Queued (${items.length})`));
  for (const [index, item] of items.entries()) {
    const row = el("div", "queue-row");
    const preview = item.text || (item.attachment_count ? queuedAttachmentLabel(item.attachment_count) : "Queued message");
    row.append(el("div", "queue-preview", preview));
    if (item.id != null) {
      const sendingItem = item.sending || chat.sendingQueuedPrompt === item.id;
      const steeringItem = chat.steeringQueuedPrompt === item.id;
      const removingItem = isRemovingQueuedPrompt(chat, item.id);
      const edit = el("button", "btn btn-sm btn-secondary queue-action", "Edit");
      edit.type = "button";
      edit.disabled = sendingItem || steeringItem || removingItem;
      edit.setAttribute("aria-label", `Edit queued message ${index + 1}`);
      edit.addEventListener("click", () => openQueuedPromptEditor(chat, item));
      row.append(edit);

      if (offersSteering) {
        const steerLabel = steeringItem ? "Steering…" : "Steer";
        const steer = el("button", "btn btn-sm btn-secondary queue-action", steerLabel);
        steer.type = "button";
        steer.disabled = !canSteer || sending || planBlocked || removingItem;
        steer.setAttribute("aria-label", `${steerLabel} queued message ${index + 1} into the running turn`);
        steer.addEventListener("click", () => steerQueuedPromptFromChat(chat, item.id));
        row.append(steer);
      }

      const label = sendingItem ? "Sending…" : action;
      const send = el("button", "btn btn-sm btn-secondary queue-action", label);
      send.type = "button";
      send.disabled = sending || planBlocked || removingItem;
      send.setAttribute("aria-label", `${label} queued message ${index + 1}`);
      send.addEventListener("click", () => sendQueuedPromptFromChat(chat, item.id));
      row.append(send);

      const remove = el("button", "btn btn-sm btn-secondary queue-action", removingItem ? "Removing…" : "Remove");
      remove.type = "button";
      remove.disabled = sendingItem || steeringItem || removingItem;
      remove.setAttribute("aria-label", `Remove queued message ${index + 1}`);
      remove.addEventListener("click", () => removeQueuedPromptFromChat(chat, item.id));
      row.append(remove);
    }
    strip.append(row);
  }
  container.append(strip);
  strip.scrollTop = scrollTop;
}

function fillUsageLimitSlot(container, detail) {
  const chat = state.openChat;
  const continueAtSecs = detail.summary?.usage_limit_continue_at_secs ?? null;
  const lastError = detail.summary?.last_error || "";
  const cancelling = Boolean(chat?.cancellingUsageLimit);
  const key = JSON.stringify([continueAtSecs, lastError, cancelling]);
  if (queueRenderKeys.get(container) === key) return;
  queueRenderKeys.set(container, key);

  container.replaceChildren();
  if (continueAtSecs == null) {
    if (chat) chat.cancellingUsageLimit = false;
    return;
  }

  const strip = el("div", "usage-limit-strip");
  strip.setAttribute("role", "status");
  const header = el("div", "usage-limit-header");
  header.append(el("span", "", "Usage limit reached"));

  const cancel = el(
    "button",
    "btn btn-sm btn-secondary queue-action",
    cancelling ? "Cancelling…" : "Cancel",
  );
  cancel.type = "button";
  cancel.disabled = cancelling;
  cancel.setAttribute("aria-label", "Cancel automatic continue after usage limit reset");
  cancel.addEventListener("click", async () => {
    if (!chat || chat.cancellingUsageLimit) return;
    chat.cancellingUsageLimit = true;
    fillUsageLimitSlot(container, chat.detail);
    try {
      await api.cancelUsageLimitContinue(chat.workspaceId, chat.chatId);
    } catch (err) {
      chat.cancellingUsageLimit = false;
      if (state.openChat === chat) {
        fillUsageLimitSlot(container, chat.detail);
      }
      showToast(err.message, "error");
    }
  });
  header.append(cancel);
  strip.append(header);

  const when = formatScheduledSendAt(continueAtSecs);
  strip.append(el("div", "usage-limit-detail", `Will send continue after ${when}.`));
  if (lastError) {
    strip.append(el("div", "usage-limit-error", lastError));
  }
  container.append(strip);
}

function fillScheduledSlot(container, detail) {
  const chat = state.openChat;
  const items = detail.scheduled_items || [];
  const busy = chat.busyScheduledPrompt;
  const busyId = busy?.id ?? null;
  const key = JSON.stringify([items, busy]);
  if (queueRenderKeys.get(container) === key) return;
  queueRenderKeys.set(container, key);

  const scrollTop = container.firstElementChild?.scrollTop || 0;
  container.replaceChildren();
  if (items.length === 0) return;

  const strip = el("div", "queue-strip queue-strip-actions");
  strip.append(el("div", "queue-count", `Scheduled (${items.length})`));
  for (const [index, item] of items.entries()) {
    const row = el("div", "queue-row");
    const when = formatScheduledSendAt(item.send_at_secs);
    const preview = item.text || (item.attachment_count ? queuedAttachmentLabel(item.attachment_count) : "Scheduled message");
    row.append(el("div", "queue-preview", `Send at ${when} · ${preview}`));
    if (item.id != null) {
      const rowAction = busyId === item.id ? busy.action : null;
      const send = el("button", "btn btn-sm btn-secondary queue-action", rowAction === "send" ? "Sending…" : "Send Now");
      send.type = "button";
      send.disabled = busyId != null;
      send.setAttribute("aria-label", `Send scheduled message ${index + 1} now`);
      send.addEventListener("click", () => sendScheduledPromptFromChat(chat, item.id));

      const remove = el("button", "btn btn-sm btn-secondary queue-action", rowAction === "remove" ? "Removing…" : "Remove");
      remove.type = "button";
      remove.disabled = busyId != null;
      remove.setAttribute("aria-label", `Remove scheduled message ${index + 1}`);
      remove.addEventListener("click", () => removeScheduledPromptFromChat(chat, item.id));
      row.append(send, remove);
    }
    strip.append(row);
  }
  container.append(strip);
  strip.scrollTop = scrollTop;
}

function formatScheduledSendAt(sendAtSecs) {
  if (sendAtSecs == null || Number.isNaN(Number(sendAtSecs))) return "Scheduled";
  const when = new Date(Number(sendAtSecs) * 1000);
  if (Number.isNaN(when.getTime())) return "Scheduled";
  const time = when.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });
  const startOfDay = (date) => new Date(date.getFullYear(), date.getMonth(), date.getDate());
  const today = startOfDay(new Date());
  const target = startOfDay(when);
  const dayMs = 24 * 60 * 60 * 1000;
  const deltaDays = Math.round((target - today) / dayMs);
  if (deltaDays === 0) return `Today ${time}`;
  if (deltaDays === 1) return `Tomorrow ${time}`;
  return `${when.toLocaleDateString([], { month: "short", day: "numeric" })} ${time}`;
}

function queuedAttachmentLabel(count) {
  return count === 1 ? "1 attachment" : `${count} attachments`;
}

function refreshQueueSlot(chat) {
  if (state.openChat !== chat) return;
  const scheduledSlot = document.getElementById("chat-scheduled-slot");
  if (scheduledSlot) fillScheduledSlot(scheduledSlot, chat.detail);
  const slot = document.getElementById("chat-queue-slot");
  if (slot) fillQueueSlot(slot, chat.detail);
}

/** Stop, cancel, and refresh actions of the background strip for the open chat. */
function backgroundActions() {
  const chat = state.openChat;
  const refresh = () => {
    const slot = document.getElementById("chat-background-slot");
    if (slot && state.openChat === chat) fillBackgroundSlot(slot, chat.detail, actions);
  };
  const stop = async (taskId) => {
    try {
      await api.stopBackgroundTask(chat.workspaceId, chat.chatId, taskId);
      return true;
    } catch (err) {
      showToast(err.message, "error");
      return false;
    }
  };
  const cancelWakeup = async () => {
    try {
      await api.cancelWakeup(chat.workspaceId, chat.chatId);
      return true;
    } catch (err) {
      showToast(err.message, "error");
      return false;
    }
  };
  const actions = { refresh, stop, cancelWakeup };
  return actions;
}

async function sendScheduledPromptFromChat(chat, promptId) {
  if (state.openChat !== chat || chat.busyScheduledPrompt != null) return;
  chat.busyScheduledPrompt = { id: promptId, action: "send" };
  refreshQueueSlot(chat);
  try {
    await api.sendScheduledPromptNow(chat.workspaceId, chat.chatId, promptId);
  } catch (err) {
    showToast(err.message, "error");
  } finally {
    chat.busyScheduledPrompt = null;
    refreshQueueSlot(chat);
  }
}

async function removeScheduledPromptFromChat(chat, promptId) {
  if (state.openChat !== chat || chat.busyScheduledPrompt != null) return;
  chat.busyScheduledPrompt = { id: promptId, action: "remove" };
  refreshQueueSlot(chat);
  try {
    await api.removeScheduledPrompt(chat.workspaceId, chat.chatId, promptId);
  } catch (err) {
    showToast(err.message, "error");
  } finally {
    chat.busyScheduledPrompt = null;
    refreshQueueSlot(chat);
  }
}

function isRemovingQueuedPrompt(chat, promptId) {
  return Boolean(chat.removingQueuedPrompts?.has(promptId));
}

async function removeQueuedPromptFromChat(chat, promptId) {
  if (state.openChat !== chat || isRemovingQueuedPrompt(chat, promptId)) return;
  chat.removingQueuedPrompts ??= new Set();
  chat.removingQueuedPrompts.add(promptId);
  const wasConnecting = chat.detail.connecting_prompt_id === promptId;
  refreshQueueActions(chat, wasConnecting);
  try {
    await api.removeQueuedPrompt(chat.workspaceId, chat.chatId, promptId);
    chat.detail = withoutQueuedPrompt(chat.detail, promptId);
  } catch (err) {
    showToast(err.message, "error");
  } finally {
    chat.removingQueuedPrompts.delete(promptId);
    refreshQueueActions(chat, wasConnecting || chat.detail.connecting_prompt_id === promptId);
  }
}

// Hides a removed message until the next chat update confirms it. `queued_prompts` mirrors
// `queue_items` and must shrink with it, or its text-only fallback rows would show instead.
// Returns a copy: live updates build on the unchanged detail.
function withoutQueuedPrompt(detail, promptId) {
  const index = detail.queue_items?.findIndex((item) => item.id === promptId) ?? -1;
  if (index < 0) return detail;
  const others = (list) => list?.filter((_, i) => i !== index);
  return {
    ...detail,
    queue_items: others(detail.queue_items),
    queued_prompts: others(detail.queued_prompts),
    connecting_prompt_id:
      detail.connecting_prompt_id === promptId ? null : detail.connecting_prompt_id,
  };
}

// The "Connecting to agent…" prompt lives in the timeline, the rest of the queue in its strip.
function refreshQueueActions(chat, inTimeline) {
  if (state.openChat !== chat) return;
  if (inTimeline) renderChatTimelineOnly();
  else refreshQueueSlot(chat);
}

async function steerQueuedPromptFromChat(chat, promptId) {
  if (state.openChat !== chat || chat.sendingQueuedPrompt != null || chat.steeringQueuedPrompt != null) return;
  chat.steeringQueuedPrompt = promptId;
  // The steered message and the reply land at the end of the timeline: follow them.
  pinToBottom(
    state,
    document.getElementById("chat-timeline"),
    document.getElementById("chat-jump-bottom"),
  );
  refreshQueueSlot(chat);
  scrollChatToBottom(true);
  try {
    await api.steerQueuedPrompt(chat.workspaceId, chat.chatId, promptId);
  } catch (err) {
    showToast(err.message, "error");
  } finally {
    chat.steeringQueuedPrompt = null;
    refreshQueueSlot(chat);
  }
}

async function sendQueuedPromptFromChat(chat, promptId) {
  if (state.openChat !== chat || chat.sendingQueuedPrompt != null || chat.steeringQueuedPrompt != null) return;
  chat.sendingQueuedPrompt = promptId;
  refreshQueueSlot(chat);
  try {
    await api.sendQueuedPromptNow(chat.workspaceId, chat.chatId, promptId);
  } catch (err) {
    showToast(err.message, "error");
  } finally {
    chat.sendingQueuedPrompt = null;
    refreshQueueSlot(chat);
  }
}

function openQueuedPromptEditor(chat, item) {
  if (state.openChat !== chat) return;
  const originalText = item.text;
  const form = el("form", "sheet queue-edit-sheet");
  form.setAttribute("role", "dialog");
  form.setAttribute("aria-modal", "true");
  form.setAttribute("aria-label", "Edit queued message");
  form.append(el("div", "sheet-title", "Edit queued message"));

  const input = document.createElement("textarea");
  input.rows = 4;
  input.value = originalText;
  input.setAttribute("aria-label", "Message text");
  form.append(input);
  if (item.attachment_count) {
    form.append(el("div", "chat-card-meta", queuedAttachmentLabel(item.attachment_count)));
  }

  const error = el("p", "queue-edit-error");
  error.setAttribute("role", "alert");
  error.hidden = true;
  const actions = el("div", "confirm-actions");
  const cancel = el("button", "btn btn-secondary flex-1", "Cancel");
  cancel.type = "button";
  cancel.addEventListener("click", closeSheet);
  const save = el("button", "btn btn-primary flex-1", "Save");
  save.type = "submit";
  actions.append(cancel, save);
  form.append(error, actions);

  let saving = false;
  const updateSave = () => {
    const text = input.value.trim();
    save.disabled = saving || text === originalText || (!text && !item.attachment_count);
  };
  input.addEventListener("input", updateSave);
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (save.disabled || state.openChat !== chat) return;
    const text = input.value.trim();
    error.hidden = true;
    saving = true;
    input.readOnly = true;
    updateSave();
    try {
      await api.editQueuedPrompt(chat.workspaceId, chat.chatId, item.id, originalText, text);
      const current = chat.detail.queue_items?.find((queued) => queued.id === item.id);
      if (current?.text === originalText) current.text = text;
      refreshQueueSlot(chat);
      if (form.isConnected) closeSheet();
    } catch (err) {
      error.textContent = err.message;
      error.hidden = false;
    } finally {
      saving = false;
      input.readOnly = false;
      updateSave();
    }
  });

  updateSave();
  showSheet(form);
  input.focus();
}

/** "Plan for later" controller of the composer on screen, refreshed when host settings change. */
let composerPlan = null;
let composerImages = null; // Image attachments of the composer on screen.

function buildComposer(workspaceId, chatId, detail) {
  const form = el("form", "composer");
  const textarea = document.createElement("textarea");
  textarea.rows = 1;
  textarea.placeholder = "Message agent…";
  textarea.value = state.draftByChat.get(chatId) || "";

  const resize = () => {
    textarea.style.height = "auto";
    textarea.style.height = `${Math.min(textarea.scrollHeight, 140)}px`;
  };
  // Set when Send empties the field, cleared by the next input: only then can a whole text
  // appearing at once be dictation writing back what was just sent.
  let clearedBySend = false;
  textarea.addEventListener("input", () => {
    // iOS dictation writes its final transcript back after Send cleared the field: drop it.
    if (
      clearedBySend &&
      isRefillOfSent(state.lastSentByChat.get(chatId), textarea.value, Date.now())
    ) {
      textarea.value = "";
    }
    clearedBySend = false;
    if (textarea.value) state.draftByChat.set(chatId, textarea.value);
    else state.draftByChat.delete(chatId);
    resize();
  });
  textarea.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      form.requestSubmit();
    }
  });

  const cancelBtn = el("button", "btn btn-danger", "Stop");
  cancelBtn.id = "composer-cancel-btn";
  cancelBtn.type = "button";
  cancelBtn.hidden =
    !isBusyState(detail.summary.run_state) &&
    detail.summary.usage_limit_continue_at_secs == null;
  cancelBtn.addEventListener("click", async () => {
    await api.cancelTurn(workspaceId, chatId).catch((err) => showToast(err.message, "error"));
  });

  const sendBtn = el("button", "btn btn-primary", "Send");
  sendBtn.type = "submit";
  const plan = attachPlanToolbar(form, textarea, sendBtn, () => state.me?.planned_messages === true);
  composerPlan = plan;
  const images = (composerImages = attachImagePicker(form, textarea, chatId, detail, showToast));

  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const prompt = textarea.value.trim();
    const attached = images.images();
    if (!prompt && attached.length === 0) return;
    const planning = plan.isOpen();
    const sendAtSecs = plan.sendAtSecs();
    const blocked = sendBlockedReason(planning, sendAtSecs, attached.length, images.supported());
    if (blocked) return showToast(blocked, "error");
    textarea.value = "";
    clearedBySend = true;
    state.draftByChat.delete(chatId);
    resize();
    images.clear();
    const deliver = async () => {
      state.chatAutoScroll = !planning;
      if (!planning) state.lastSentByChat.set(chatId, { text: prompt, at: Date.now() });
      if (planning) {
        await api.schedulePrompt(workspaceId, chatId, prompt, sendAtSecs);
        plan.close();
        showToast(`Planned for ${formatScheduledSendAt(sendAtSecs)}`, "turn_completed");
      } else {
        const requestId = newRequestId();
        const payload = imagesPayload(attached);
        await sendWithRetry(() => api.sendPrompt(workspaceId, chatId, prompt, payload, requestId));
      }
    };
    const restore = (err) => {
      clearedBySend = false;
      if (!textarea.value) {
        state.draftByChat.set(chatId, prompt);
        textarea.value = prompt;
        resize();
      }
      images.restore(attached);
      if (!err) return;
      const unanswered = isUnanswered(err);
      // Refused for sure: sending it again is no repeat. Unanswered: it may have arrived.
      if (!unanswered && state.lastSentByChat.get(chatId)?.text === prompt) {
        state.lastSentByChat.delete(chatId);
      }
      showToast(
        unanswered ? "No answer from CresoEdit. Check the chat before you send it again." : err.message,
        "error",
      );
    };
    if (!planning && isLikelyRepeat(state.lastSentByChat.get(chatId), prompt, Date.now())) {
      // Keep the message in the field until it is confirmed: Cancel simply leaves it there.
      restore(null);
      openConfirmSheet({
        title: "Send again?",
        message: "You sent almost the same message to this chat a moment ago.",
        confirmLabel: "Send again",
        onConfirm: async () => {
          if (textarea.value.trim() === prompt) {
            textarea.value = "";
            clearedBySend = true;
            state.draftByChat.delete(chatId);
            resize();
            images.clear();
          }
          try {
            await deliver();
          } catch (err) {
            restore(err);
          }
        },
      });
      return;
    }
    try {
      await deliver();
    } catch (err) {
      restore(err);
    }
  });

  form.append(textarea, cancelBtn, sendBtn);
  queueMicrotask(resize);
  return form;
}

function openOptionsSheet(workspaceId, chatId, detail) {
  const sheet = el("div", "sheet");
  const header = el("div", "sheet-header");
  header.append(el("div", "sheet-title", "Model & Runtime Options"));
  const closeBtn = el("button", "icon-btn", "✕");
  closeBtn.addEventListener("click", closeSheet);
  header.append(closeBtn);
  sheet.append(header);

  const options = detail.config_options || [];
  let hasModel = false;
  let hasThinking = false;

  for (const opt of options) {
    const choices = opt.choices || opt.options || [];
    if (choices.length === 0) continue;
    if (isModelOption(opt)) hasModel = true;
    if (isThoughtOption(opt)) hasThinking = true;

    const optLabel = opt.label || opt.name || opt.id;
    const sel = buildSelect(
      choices.map((choice) => ({
        value: choice.value,
        label: choice.label || choice.name || choice.value,
      })),
      opt.current_value,
    );
    sel.addEventListener("change", () => setChatOption(workspaceId, chatId, opt.id, sel.value, optLabel));
    sheet.append(selectField(optLabel, sel));
  }

  if (!hasModel && detail.models && detail.models.length > 0) {
    hasModel = true;
    const sel = buildSelect(
      detail.models.map((m) => ({ value: m.id, label: m.display_name || m.name || m.id })),
      detail.summary.selected_model,
    );
    sel.addEventListener("change", () => setChatOption(workspaceId, chatId, "model", sel.value, "Model"));
    sheet.append(selectField("Model", sel));
  }

  // A chat that has not connected yet reports nothing (or only a level picked here before):
  // offer the host's known lists instead. A connected chat without levels has none to offer.
  const reported = reportsOptions(options, detail.models);
  const dormant = !reported && ["idle", "error"].includes(detail.summary.run_state);
  const needThinking = !hasThinking && dormant;
  if (!hasModel || needThinking) {
    const slot = el("div", "sheet-fields");
    slot.append(el("div", "empty-state", "Loading models…"));
    sheet.append(slot);
    fillCatalogOptions(slot, workspaceId, chatId, detail, !hasModel, needThinking);
  }

  showSheet(sheet);
}

async function setChatOption(workspaceId, chatId, optionId, value, label) {
  try {
    await api.setConfigOption(workspaceId, chatId, optionId, value);
    showToast(`Updated ${label}`, "turn_completed");
  } catch (err) {
    showToast(err.message, "error");
  }
}

/** Model and thinking dropdowns from the host's model list for a chat that reports none. */
async function fillCatalogOptions(slot, workspaceId, chatId, detail, needModel, needThinking) {
  let catalog;
  try {
    catalog = await api.providerModels(workspaceId, detail.summary.provider);
  } catch (err) {
    if (slot.isConnected) {
      slot.replaceChildren(el("div", "empty-state", `Could not load the models: ${err.message}`));
    }
    return;
  }
  if (!slot.isConnected) return;
  slot.replaceChildren();

  let model = detail.summary.selected_model || "";
  if (needModel && catalog.models.length > 0) {
    const entries = catalog.models.map((m) => ({ value: m.id, label: m.label }));
    if (model && !entries.some((e) => e.value === model)) {
      entries.unshift({ value: model, label: model });
    }
    if (!model) entries.unshift({ value: "", label: "Default", disabled: true });
    const sel = buildSelect(entries, model);
    sel.addEventListener("change", () => {
      model = sel.value;
      setChatOption(workspaceId, chatId, "model", model, "Model");
      renderThinking();
    });
    slot.append(selectField("Model", sel));
  }

  const thinkingField = el("div", "sheet-fields");
  slot.append(thinkingField);
  const renderThinking = () => {
    thinkingField.replaceChildren();
    const levels = needThinking ? thinkingLevels(catalog, model) : [];
    thinkingField.hidden = levels.length === 0;
    if (levels.length === 0) return;
    const current = pickThinking(levels, null, catalog.preferred_thinking);
    const entries = levels.map((level, idx) => ({ value: String(idx), label: level.label }));
    if (current < 0) entries.unshift({ value: "", label: "Default", disabled: true });
    const sel = buildSelect(entries, current < 0 ? "" : String(current));
    sel.addEventListener("change", () => {
      const level = levels[Number(sel.value)];
      if (level) setChatOption(workspaceId, chatId, level.option, level.value, "Thinking");
    });
    thinkingField.append(selectField("Thinking", sel));
  };
  renderThinking();

  if (slot.closest(".sheet")?.querySelector("select") == null) {
    slot.replaceChildren(el("div", "empty-state", "The provider reported no models or options."));
  }
}

async function openNewChatSheet(workspaceId) {
  await loadWorkspaceData(workspaceId);
  const wsData = state.chatsByWs.get(workspaceId) || { providers: [] };
  const providers = wsData.providers || [];
  const installedProviders = providers.filter((p) => p.installed);

  const sheet = el("form", "sheet");
  const header = el("div", "sheet-header");
  header.append(el("div", "sheet-title", "New Agent Chat"));
  const closeBtn = el("button", "icon-btn", "✕");
  closeBtn.type = "button";
  closeBtn.addEventListener("click", closeSheet);
  header.append(closeBtn);
  sheet.append(header);

  if (installedProviders.length === 0) {
    sheet.append(
      el(
        "div",
        "empty-state",
        "No installed and enabled agent CLIs found. Check Settings → Providers in CresoEdit.",
      ),
    );
    showSheet(sheet);
    return;
  }

  const saved = loadChoice(workspaceId);
  const provSelect = buildSelect(
    installedProviders.map((p) => ({ value: p.provider, label: p.display_name })),
    pickProvider(installedProviders, saved),
  );
  const profSelect = buildSelect([], "");
  const modelSelect = buildSelect([], "");
  const modelLabel = selectField("Model", modelSelect);
  const modelHint = el("span", "field-hint", "Loading models…");
  modelLabel.append(modelHint);
  const thinkingSelect = buildSelect([], "");
  const thinkingLabel = selectField("Thinking", thinkingSelect);

  const promptLabel = el("label", "field-label", "First message (optional)");
  const promptInput = document.createElement("textarea");
  promptInput.className = "textarea-input";
  promptInput.rows = 3;
  promptInput.placeholder = "What should the agent work on?";
  promptLabel.append(promptInput);

  // Lists of the selected provider (`null` until the host answered) and its thinking levels.
  let catalog = null;
  let levels = [];
  let touched = false;
  let request = 0;

  const syncThinking = (wanted) => {
    // "Default" starts the desktop's preferred model, so offer that model's levels.
    levels = thinkingLevels(catalog, modelSelect.value || catalog?.preferred_model || "");
    const pick = pickThinking(levels, wanted, catalog?.preferred_thinking);
    fillSelect(
      thinkingSelect,
      [{ value: "", label: "Default" }, ...levels.map((l, idx) => ({ value: String(idx), label: l.label }))],
      pick < 0 ? "" : String(pick),
    );
    thinkingLabel.hidden = levels.length === 0;
  };

  const syncModels = (wanted) => {
    const provider = installedProviders.find((p) => p.provider === provSelect.value);
    const preferred = catalog ? catalog.preferred_model : provider?.default_model;
    const models = catalog && catalog.models.length > 0 ? catalog.models : null;
    const entries = [{ value: "", label: "Default" }];
    for (const m of models || (preferred ? [{ id: preferred, label: preferred }] : [])) {
      entries.push({ value: m.id, label: m.label });
    }
    fillSelect(modelSelect, entries, pickModel(models, wanted, preferred || null));
    syncThinking(wanted);
  };

  /** What the sheet shows now, in the shape that is remembered. */
  const currentChoice = () => {
    const level = levels[Number(thinkingSelect.value)];
    return {
      model_id: modelSelect.value || null,
      thinking: thinkingSelect.value && level ? { option: level.option, value: level.value } : null,
    };
  };

  const syncProviderFields = async () => {
    const provider = provSelect.value;
    const remembered = saved.byProvider?.[provider];
    const profiles = installedProviders.find((p) => p.provider === provider)?.profiles || [];
    const profileList = profiles.length > 0 ? profiles : [{ id: null, label: "Default" }];
    fillSelect(
      profSelect,
      profileList.map((prof) => ({ value: prof.id || "", label: prof.label })),
      pickProfile(profileList, remembered),
    );
    catalog = null;
    touched = false;
    syncModels(remembered);
    modelHint.hidden = false;
    const mine = ++request;
    let loaded = null;
    try {
      loaded = await api.providerModels(workspaceId, provider);
    } catch {
      // Unavailable: the sheet keeps working with the provider default.
    }
    if (mine !== request || !sheet.isConnected) return;
    modelHint.hidden = true;
    if (!loaded) return;
    catalog = loaded;
    syncModels(touched ? currentChoice() : remembered);
  };
  provSelect.addEventListener("change", syncProviderFields);
  modelSelect.addEventListener("change", () => {
    touched = true;
    syncThinking(currentChoice());
  });
  thinkingSelect.addEventListener("change", () => {
    touched = true;
  });
  syncProviderFields();

  const submit = el("button", "btn btn-primary", "Start Chat");
  submit.type = "submit";

  sheet.addEventListener("submit", async (e) => {
    e.preventDefault();
    submit.disabled = true;
    const provider = provSelect.value;
    const choice = currentChoice();
    try {
      state.pendingOpenNewChatWs = workspaceId;
      await api.createChat(workspaceId, {
        provider,
        profile_id: profSelect.value || null,
        model_id: choice.model_id,
        thinking: choice.thinking,
        initial_prompt: promptInput.value.trim() || null,
      });
      // Remember only what could be picked: an unknown list keeps the earlier model/level.
      const picked = { profile_id: profSelect.value || null };
      if (catalog?.models.length > 0 || touched) picked.model_id = choice.model_id;
      if (levels.length > 0) picked.thinking = choice.thinking;
      saveChoice(workspaceId, provider, picked);
      closeSheet();
      showToast("Starting new chat…", "turn_completed");
    } catch (err) {
      state.pendingOpenNewChatWs = null;
      submit.disabled = false;
      showToast(err.message, "error");
    }
  });

  sheet.append(
    selectField("Provider", provSelect),
    selectField("Account Profile", profSelect),
    modelLabel,
    thinkingLabel,
    promptLabel,
    submit,
  );
  showSheet(sheet);
}

function buildSelect(entries, selected) {
  const sel = document.createElement("select");
  sel.className = "select-input";
  fillSelect(sel, entries, selected);
  return sel;
}

/** Replaces the options of `sel` with `entries` (`{ value, label, disabled? }`). */
function fillSelect(sel, entries, selected) {
  sel.replaceChildren();
  for (const entry of entries) {
    const o = document.createElement("option");
    o.value = entry.value;
    o.textContent = entry.label;
    o.disabled = Boolean(entry.disabled);
    o.selected = entry.value === selected;
    sel.append(o);
  }
}

function selectField(text, sel) {
  const label = el("label", "field-label", text);
  label.append(wrapSelect(sel));
  return label;
}

/** Shows a sheet; one with typed text keeps it when the page behind is tapped. */
function showSheet(sheetEl, { closeOnBackdrop = true } = {}) {
  sheetRoot.replaceChildren();
  const backdrop = el("div", "sheet-backdrop");
  backdrop.addEventListener("click", (e) => {
    if (closeOnBackdrop && e.target === backdrop) closeSheet();
  });
  backdrop.append(sheetEl);
  sheetRoot.append(backdrop);
}

function closeSheet() {
  sheetRoot.replaceChildren();
}

function buildConnDot() {
  const dot = el("span", `conn-dot ${state.connStatus}`);
  dot.id = "conn-dot";
  dot.title = `Connection: ${state.connStatus}`;
  return dot;
}

function updateConnDot() {
  const dot = document.getElementById("conn-dot");
  if (dot) {
    dot.className = `conn-dot ${state.connStatus}`;
    dot.title = `Connection: ${state.connStatus}`;
  }
}

function buildRunStatePill(summary, needsApproval) {
  const { kind, label } = runStatus(summary, needsApproval);
  const pill = el("span", `status-pill ${kind}`);
  pill.append(el("span", "status-dot"), el("span", "", label));
  return pill;
}

function isBusyState(runState) {
  return (
    runState === "working" ||
    runState === "connecting" ||
    runState === "waiting_for_approval"
  );
}

function scrollChatToBottom(immediate) {
  requestAnimationFrame(() => {
    const timeline = document.getElementById("chat-timeline");
    if (!timeline) return;
    timeline.scrollTo({
      top: timeline.scrollHeight,
      behavior: immediate ? "auto" : "smooth",
    });
    state.lastChatScrollTop = timeline.scrollTop;
  });
}

function showToast(message, kind = "", onClick = null) {
  const toast = el("div", `toast ${kind}`, message);
  if (onClick) {
    toast.addEventListener("click", () => {
      toast.remove();
      onClick();
    });
  }
  toastRoot.append(toast);
  setTimeout(() => toast.remove(), kind === "approval" ? 8000 : 4000);
}

async function toggleAlerts() {
  if (!state.alertsEnabled) {
    if ("Notification" in window && Notification.permission === "default") {
      await Notification.requestPermission().catch(() => {});
    }
    state.alertsEnabled = true;
    savePreference("creso_remote_alerts", "1");
    showToast("In-app alerts enabled", "turn_completed");
  } else {
    state.alertsEnabled = false;
    savePreference("creso_remote_alerts", "0");
    showToast("In-app alerts muted");
  }
}

function maybeNotifyBrowser(ev) {
  if (!state.alertsEnabled) return;
  if ("vibrate" in navigator) {
    navigator.vibrate(ev.kind === "approval" ? [140, 80, 140] : 80);
  }
  if ("Notification" in window && Notification.permission === "granted" && document.hidden) {
    const n = new Notification(`${ev.workspace_name} · ${ev.chat_title}`, {
      body: ev.message,
      icon: "/icon-192.png",
    });
    n.addEventListener("click", () => {
      window.focus();
      openChatView(ev.workspace_id, ev.chat_id);
    });
  }
}

function loadStoredTheme(key) {
  try {
    return JSON.parse(readPreference(key) || "null");
  } catch {
    return null;
  }
}

/** Fills the Appearance field in place, so picking a theme keeps the list's scroll position. */
function fillAppearance(field, showList) {
  field.replaceChildren(document.createTextNode("Appearance"));
  const seg = el("div", "segmented");
  const modes = [
    { id: "desktop", label: "Desktop" },
    { id: "system", label: "System" },
    { id: "theme", label: "Choose" },
  ];
  for (const m of modes) {
    const active = m.id === "theme" ? showList : state.themeMode === m.id && !showList;
    const btn = el("button", `segmented-btn${active ? " active" : ""}`, m.label);
    btn.addEventListener("click", () => {
      if (m.id === "theme") {
        // A theme picked before applies again right away; otherwise wait for a pick.
        if (state.chosenTheme) setThemeMode("theme");
        loadThemeList(field);
      } else {
        setThemeMode(m.id);
      }
      fillAppearance(field, m.id === "theme");
    });
    seg.append(btn);
  }
  field.append(seg);
  if (!showList) return;
  if (state.themeList === null) loadThemeList(field);
  field.append(
    buildThemePicker(state.themeList, {
      chosenId: state.themeMode === "theme" ? state.chosenTheme?.id : null,
      desktopId: state.hostTheme?.id,
      onPick: (theme) => {
        state.chosenTheme = theme;
        savePreference("creso_remote_chosen_theme", JSON.stringify(theme));
        setThemeMode("theme");
        fillAppearance(field, true);
      },
    }),
  );
}

/** Fetches the desktop's theme list once per page load and redraws the open list. */
function loadThemeList(field) {
  if (state.themeListLoading) return;
  state.themeListLoading = true;
  api
    .themes()
    .then((res) => {
      state.themeList = res.themes || [];
      const fresh = refreshChosenTheme(state.chosenTheme, state.themeList);
      if (fresh !== state.chosenTheme) {
        state.chosenTheme = fresh;
        savePreference("creso_remote_chosen_theme", JSON.stringify(fresh));
        if (state.themeMode === "theme") applyEffectiveTheme();
      }
    })
    .catch(() => {
      state.themeList = [];
    })
    .finally(() => {
      state.themeListLoading = false;
      if (field.isConnected && field.querySelector(".theme-picker")) fillAppearance(field, true);
    });
}

/** Stores the desktop's theme colors (absent on older hosts) and repaints in Desktop mode. */
function setHostTheme(theme) {
  if (!theme) return;
  state.hostTheme = theme;
  savePreference("creso_remote_host_theme", JSON.stringify(theme));
  if (state.themeMode === "desktop") applyEffectiveTheme();
}

function setThemeMode(mode) {
  state.themeMode = mode;
  savePreference(THEME_MODE_KEY, mode);
  applyEffectiveTheme();
}

function applyEffectiveTheme() {
  const look = resolveAppearance(
    state.themeMode,
    state.hostTheme,
    state.chosenTheme,
    systemColorQuery.matches,
  );
  const root = document.documentElement;
  root.setAttribute("data-theme", look.scheme);
  for (const name of THEME_VARIABLES) {
    if (look.variables) root.style.setProperty(name, look.variables[name]);
    else root.style.removeProperty(name);
  }
  const meta = document.querySelector('meta[name="theme-color"]');
  if (meta) meta.setAttribute("content", look.barColor);
}

function defaultDeviceLabel() {
  const ua = navigator.userAgent || "";
  if (/Android/i.test(ua)) return "Android Phone";
  if (/iPhone/i.test(ua)) return "iPhone";
  if (/iPad/i.test(ua)) return "iPad";
  if (/Macintosh/i.test(ua)) return "Mac Browser";
  return "Mobile Browser";
}

function registerServiceWorker() {
  if ("serviceWorker" in navigator) {
    navigator.serviceWorker.register("/sw.js").catch(() => {});
  }
}

function svgIcon(name, className = "ui-icon") {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "2");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("class", className);

  const add = (tag, attrs) => {
    const node = document.createElementNS(ns, tag);
    for (const [k, v] of Object.entries(attrs)) node.setAttribute(k, v);
    svg.appendChild(node);
  };

  if (name === "settings") {
    add("circle", { cx: "12", cy: "12", r: "3" });
    add("path", {
      d: "M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z",
    });
  } else if (name === "chat") {
    add("path", { d: "M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z" });
  } else if (name === "archive") {
    add("rect", { x: "2", y: "4", width: "20", height: "5", rx: "1" });
    add("path", { d: "M4 9v9a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9" });
    add("path", { d: "M10 13h4" });
  } else if (name === "bookmark") {
    add("path", { d: "M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z" });
  } else if (name === "git") {
    add("line", { x1: "6", y1: "3", x2: "6", y2: "15" });
    add("circle", { cx: "18", cy: "6", r: "3" });
    add("circle", { cx: "6", cy: "18", r: "3" });
    add("path", { d: "M18 9a9 9 0 0 1-9 9" });
  } else if (name === "sliders") {
    add("line", { x1: "4", y1: "21", x2: "4", y2: "14" });
    add("line", { x1: "4", y1: "10", x2: "4", y2: "3" });
    add("line", { x1: "12", y1: "21", x2: "12", y2: "12" });
    add("line", { x1: "12", y1: "8", x2: "12", y2: "3" });
    add("line", { x1: "20", y1: "21", x2: "20", y2: "16" });
    add("line", { x1: "20", y1: "12", x2: "20", y2: "3" });
    add("line", { x1: "1", y1: "14", x2: "7", y2: "14" });
    add("line", { x1: "9", y1: "8", x2: "15", y2: "8" });
    add("line", { x1: "17", y1: "16", x2: "23", y2: "16" });
  } else if (name === "pilot") {
    add("polygon", { points: "6 4 20 12 6 20 6 4" });
  } else if (name === "routines") {
    add("rect", { x: "3", y: "4", width: "18", height: "17", rx: "2" });
    add("path", { d: "M16 2v4M8 2v4M3 10h18" });
    add("path", { d: "M12 14v3l2 1" });
  } else if (name === "plus") {
    add("line", { x1: "12", y1: "5", x2: "12", y2: "19" });
    add("line", { x1: "5", y1: "12", x2: "19", y2: "12" });
  } else if (name === "usage") {
    add("path", { d: "M4.9 19a10 10 0 1 1 14.2 0" });
    add("path", { d: "M12 14l4-5" });
  } else if (name === "chevron-left") {
    add("polyline", { points: "15 18 9 12 15 6" });
  }
  return svg;
}

function wrapSelect(selectEl) {
  const wrap = el("div", "select-wrap");
  const chevron = el("span", "select-chevron", "▾");
  chevron.setAttribute("aria-hidden", "true");
  wrap.append(selectEl, chevron);
  return wrap;
}

function el(tag, className = "", text = "") {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text) node.textContent = text;
  return node;
}
