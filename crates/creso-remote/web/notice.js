import { readPreference, savePreference } from "./preferences.js";

const DISMISSED = "creso_remote_web_notice_closed";
const apple = ["iPhone and iPad", "https://edit.creso.dev/phone/#iphone"];
const android = ["Android", "https://edit.creso.dev/phone/#android"];
const computer = ["your computer", "https://edit.creso.dev/download/"];

export function replacementLinks({ userAgent, maxTouchPoints }) {
  if (/Android/i.test(userAgent)) return [android, apple, computer];
  if (/iPhone|iPad/i.test(userAgent) || (/Macintosh/i.test(userAgent) && maxTouchPoints > 1)) {
    return [apple, android, computer];
  }
  return [computer, apple, android];
}

export function noticeState() {
  return {
    closed: readPreference(DISMISSED) === "1",
    close() {
      this.closed = true;
      savePreference(DISMISSED, "1");
    },
  };
}

export function createNotice() {
  const state = noticeState();
  const message = document.createElement("div");
  message.className = "web-notice";
  message.append("A future version of CresoEdit will remove the web app. Get CresoEdit for ");
  replacementLinks(navigator).forEach(([label, url], index) => {
    const link = document.createElement("a");
    link.href = url;
    link.textContent = label;
    link.target = "_blank";
    link.rel = "noopener noreferrer";
    if (index) message.append(index === 1 ? ", " : ", or ");
    message.append(link);
  });
  message.append(".");

  const banner = document.createElement("aside");
  banner.className = "web-banner";
  banner.setAttribute("aria-label", "Web app announcement");
  const close = document.createElement("button");
  close.className = "icon-btn";
  close.setAttribute("aria-label", "Dismiss web app announcement");
  close.textContent = "✕";
  close.addEventListener("click", () => {
    state.close();
    banner.remove();
  });
  banner.append(message, close);

  return {
    setSignedIn(root, signedIn) {
      if (!signedIn) banner.remove();
      else if (!state.closed && !banner.isConnected) root.before(banner);
    },
    information: () => message.cloneNode(true),
    menuEntry() {
      const entry = document.createElement("details");
      const summary = document.createElement("summary");
      summary.textContent = "What replaces the web app?";
      entry.append(summary, message.cloneNode(true));
      return entry;
    },
  };
}
