/**
 * Safe DOM-based Markdown renderer for CresoEdit Remote (chats & full plan viewer).
 * Never uses innerHTML with untrusted content; builds real DOM nodes to prevent XSS.
 */

export function renderMarkdown(markdownText) {
  const root = document.createElement("div");
  root.className = "md-body";
  const text = (markdownText || "").replace(/\r\n/g, "\n");
  if (!text.trim()) {
    return root;
  }

  const lines = text.split("\n");
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];

    // Fenced code block ```lang
    const fenceMatch = line.match(/^```([\w.+-]*)\s*$/);
    if (fenceMatch) {
      const lang = fenceMatch[1] || "code";
      const codeLines = [];
      i += 1;
      while (i < lines.length && !lines[i].startsWith("```")) {
        codeLines.push(lines[i]);
        i += 1;
      }
      if (i < lines.length) i += 1;
      root.appendChild(buildCodeBlock(lang, codeLines.join("\n")));
      continue;
    }

    // Blank line
    if (!line.trim()) {
      i += 1;
      continue;
    }

    // Horizontal rule
    if (/^\s*([-*_])\s*\1\s*\1[\s\1]*$/.test(line)) {
      root.appendChild(document.createElement("hr"));
      i += 1;
      continue;
    }

    // Heading (# through ####)
    const headingMatch = line.match(/^(#{1,4})\s+(.+)$/);
    if (headingMatch) {
      const level = headingMatch[1].length;
      const h = document.createElement(`h${level}`);
      appendInline(h, headingMatch[2]);
      root.appendChild(h);
      i += 1;
      continue;
    }

    // Markdown table
    if (
      line.includes("|") &&
      i + 1 < lines.length &&
      /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)+\|?\s*$/.test(lines[i + 1])
    ) {
      const tableLines = [line];
      i += 2; // skip separator row
      while (i < lines.length && lines[i].trim() && lines[i].includes("|")) {
        tableLines.push(lines[i]);
        i += 1;
      }
      root.appendChild(buildTable(tableLines));
      continue;
    }

    // Blockquote
    if (line.startsWith(">")) {
      const quoteLines = [];
      while (i < lines.length && lines[i].startsWith(">")) {
        quoteLines.push(lines[i].replace(/^>\s?/, ""));
        i += 1;
      }
      const bq = document.createElement("blockquote");
      quoteLines.forEach((qLine, idx) => {
        if (idx > 0) bq.appendChild(document.createElement("br"));
        appendInline(bq, qLine);
      });
      root.appendChild(bq);
      continue;
    }

    // Unordered list (including task list items - [x] / - [ ])
    if (/^\s*[-*+]\s+/.test(line)) {
      const ul = document.createElement("ul");
      while (i < lines.length && /^\s*[-*+]\s+/.test(lines[i])) {
        const rawItem = lines[i].replace(/^\s*[-*+]\s+/, "");
        const li = document.createElement("li");
        const taskMatch = rawItem.match(/^\[( |x|X)\]\s+(.*)$/);
        if (taskMatch) {
          li.className = "md-task-item";
          const mark = document.createElement("span");
          mark.textContent = taskMatch[1].toLowerCase() === "x" ? "☑ " : "☐ ";
          li.appendChild(mark);
          appendInline(li, taskMatch[2]);
        } else {
          appendInline(li, rawItem);
        }
        ul.appendChild(li);
        i += 1;
      }
      root.appendChild(ul);
      continue;
    }

    // Ordered list
    if (/^\s*\d+\.\s+/.test(line)) {
      const ol = document.createElement("ol");
      while (i < lines.length && /^\s*\d+\.\s+/.test(lines[i])) {
        const li = document.createElement("li");
        appendInline(li, lines[i].replace(/^\s*\d+\.\s+/, ""));
        ol.appendChild(li);
        i += 1;
      }
      root.appendChild(ol);
      continue;
    }

    // Paragraph
    const paraLines = [];
    while (
      i < lines.length &&
      lines[i].trim() &&
      !lines[i].startsWith("```") &&
      !/^(#{1,4})\s+/.test(lines[i]) &&
      !/^\s*([-*_])\s*\1\s*\1[\s\1]*$/.test(lines[i]) &&
      !lines[i].startsWith(">") &&
      !/^\s*[-*+]\s+/.test(lines[i]) &&
      !/^\s*\d+\.\s+/.test(lines[i])
    ) {
      paraLines.push(lines[i]);
      i += 1;
    }
    const p = document.createElement("p");
    paraLines.forEach((pLine, idx) => {
      if (idx > 0) p.appendChild(document.createElement("br"));
      appendInline(p, pLine);
    });
    root.appendChild(p);
  }

  return root;
}

function splitTableRow(row) {
  return row
    .trim()
    .replace(/^\|/, "")
    .replace(/\|$/, "")
    .split("|")
    .map((cell) => cell.trim());
}

function buildTable(tableLines) {
  const wrap = document.createElement("div");
  wrap.className = "md-table-wrap";
  const table = document.createElement("table");
  table.className = "md-table";

  const headers = splitTableRow(tableLines[0]);
  const thead = document.createElement("thead");
  const headRow = document.createElement("tr");
  for (const h of headers) {
    const th = document.createElement("th");
    appendInline(th, h);
    headRow.appendChild(th);
  }
  thead.appendChild(headRow);
  table.appendChild(thead);

  if (tableLines.length > 1) {
    const tbody = document.createElement("tbody");
    for (let r = 1; r < tableLines.length; r += 1) {
      const cells = splitTableRow(tableLines[r]);
      const tr = document.createElement("tr");
      for (let c = 0; c < headers.length; c += 1) {
        const td = document.createElement("td");
        appendInline(td, cells[c] || "");
        tr.appendChild(td);
      }
      tbody.appendChild(tr);
    }
    table.appendChild(tbody);
  }

  wrap.appendChild(table);
  return wrap;
}

function buildCodeBlock(lang, code) {
  const wrap = document.createElement("div");
  wrap.className = "md-code-block";

  const header = document.createElement("div");
  header.className = "md-code-header";

  const label = document.createElement("span");
  label.textContent = lang;
  header.appendChild(label);

  const copyBtn = document.createElement("button");
  copyBtn.type = "button";
  copyBtn.textContent = "Copy";
  copyBtn.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(code);
      copyBtn.textContent = "Copied";
      setTimeout(() => {
        copyBtn.textContent = "Copy";
      }, 1400);
    } catch {
      copyBtn.textContent = "Failed";
    }
  });
  header.appendChild(copyBtn);

  const pre = document.createElement("pre");
  const codeEl = document.createElement("code");
  codeEl.textContent = code;
  pre.appendChild(codeEl);

  wrap.appendChild(header);
  wrap.appendChild(pre);
  return wrap;
}

function appendInline(parent, text) {
  const pattern =
    /`[^`\n]+`|\*\*[^*\n]+\*\*|\*[^*\n]+\*|\[(?<label>[^\]]+)\]\((?:(?<webUrl>https?:\/\/[^)\s]+)|(?<fileUrl>file:\/[^)\s]+)|<(?<wrappedFileUrl>file:\/[^<>]+)>)\)|<(?<fileAutolink>file:\/[^\s<>]+)>|(?<bareFile>file:\/[^\s<>()`]+)|https?:\/\/[^\s<>)]+/g;
  let lastIndex = 0;
  let match;

  while ((match = pattern.exec(text)) !== null) {
    if (match.index > lastIndex) {
      parent.appendChild(document.createTextNode(text.slice(lastIndex, match.index)));
    }
    const token = match[0];
    const { label, webUrl, fileUrl, wrappedFileUrl, fileAutolink, bareFile } = match.groups;
    const fileUri = fileUrl || wrappedFileUrl || fileAutolink || bareFile?.replace(/[.,;:!?]+$/, "");
    if (token.startsWith("`")) {
      const code = document.createElement("code");
      code.textContent = token.slice(1, -1);
      parent.appendChild(code);
    } else if (token.startsWith("**")) {
      const strong = document.createElement("strong");
      appendInline(strong, token.slice(2, -2));
      parent.appendChild(strong);
    } else if (token.startsWith("*")) {
      const em = document.createElement("em");
      appendInline(em, token.slice(1, -1));
      parent.appendChild(em);
    } else if (fileUri) {
      parent.appendChild(buildFileReference(fileUri, label));
      if (bareFile && fileUri.length < bareFile.length) {
        parent.appendChild(document.createTextNode(bareFile.slice(fileUri.length)));
      }
    } else {
      const a = document.createElement("a");
      a.textContent = label || token;
      a.href = webUrl || token;
      a.target = "_blank";
      a.rel = "noopener noreferrer";
      parent.appendChild(a);
    }
    lastIndex = pattern.lastIndex;
  }

  if (lastIndex < text.length) {
    parent.appendChild(document.createTextNode(text.slice(lastIndex)));
  }
}

function buildFileReference(uri, label) {
  const [path, fragment] = uri.split("#", 2);
  const basename = path.split("?", 1)[0].split("/").pop() || path;
  let filename = basename;
  try {
    filename = decodeURIComponent(basename);
  } catch {
    // Keep the original name if the percent escapes are malformed.
  }

  const lineRange = fragment?.match(/^L?(\d+)(?:-L?(\d+))?$/i);
  let location = "";
  if (lineRange) {
    const [, firstLine, lastLine] = lineRange;
    location = lastLine ? `:${firstLine}–${lastLine}` : `:${firstLine}`;
  }
  const caption = label?.replace(/^`([^`]+)`$/, "$1");
  const code = document.createElement("code");
  code.className = "md-file-reference";
  code.textContent = caption && caption !== filename ? caption : filename + location;
  code.title = uri;
  return code;
}
