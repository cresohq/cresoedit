// Full-screen viewer for timeline image thumbnails: fitted on a dark backdrop, pinch to zoom,
// swipe or arrows between a message's images. Nothing exists until a thumbnail is tapped; the
// viewer's DOM and its key listener are removed again on close.

export const ZOOM = Object.freeze({ min: 1, max: 5 });
/** Horizontal travel in px that counts as a swipe to the next/previous image. */
export const SWIPE_PX = 50;

/** Index after stepping `delta` from `index` among `count` images, staying in range. */
export function stepIndex(index, delta, count) {
  if (count <= 0) return 0;
  return Math.min(count - 1, Math.max(0, index + delta));
}

/** `"2 / 3"` for several images, empty for one. */
export function counterLabel(index, count) {
  return count > 1 ? `${index + 1} / ${count}` : "";
}

/** Image step of a finished one-finger swipe: `1` (next), `-1` (previous), or `0`. */
export function swipeStep(dx, dy, threshold = SWIPE_PX) {
  if (Math.abs(dx) < threshold || Math.abs(dx) <= Math.abs(dy)) return 0;
  return dx < 0 ? 1 : -1;
}

/** Offset along one axis that keeps a `scaled`-sized image covering its `view`-sized slot. */
export function clampOffset(offset, scaled, view) {
  const limit = Math.max(0, (scaled - view) / 2);
  return Math.min(limit, Math.max(-limit, offset));
}

/**
 * Zoom and pan while pinching. `start` holds the scale `s`, offset `x`/`y`, finger midpoint `mid`,
 * and finger distance `dist` at pinch start; `now` the current `mid` and `dist`; `center` is the
 * image's untransformed center. The point that was under the fingers stays under them.
 */
export function pinchTransform(start, now, center, limits = ZOOM) {
  const ratio = start.dist > 0 ? now.dist / start.dist : 1;
  const s = Math.min(limits.max, Math.max(limits.min, start.s * ratio));
  const localX = (start.mid.x - center.x - start.x) / start.s;
  const localY = (start.mid.y - center.y - start.y) / start.s;
  return { s, x: now.mid.x - center.x - s * localX, y: now.mid.y - center.y - s * localY };
}

function el(tag, className, text = "") {
  const node = document.createElement(tag);
  node.className = className;
  if (text) node.textContent = text;
  return node;
}

function button(className, text, label) {
  const node = el("button", className, text);
  node.type = "button";
  node.setAttribute("aria-label", label);
  return node;
}

const distance = (a, b) => Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY);
const midpoint = (a, b) => ({ x: (a.clientX + b.clientX) / 2, y: (a.clientY + b.clientY) / 2 });

/**
 * Opens the viewer on `images[index]` (`{ src, label }`). Focus goes back to `returnFocus` on
 * close without scrolling the chat.
 */
export function openImageViewer(images, index, returnFocus = null) {
  if (images.length === 0) return;
  let current = stepIndex(index, 0, images.length);
  let view = { s: 1, x: 0, y: 0 };
  let gesture = null;
  let moved = false;

  const root = el("div", "image-viewer");
  root.setAttribute("role", "dialog");
  root.setAttribute("aria-modal", "true");
  const img = el("img", "image-viewer-img");
  img.decoding = "async";
  img.draggable = false;
  const close = button("image-viewer-close", "✕", "Close image");
  const counter = el("div", "image-viewer-counter");
  const prev = button("image-viewer-nav is-prev", "‹", "Previous image");
  const next = button("image-viewer-nav is-next", "›", "Next image");
  root.append(img, close, counter);
  if (images.length > 1) root.append(prev, next);

  const apply = () => {
    img.style.transform = view.s === 1 ? "" : `translate(${view.x}px, ${view.y}px) scale(${view.s})`;
  };
  const show = (target) => {
    current = stepIndex(target, 0, images.length);
    const image = images[current];
    img.src = image.src;
    img.alt = image.label || "Image";
    root.setAttribute("aria-label", image.label || "Image");
    counter.textContent = counterLabel(current, images.length);
    prev.disabled = current === 0;
    next.disabled = current === images.length - 1;
    view = { s: 1, x: 0, y: 0 };
    apply();
  };
  const go = (delta) => {
    const target = stepIndex(current, delta, images.length);
    if (target !== current) show(target);
  };
  const clamp = () => {
    const box = img.getBoundingClientRect();
    // The bounding box already includes the zoom.
    view.x = clampOffset(view.x, box.width, root.clientWidth);
    view.y = clampOffset(view.y, box.height, root.clientHeight);
    apply();
  };
  const imageCenter = () => {
    const box = img.getBoundingClientRect();
    return { x: box.left + box.width / 2 - view.x, y: box.top + box.height / 2 - view.y };
  };

  const onKey = (event) => {
    if (event.key === "Escape") dismiss();
    else if (event.key === "ArrowLeft") go(-1);
    else if (event.key === "ArrowRight") go(1);
    else return;
    event.preventDefault();
  };
  function dismiss() {
    document.removeEventListener("keydown", onKey);
    root.remove();
    returnFocus?.focus?.({ preventScroll: true });
  }

  root.addEventListener("touchstart", (event) => {
    const [a, b] = event.touches;
    if (event.touches.length === 1) moved = false;
    if (b) {
      gesture = { kind: "pinch", start: { ...view, mid: midpoint(a, b), dist: distance(a, b) }, center: imageCenter() };
    } else if (a) {
      gesture = { kind: view.s > 1 ? "pan" : "swipe", x0: a.clientX, y0: a.clientY, start: { ...view } };
    }
  }, { passive: true });
  root.addEventListener("touchmove", (event) => {
    const [a, b] = event.touches;
    if (!gesture || !a) return;
    event.preventDefault();
    moved = true;
    if (gesture.kind === "pinch" && b) {
      view = pinchTransform(gesture.start, { mid: midpoint(a, b), dist: distance(a, b) }, gesture.center);
      apply();
    } else if (gesture.kind === "pan") {
      view = { ...view, x: gesture.start.x + a.clientX - gesture.x0, y: gesture.start.y + a.clientY - gesture.y0 };
      apply();
    }
  }, { passive: false });
  root.addEventListener("touchend", (event) => {
    if (!gesture) return;
    const touch = event.changedTouches[0];
    if (gesture.kind === "swipe" && touch && event.touches.length === 0) {
      go(swipeStep(touch.clientX - gesture.x0, touch.clientY - gesture.y0));
    }
    if (event.touches.length === 0) {
      gesture = null;
      if (view.s <= 1.01) view = { s: 1, x: 0, y: 0 };
      clamp();
    }
  });
  root.addEventListener("click", (event) => {
    // A pinch or swipe that ends on the backdrop must not close the viewer.
    if (moved) return;
    if (event.target === root) dismiss();
  });
  close.addEventListener("click", dismiss);
  prev.addEventListener("click", () => go(-1));
  next.addEventListener("click", () => go(1));
  document.addEventListener("keydown", onKey);

  show(current);
  document.body.append(root);
  close.focus({ preventScroll: true });
}
