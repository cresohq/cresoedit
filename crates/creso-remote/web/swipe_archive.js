// Swipe a chat card to the left to archive it, like a mail in a phone's inbox: a short swipe
// reveals the button, a long one archives at once. Mouse users archive from the open chat.
// Listeners beyond the card's own `pointerdown` exist only during a gesture or while a row is open.

/** Width in px of the revealed button. */
export const ACTION_WIDTH = 88;
/** Travel in px before a touch counts as a swipe (or as a scroll). */
const SLOP_PX = 8;
/** Speed in px/ms above which a flick decides, however short it was. */
const FLICK_SPEED = 0.4;
/** Share of the card's width after which letting go archives at once. */
const COMMIT_SHARE = 0.55;
/** Matches the transition in `styles.css`. */
const SLIDE_MS = 200;

/** Whether a touch that moved by `dx`/`dy` is a `"swipe"`, a `"scroll"`, or still undecided (`null`). */
export function gestureKind(dx, dy, isOpen) {
  if (Math.max(Math.abs(dx), Math.abs(dy)) < SLOP_PX) return null;
  if (Math.abs(dx) <= Math.abs(dy)) return "scroll";
  // A closed row has nothing to reveal on its left side.
  return dx < 0 || isOpen ? "swipe" : "scroll";
}

/** How far the card is moved to the left, within the card's width. */
export function revealFor(startReveal, dx, width) {
  return Math.min(width, Math.max(0, startReveal - dx));
}

/** Whether letting go at `reveal` archives without another tap. */
export function commits(reveal, width) {
  return reveal > ACTION_WIDTH && reveal >= width * COMMIT_SHARE;
}

/** State after letting go: `"commit"`, `"open"`, or `"closed"`. `velocity` is px/ms, negative = left. */
export function settle(reveal, width, velocity) {
  if (velocity > FLICK_SPEED) return "closed";
  if (commits(reveal, width)) return "commit";
  if (velocity < -FLICK_SPEED && reveal > 0) return "open";
  return reveal >= ACTION_WIDTH / 2 ? "open" : "closed";
}

/** Whether archiving `chat` would stop something, so the user is asked first. */
export function archiveNeedsConfirm(chat) {
  return (
    ["working", "connecting", "waiting_for_approval"].includes(chat.run_state) ||
    Boolean(chat.has_pending_permission || chat.has_pending_plan) ||
    chat.background_task_count > 0 ||
    chat.background_wakeup != null ||
    chat.usage_limit_continue_at_secs != null
  );
}

// The open row survives list rebuilds through its key. `close` belongs to its current elements.
let openRow = null; // { key, row, close }
let dragging = false; // also while an archived card slides out
let deferredRender = null;

/**
 * Holds back a list rebuild while a finger moves a card (live updates would replace the card
 * under it). Returns `true` when `render` was put off; it then runs once after the gesture.
 */
export function deferWhileSwiping(render) {
  if (dragging) deferredRender = render;
  return dragging;
}

function endDrag() {
  dragging = false;
  const render = deferredRender;
  deferredRender = null;
  render?.();
}

function closeOnOutsideTouch(event) {
  if (openRow && !openRow.row.contains(event.target)) openRow.close();
}

function setOpenRow(next) {
  openRow = next;
  if (next) document.addEventListener("pointerdown", closeOnOutsideTouch, true);
  else document.removeEventListener("pointerdown", closeOnOutsideTouch, true);
}

/**
 * Wraps `card` in a row that can be swiped to the left. `key` identifies the chat, `icon` is the
 * button's icon, `confirmFirst` keeps the card in place because `onArchive` asks first.
 */
export function swipeToArchive(card, { key, icon, confirmFirst, onArchive }) {
  const row = document.createElement("div");
  row.className = "swipe-row";
  const action = document.createElement("button");
  action.className = "swipe-action";
  const label = document.createElement("span");
  label.textContent = "Archive";
  action.append(icon, label);
  row.append(action, card);

  let reveal = 0;
  let suppressClick = false;

  const show = (px) => {
    reveal = px;
    row.classList.toggle("revealed", px > 0);
    card.style.transform = px > 0 ? `translateX(${-px}px)` : "";
    action.style.width = `${px}px`;
  };
  const close = () => {
    if (openRow?.row === row) setOpenRow(null);
    show(0);
  };
  const open = () => {
    if (openRow && openRow.row !== row) openRow.close();
    setOpenRow({ key, row, close });
    show(ACTION_WIDTH);
  };
  const archive = () => {
    if (confirmFirst) {
      close();
      onArchive();
      return;
    }
    if (openRow?.row === row) setOpenRow(null);
    // Hold back rebuilds until the chat is gone, or the card would flash up again.
    dragging = true;
    show(row.offsetWidth);
    setTimeout(() => {
      endDrag();
      onArchive();
    }, SLIDE_MS);
  };

  action.addEventListener("click", archive);
  // Capture phase: runs before the card's own click handler that opens the chat.
  row.addEventListener(
    "click",
    (event) => {
      if (action.contains(event.target)) return;
      if (!suppressClick && reveal === 0) return;
      event.stopPropagation();
      event.preventDefault();
      if (!suppressClick) close();
      suppressClick = false;
    },
    true,
  );

  card.addEventListener("pointerdown", (down) => {
    suppressClick = false;
    if (down.pointerType === "mouse" || !down.isPrimary || dragging) return;
    const startReveal = reveal;
    const width = row.offsetWidth;
    let swiping = false;
    let last = { x: down.clientX, t: down.timeStamp };
    let velocity = 0;

    const stop = () => {
      document.removeEventListener("pointermove", move);
      document.removeEventListener("pointerup", up);
      document.removeEventListener("pointercancel", cancel);
      row.classList.remove("dragging", "commit");
    };
    const move = (event) => {
      if (event.pointerId !== down.pointerId) return;
      const dx = event.clientX - down.clientX;
      if (!swiping) {
        // A live update may have replaced this card since the touch began.
        const kind = row.isConnected
          ? gestureKind(dx, event.clientY - down.clientY, startReveal > 0)
          : "scroll";
        if (kind === "scroll") stop();
        if (kind !== "swipe") return;
        swiping = true;
        dragging = true;
        suppressClick = true;
        row.classList.add("dragging");
      }
      const elapsed = event.timeStamp - last.t;
      if (elapsed > 0) velocity = (event.clientX - last.x) / elapsed;
      last = { x: event.clientX, t: event.timeStamp };
      show(revealFor(startReveal, dx, width));
      row.classList.toggle("commit", commits(reveal, width));
    };
    const finish = (decide) => {
      stop();
      if (!swiping) return;
      const next = decide();
      if (next === "commit" && !confirmFirst) {
        archive();
        return;
      }
      if (next === "commit") archive();
      else if (next === "open") open();
      else close();
      endDrag();
    };
    const up = (event) => {
      if (event.pointerId !== down.pointerId) return;
      // A finger that rested before lifting is not a flick.
      const speed = event.timeStamp - last.t > 80 ? 0 : velocity;
      finish(() => settle(reveal, width, speed));
    };
    const cancel = (event) => {
      if (event.pointerId === down.pointerId) finish(() => (startReveal > 0 ? "open" : "closed"));
    };
    document.addEventListener("pointermove", move);
    document.addEventListener("pointerup", up);
    document.addEventListener("pointercancel", cancel);
  });

  if (openRow?.key === key) open();
  return row;
}
