// Images in the chat composer: an attach button (photo library or camera), pasted images,
// removable previews per chat, and image thumbnails in the timeline. Large photos are scaled
// down and re-encoded on the phone before upload. Nothing here runs until an image is picked.

import { openImageViewer } from "./image_viewer.js";

/** Limits matching the host (`crates/creso-remote/src/protocol/prompt.rs`). */
export const IMAGE_LIMITS = Object.freeze({
  maxImages: 6,
  maxBytes: 12 * 1024 * 1024,
  maxTotalBytes: 24 * 1024 * 1024,
  /** Longest edge sent to the agent; larger photos are scaled down. */
  maxEdge: 2048,
  /** Files up to this size in a format the host keeps (PNG, JPEG) are sent unchanged. */
  passThroughBytes: 3 * 1024 * 1024,
  jpegQuality: 0.85,
});

export const UNSUPPORTED_MESSAGE = "This agent does not accept images.";

/** Pending images per chat ID, kept while the composer is rebuilt; cleared on send. */
const pendingByChat = new Map();
/** Preview renderer of the composer currently on screen, per chat ID. */
const stripRenderers = new Map();

export function pendingImages(chatId) {
  return pendingByChat.get(chatId) || [];
}

/** Images that failed to send come back first; ones added meanwhile follow, up to the cap. */
export function mergeRestoredImages(restored, current, limits = IMAGE_LIMITS) {
  const fresh = current.filter((image) => !restored.includes(image));
  return [...restored, ...fresh].slice(0, limits.maxImages);
}

export function setPendingImages(chatId, images) {
  if (images.length === 0) pendingByChat.delete(chatId);
  else pendingByChat.set(chatId, images);
}

/** Size in bytes of standard Base64 `data`. */
export function base64Bytes(data) {
  const padding = data.endsWith("==") ? 2 : data.endsWith("=") ? 1 : 0;
  return Math.max(0, Math.floor((data.length * 3) / 4) - padding);
}

/** `{ mimeType, data }` of a `data:` URL, or `null` when it is not Base64 image data. */
export function parseDataUrl(url) {
  const match = /^data:(image\/[\w.+-]+);base64,(.*)$/s.exec(String(url || ""));
  return match ? { mimeType: match[1], data: match[2] } : null;
}

/** Size that fits `width`×`height` into `maxEdge`, keeping the aspect ratio. */
export function scaledSize(width, height, maxEdge = IMAGE_LIMITS.maxEdge) {
  const longest = Math.max(width, height);
  if (longest <= maxEdge) return { width, height };
  const scale = maxEdge / longest;
  return {
    width: Math.max(1, Math.round(width * scale)),
    height: Math.max(1, Math.round(height * scale)),
  };
}

/** Whether a picked file must be decoded and re-encoded before upload. */
export function needsReencode({ type, size, width, height }, limits = IMAGE_LIMITS) {
  const kept = type === "image/png" || type === "image/jpeg";
  return !kept || size > limits.passThroughBytes || Math.max(width, height) > limits.maxEdge;
}

/** Error message for adding `incoming` images to `pending`, or `null` when they fit. */
export function addImagesError(pending, incoming, limits = IMAGE_LIMITS) {
  if (pending.length + incoming.length > limits.maxImages) {
    return `Attach at most ${limits.maxImages} images to one message.`;
  }
  const tooLarge = incoming.find((image) => base64Bytes(image.data) > limits.maxBytes);
  if (tooLarge) return "This image is still larger than 12 MiB after scaling it down.";
  const total = [...pending, ...incoming].reduce((sum, image) => sum + base64Bytes(image.data), 0);
  if (total > limits.maxTotalBytes) return "These images are too large together. Send fewer at once.";
  return null;
}

/** Why Send must not go out yet, or `null`. Images are sent now only, never planned. */
export function sendBlockedReason(planning, sendAtSecs, imageCount, supported) {
  if (planning && sendAtSecs == null) return "Pick a time to plan the message.";
  if (planning && imageCount > 0) return "Images can't be planned for later. Send them now or remove them.";
  if (imageCount > 0 && !supported) return UNSUPPORTED_MESSAGE;
  return null;
}

/** The `images` field of a prompt request. */
export function imagesPayload(images) {
  return images.map((image) => ({ mime_type: image.mimeType, data: image.data }));
}

/** Timeline thumbnails for a message's context chips: `{ label, src }` per image chip. */
export function chipThumbnails(chips) {
  return (chips || [])
    .filter((chip) => chip?.image?.data && /^image\//.test(chip.image.mime_type || ""))
    .map((chip) => ({
      label: chip.label || "Image",
      src: `data:${chip.image.mime_type};base64,${chip.image.data}`,
    }));
}

/** Index of the tapped thumbnail `target` among `count`, or `null` when it is not one. */
export function thumbnailIndex(target, count) {
  if (!target?.classList?.contains("msg-image")) return null;
  const index = Number(target.dataset?.index);
  return Number.isInteger(index) && index >= 0 && index < count ? index : null;
}

/**
 * Whether "+" asks for camera or library first. Android's photo picker, which `accept="image/*"`
 * opens, has no camera, so touch devices get an entry of their own for it.
 */
export function offersCamera(matchMedia = globalThis.matchMedia) {
  return typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;
}

/** Decodes a picked file, scaling and re-encoding it when needed. Browser only. */
export async function prepareImage(file, limits = IMAGE_LIMITS) {
  const bitmap = await createImageBitmap(file).catch(() => null);
  if (!bitmap) throw new Error(`${file.name || "This image"} could not be read. Use a JPEG or PNG.`);
  try {
    if (!needsReencode({ type: file.type, size: file.size, width: bitmap.width, height: bitmap.height }, limits)) {
      const parsed = parseDataUrl(await readDataUrl(file));
      if (parsed) return { ...parsed, previewUrl: `data:${parsed.mimeType};base64,${parsed.data}` };
    }
    const { width, height } = scaledSize(bitmap.width, bitmap.height, limits.maxEdge);
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    const ctx = canvas.getContext("2d");
    // JPEG has no transparency: fill it like the desktop would show it.
    ctx.fillStyle = "#fff";
    ctx.fillRect(0, 0, width, height);
    ctx.drawImage(bitmap, 0, 0, width, height);
    const url = canvas.toDataURL("image/jpeg", limits.jpegQuality);
    const parsed = parseDataUrl(url);
    if (!parsed) throw new Error("This image could not be converted.");
    return { ...parsed, previewUrl: url };
  } finally {
    bitmap.close?.();
  }
}

function readDataUrl(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
}

function el(tag, className = "", text = "") {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text) node.textContent = text;
  return node;
}

/** Appends a timeline message's context chips: text chips, then image thumbnails. */
export function appendContextChips(wrap, chips) {
  const textChips = (chips || []).filter((chip) => !chip?.image);
  if (textChips.length > 0) {
    const row = el("div", "chip-row");
    for (const chip of textChips) row.append(el("span", "chip", chip.label || chip.path));
    wrap.append(row);
  }
  const thumbs = chipThumbnails(chips);
  if (thumbs.length === 0) return;
  const row = el("div", "msg-images");
  for (const [index, thumb] of thumbs.entries()) {
    const img = document.createElement("img");
    img.className = "msg-image";
    img.alt = thumb.label;
    img.loading = "lazy";
    img.decoding = "async";
    img.src = thumb.src;
    img.tabIndex = 0;
    img.setAttribute("role", "button");
    img.dataset.index = String(index);
    row.append(img);
  }
  const open = (event) => {
    const index = thumbnailIndex(event.target, thumbs.length);
    if (index == null) return;
    event.preventDefault();
    openImageViewer(thumbs, index, event.target);
  };
  row.addEventListener("click", open);
  row.addEventListener("keydown", (event) => {
    if (event.key === "Enter" || event.key === " ") open(event);
  });
  wrap.append(row);
}

function imageInput() {
  const input = document.createElement("input");
  input.type = "file";
  input.accept = "image/*";
  input.hidden = true;
  return input;
}

/** Menu above `button` with one entry per file input; exists only while open. Returns its toggle. */
function attachSourceMenu(form, button, sources) {
  let menu = null;
  const close = () => {
    menu?.remove();
    menu = null;
    button.setAttribute("aria-expanded", "false");
    document.removeEventListener("pointerdown", onOutside, true);
    document.removeEventListener("keydown", onKey, true);
  };
  const onOutside = (event) => {
    if (!menu?.contains(event.target) && !button.contains(event.target)) close();
  };
  const onKey = (event) => {
    if (event.key === "Escape") close();
  };
  return () => {
    if (menu) return close();
    menu = el("div", "attach-menu");
    menu.setAttribute("role", "menu");
    for (const { label, input } of sources) {
      const entry = el("button", "attach-menu-item", label);
      entry.type = "button";
      entry.setAttribute("role", "menuitem");
      entry.addEventListener("click", () => {
        close();
        input.click();
      });
      menu.append(entry);
    }
    menu.style.left = `${button.offsetLeft}px`;
    form.append(menu);
    button.setAttribute("aria-expanded", "true");
    document.addEventListener("pointerdown", onOutside, true);
    document.addEventListener("keydown", onKey, true);
  };
}

/**
 * Adds the attach button, paste handling, and the preview row to the composer `form`.
 * `showToast(message, kind)` shows errors. Returns `{ images, clear, sync(detail) }`.
 */
export function attachImagePicker(form, textarea, chatId, detail, showToast) {
  const onError = (message) => showToast(message, "error");
  let supported = detail.supports_images !== false;
  let strip = null;
  const input = imageInput();
  input.multiple = true;
  const camera = imageInput();
  camera.setAttribute("capture", "environment");

  const button = el("button", "composer-attach", "+");
  button.type = "button";
  const syncButton = () => {
    button.classList.toggle("is-disabled", !supported);
    button.setAttribute("aria-label", supported ? "Attach images" : UNSUPPORTED_MESSAGE);
    button.title = supported ? "Attach images" : UNSUPPORTED_MESSAGE;
  };
  const toggleMenu = attachSourceMenu(form, button, [
    { label: "Take photo", input: camera },
    { label: "Choose images", input },
  ]);
  button.addEventListener("click", () => {
    if (!supported) onError(UNSUPPORTED_MESSAGE);
    else if (offersCamera()) toggleMenu();
    else input.click();
  });

  const renderStrip = () => {
    const images = pendingImages(chatId);
    if (images.length === 0) {
      strip?.remove();
      strip = null;
      return;
    }
    if (!strip) {
      strip = el("div", "composer-images");
      form.prepend(strip);
    }
    strip.replaceChildren(
      ...images.map((image) => {
        const item = el("div", "composer-image");
        const img = document.createElement("img");
        img.src = image.previewUrl;
        img.alt = "Attached image";
        const remove = el("button", "composer-image-remove", "✕");
        remove.type = "button";
        remove.setAttribute("aria-label", "Remove image");
        remove.addEventListener("click", () => {
          setPendingImages(chatId, pendingImages(chatId).filter((other) => other !== image));
          renderStrip();
        });
        item.append(img, remove);
        return item;
      }),
    );
  };

  const addFiles = async (files) => {
    const picked = [...files].filter((file) => file.type.startsWith("image/") || !file.type);
    if (picked.length === 0) return;
    if (!supported) {
      onError(UNSUPPORTED_MESSAGE);
      return;
    }
    try {
      const prepared = [];
      for (const file of picked) prepared.push(await prepareImage(file));
      const error = addImagesError(pendingImages(chatId), prepared);
      if (error) throw new Error(error);
      setPendingImages(chatId, [...pendingImages(chatId), ...prepared]);
      // The composer may have been rebuilt while the images were prepared.
      (stripRenderers.get(chatId) || renderStrip)();
    } catch (err) {
      onError(err.message);
    }
  };

  for (const source of [input, camera]) {
    source.addEventListener("change", () => {
      const files = [...(source.files || [])];
      source.value = "";
      addFiles(files);
    });
  }
  textarea.addEventListener("paste", (event) => {
    const files = [...(event.clipboardData?.files || [])].filter((file) => file.type.startsWith("image/"));
    if (files.length === 0) return;
    event.preventDefault();
    addFiles(files);
  });

  syncButton();
  stripRenderers.set(chatId, renderStrip);
  renderStrip();
  form.append(input, camera, button);
  return {
    images: () => pendingImages(chatId),
    clear() {
      setPendingImages(chatId, []);
      (stripRenderers.get(chatId) || renderStrip)();
    },
    restore(images) {
      setPendingImages(chatId, mergeRestoredImages(images, pendingImages(chatId)));
      (stripRenderers.get(chatId) || renderStrip)();
    },
    sync(next) {
      const now = next.supports_images !== false;
      if (now === supported) return;
      supported = now;
      syncButton();
    },
    supported: () => supported,
  };
}
