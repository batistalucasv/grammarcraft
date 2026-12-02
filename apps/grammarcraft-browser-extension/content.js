"use strict";

(() => {
  // Prevent double-injection in iframes or hot reloads.
  if (window.__GRAMMARCRAFT_OVERLAY_LOADED__) {
    return;
  }
  window.__GRAMMARCRAFT_OVERLAY_LOADED__ = true;

  const isFirefox = typeof browser !== "undefined";
  const api = isFirefox ? browser : chrome;
  const DEBOUNCE_MS = 280;
  const HOVER_OPEN_DELAY_MS = 160;
  const HOVER_CLOSE_DELAY_MS = 260;
  const MIN_FIELD_WIDTH = 120;
  const MIN_FIELD_HEIGHT = 20;
  const VIEWPORT_MARGIN = 12;

  let activeElement = null;
  let debounceTimer = null;
  let hoverOpenTimer = null;
  let hoverCloseTimer = null;
  let rafPositionId = null;
  let resizeObserver = null;
  let mutationObserver = null;

  let hostEl = null;
  let shadowRoot = null;
  let rootWrapEl = null;
  let underlineLayerEl = null;
  let pillEl = null;
  let popoverEl = null;

  let currentIssues = [];
  let dismissedKeys = new Set();
  let prevParagraphs = null;
  let isAnalyzing = false;
  let isHostDisabled = false;
  let popoverMode = null; // "pill" | "issue" | null
  let popoverAnchorRect = null;
  let popoverIssues = [];
  let lastTextNonEmpty = false;

  const SHADOW_STYLES = `
    :host {
      all: initial;
      position: fixed;
      inset: 0;
      pointer-events: none;
      z-index: 2147483647;
      font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Inter, sans-serif;
    }

    .gc-root {
      --gc-bg: rgba(255, 255, 255, 0.98);
      --gc-bg-subtle: #f8fafc;
      --gc-border: rgba(15, 23, 42, 0.12);
      --gc-text: #0f172a;
      --gc-muted: #64748b;
      --gc-shadow: 0 12px 32px rgba(15, 23, 42, 0.18), 0 2px 6px rgba(15, 23, 42, 0.08);
      --gc-ok: #16a34a;
      --gc-ok-hover: #15803d;
      --gc-err: #ef4444;
      --gc-err-hover: #dc2626;
      --gc-clarity: #2563eb;
      --gc-style: #7c3aed;
      --gc-btn-sec-bg: rgba(15, 23, 42, 0.05);
      --gc-btn-sec-hover: rgba(15, 23, 42, 0.1);
      --gc-btn-sec-text: #334155;
      --gc-divider: rgba(15, 23, 42, 0.08);
      position: fixed;
      inset: 0;
      pointer-events: none;
    }

    .gc-root.gc-dark {
      --gc-bg: rgba(28, 33, 40, 0.97);
      --gc-bg-subtle: rgba(255, 255, 255, 0.04);
      --gc-border: rgba(255, 255, 255, 0.13);
      --gc-text: #f1f5f9;
      --gc-muted: #94a3b8;
      --gc-shadow: 0 14px 36px rgba(0, 0, 0, 0.52), 0 2px 8px rgba(0, 0, 0, 0.35);
      --gc-ok: #22c55e;
      --gc-ok-hover: #16a34a;
      --gc-err: #f87171;
      --gc-err-hover: #ef4444;
      --gc-btn-sec-bg: rgba(255, 255, 255, 0.08);
      --gc-btn-sec-hover: rgba(255, 255, 255, 0.14);
      --gc-btn-sec-text: #e2e8f0;
      --gc-divider: rgba(255, 255, 255, 0.1);
    }

    .gc-underline-layer {
      position: fixed;
      pointer-events: none;
      overflow: hidden;
      z-index: 2147483645;
    }

    .gc-underline {
      position: absolute;
      pointer-events: auto;
      box-sizing: border-box;
      border-bottom: 2px solid var(--gc-err);
      border-radius: 1px;
      cursor: pointer;
      transition: background-color 120ms ease;
    }

    .gc-underline:hover {
      background-color: rgba(239, 68, 68, 0.12);
    }

    .gc-underline-clarity {
      border-bottom-color: var(--gc-clarity);
    }

    .gc-underline-clarity:hover {
      background-color: rgba(37, 99, 235, 0.12);
    }

    .gc-underline-style {
      border-bottom-color: var(--gc-style);
    }

    .gc-underline-style:hover {
      background-color: rgba(124, 58, 237, 0.12);
    }

    .gc-pill {
      position: fixed;
      z-index: 2147483646;
      pointer-events: auto;
      display: inline-flex;
      align-items: center;
      justify-content: center;
      gap: 4px;
      min-width: 24px;
      height: 24px;
      padding: 0 7px;
      border-radius: 999px;
      border: 1px solid rgba(255, 255, 255, 0.22);
      background: var(--gc-ok);
      color: #ffffff;
      font: 700 11.5px/1 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
      box-shadow: 0 2px 8px rgba(0, 0, 0, 0.22);
      cursor: pointer;
      user-select: none;
      opacity: 0;
      transform: scale(0.88);
      transition:
        opacity 150ms ease,
        transform 150ms cubic-bezier(0.2, 0.8, 0.2, 1),
        background-color 180ms ease,
        box-shadow 150ms ease;
    }

    .gc-pill.gc-visible {
      opacity: 0.94;
      transform: scale(1);
    }

    .gc-pill.gc-visible:hover {
      opacity: 1;
      transform: scale(1.07);
      background: var(--gc-ok-hover);
      box-shadow: 0 4px 12px rgba(0, 0, 0, 0.28);
    }

    .gc-pill.gc-pill-issues {
      background: var(--gc-err);
    }

    .gc-pill.gc-pill-issues:hover {
      background: var(--gc-err-hover);
    }

    .gc-pill.gc-pill-busy {
      opacity: 0.78;
    }

    .gc-pill svg {
      width: 12px;
      height: 12px;
      display: block;
      flex-shrink: 0;
    }

    .gc-spinner {
      width: 10px;
      height: 10px;
      border-radius: 50%;
      border: 2px solid rgba(255, 255, 255, 0.35);
      border-top-color: #ffffff;
      animation: gc-spin 0.7s linear infinite;
    }

    @keyframes gc-spin {
      to { transform: rotate(360deg); }
    }

    .gc-popover {
      position: fixed;
      z-index: 2147483647;
      pointer-events: auto;
      width: 304px;
      max-width: calc(100vw - 24px);
      max-height: min(340px, calc(100vh - 24px));
      overflow-y: auto;
      border-radius: 12px;
      border: 1px solid var(--gc-border);
      background: var(--gc-bg);
      color: var(--gc-text);
      box-shadow: var(--gc-shadow);
      backdrop-filter: blur(12px);
      -webkit-backdrop-filter: blur(12px);
      font: 400 13px/1.45 -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
      opacity: 0;
      transform: translateY(4px) scale(0.98);
      transition:
        opacity 140ms ease,
        transform 150ms cubic-bezier(0.2, 0.8, 0.2, 1);
    }

    .gc-popover.gc-open {
      opacity: 1;
      transform: translateY(0) scale(1);
    }

    .gc-popover[hidden],
    .gc-pill[hidden],
    .gc-underline-layer[hidden] {
      display: none !important;
    }

    .gc-popover-header {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 8px;
      padding: 10px 12px;
      border-bottom: 1px solid var(--gc-divider);
      background: var(--gc-bg-subtle);
      border-radius: 12px 12px 0 0;
    }

    .gc-popover-brand {
      display: inline-flex;
      align-items: center;
      gap: 7px;
      font-weight: 700;
      font-size: 12.5px;
      color: var(--gc-text);
      min-width: 0;
    }

    .gc-dot {
      width: 8px;
      height: 8px;
      border-radius: 50%;
      background: var(--gc-ok);
      flex-shrink: 0;
    }

    .gc-dot.gc-dot-err {
      background: var(--gc-err);
    }

    .gc-header-actions {
      display: inline-flex;
      align-items: center;
      gap: 4px;
      flex-shrink: 0;
    }

    .gc-icon-btn {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      height: 24px;
      padding: 0 7px;
      border-radius: 6px;
      border: none;
      background: transparent;
      color: var(--gc-muted);
      font-size: 11.5px;
      font-weight: 600;
      cursor: pointer;
      transition: background-color 120ms ease, color 120ms ease;
    }

    .gc-icon-btn:hover {
      background: var(--gc-btn-sec-hover);
      color: var(--gc-text);
    }

    .gc-popover-body {
      padding: 10px 12px 12px;
    }

    .gc-empty {
      display: flex;
      align-items: center;
      gap: 8px;
      color: var(--gc-muted);
      font-size: 12.5px;
      padding: 2px 0;
    }

    .gc-issue {
      padding: 9px 0;
      border-top: 1px solid var(--gc-divider);
    }

    .gc-issue:first-child {
      border-top: none;
      padding-top: 0;
    }

    .gc-issue:last-child {
      padding-bottom: 0;
    }

    .gc-issue-top {
      display: flex;
      align-items: center;
      gap: 6px;
      margin-bottom: 4px;
      flex-wrap: wrap;
    }

    .gc-badge-src {
      display: inline-block;
      padding: 1px 6px;
      border-radius: 999px;
      font-size: 10.5px;
      font-weight: 700;
      letter-spacing: 0.01em;
      background: var(--gc-btn-sec-bg);
      color: var(--gc-muted);
    }

    .gc-issue-title {
      font-weight: 600;
      font-size: 12.5px;
      color: var(--gc-text);
    }

    .gc-issue-desc {
      font-size: 12px;
      color: var(--gc-muted);
      margin-bottom: 8px;
    }

    .gc-issue-actions {
      display: flex;
      align-items: center;
      gap: 6px;
      flex-wrap: wrap;
    }

    .gc-btn-primary {
      padding: 5px 11px;
      border-radius: 7px;
      border: none;
      background: var(--gc-ok);
      color: #ffffff;
      font-weight: 600;
      font-size: 12.5px;
      cursor: pointer;
      transition: background-color 120ms ease, transform 100ms ease;
    }

    .gc-btn-primary:hover {
      background: var(--gc-ok-hover);
    }

    .gc-btn-primary:active {
      transform: scale(0.97);
    }

    .gc-btn-secondary {
      padding: 5px 10px;
      border-radius: 7px;
      border: 1px solid var(--gc-border);
      background: var(--gc-btn-sec-bg);
      color: var(--gc-btn-sec-text);
      font-weight: 500;
      font-size: 12px;
      cursor: pointer;
      transition: background-color 120ms ease;
    }

    .gc-btn-secondary:hover {
      background: var(--gc-btn-sec-hover);
    }
  `;

  function sendMsg(msg) {
    try {
      if (isFirefox) {
        return api.runtime.sendMessage(msg);
      }
      return new Promise((resolve) => {
        api.runtime.sendMessage(msg, (reply) => {
          if (api.runtime.lastError) {
            resolve(null);
            return;
          }
          resolve(reply);
        });
      });
    } catch (_err) {
      return Promise.resolve(null);
    }
  }

  const ELIGIBLE_INPUT_TYPES = new Set(["text", "email", "url"]);

  function isEditableCandidate(el) {
    if (!el || el.nodeType !== Node.ELEMENT_NODE) {
      return false;
    }
    if (el.tagName === "GRAMMARCRAFT-OVERLAY") {
      return false;
    }
    if (el.tagName === "TEXTAREA") {
      return !el.readOnly && !el.disabled;
    }
    if (el.tagName === "INPUT") {
      const type = (el.type || "text").toLowerCase();
      return ELIGIBLE_INPUT_TYPES.has(type) && !el.readOnly && !el.disabled;
    }
    if (el.isContentEditable === true) {
      return true;
    }
    const ce = el.getAttribute && el.getAttribute("contenteditable");
    if (ce === "" || ce === "true" || ce === "plaintext-only") {
      return true;
    }
    return false;
  }

  function resolveEditableRoot(node) {
    let cur = node && node.nodeType === Node.TEXT_NODE ? node.parentElement : node;
    if (!cur || cur.nodeType !== Node.ELEMENT_NODE) {
      return null;
    }
    if (cur.tagName === "TEXTAREA" || cur.tagName === "INPUT") {
      return isEditableCandidate(cur) ? cur : null;
    }
    if (!isEditableCandidate(cur)) {
      return null;
    }
    // Walk up to the outermost contenteditable root (WhatsApp Lexical, Discord Slate, Gmail, Notion).
    let root = cur;
    while (root.parentElement && root.parentElement.isContentEditable === true) {
      root = root.parentElement;
    }
    return root;
  }

  function findEditableFromEvent(event) {
    if (!event) {
      return null;
    }
    const path = typeof event.composedPath === "function" ? event.composedPath() : [event.target];
    for (const node of path) {
      if (node === hostEl || node === shadowRoot) {
        return null;
      }
      const root = resolveEditableRoot(node);
      if (root) {
        return root;
      }
    }
    return null;
  }

  function getDeepActiveElement(doc = document) {
    let cur = doc.activeElement;
    while (cur && cur.shadowRoot && cur.shadowRoot.activeElement) {
      cur = cur.shadowRoot.activeElement;
    }
    return cur;
  }

  function getElementText(el) {
    if (!el) {
      return "";
    }
    if (el.tagName === "TEXTAREA" || el.tagName === "INPUT") {
      return el.value || "";
    }
    return (el.innerText || el.textContent || "").replace(/\u00a0/g, " ");
  }

  function utf8ByteToCharIndex(text, byteIndex) {
    const encoder = new TextEncoder();
    const decoder = new TextDecoder("utf-8");
    const bytes = encoder.encode(text);
    const clamped = Math.max(0, Math.min(bytes.length, byteIndex));
    return decoder.decode(bytes.slice(0, clamped)).length;
  }

  function applyUtf8ByteReplacement(text, byteStart, byteEnd, replacement) {
    const encoder = new TextEncoder();
    const decoder = new TextDecoder("utf-8");
    const bytes = encoder.encode(text);
    const before = decoder.decode(bytes.slice(0, byteStart));
    const after = decoder.decode(bytes.slice(byteEnd));
    return `${before}${replacement}${after}`;
  }

  // Maps a character span [charStart, charEnd] across ALL text nodes of a contenteditable root.
  function buildContentEditableRange(root, text, charStart, charEnd) {
    if (!root || charStart >= charEnd || charStart < 0) {
      return null;
    }
    const needle = text.slice(charStart, charEnd);
    if (!needle) {
      return null;
    }

    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    const segments = [];
    let flat = "";
    let node;
    while ((node = walker.nextNode())) {
      const raw = (node.nodeValue || "").replace(/\u00a0/g, " ");
      if (!raw.length) {
        continue;
      }
      segments.push({ node, start: flat.length, end: flat.length + raw.length });
      flat += raw;
    }
    if (!segments.length) {
      return null;
    }

    // Prefer exact position match if text matches directly; otherwise find nearest occurrence of needle.
    let matchStart = -1;
    if (flat.slice(charStart, charEnd) === needle) {
      matchStart = charStart;
    } else {
      const searchFrom = Math.max(0, charStart - 24);
      const idx = flat.indexOf(needle, searchFrom);
      if (idx !== -1 && Math.abs(idx - charStart) <= 64) {
        matchStart = idx;
      } else {
        const firstIdx = flat.indexOf(needle);
        if (firstIdx !== -1) {
          matchStart = firstIdx;
        }
      }
    }
    if (matchStart === -1) {
      return null;
    }
    const matchEnd = matchStart + needle.length;

    let startNode = null;
    let startOffset = 0;
    let endNode = null;
    let endOffset = 0;

    for (const seg of segments) {
      if (!startNode && matchStart >= seg.start && matchStart < seg.end) {
        startNode = seg.node;
        startOffset = matchStart - seg.start;
      }
      if (matchEnd > seg.start && matchEnd <= seg.end) {
        endNode = seg.node;
        endOffset = matchEnd - seg.start;
        break;
      }
    }
    if (!startNode || !endNode) {
      return null;
    }
    try {
      const range = document.createRange();
      range.setStart(startNode, startOffset);
      range.setEnd(endNode, endOffset);
      return range;
    } catch (_err) {
      return null;
    }
  }

  function setInputOrTextareaValue(el, nextText, caretPos = null) {
    const proto =
      el.tagName === "TEXTAREA"
        ? window.HTMLTextAreaElement.prototype
        : window.HTMLInputElement.prototype;
    const descriptor = Object.getOwnPropertyDescriptor(proto, "value");
    if (descriptor && descriptor.set) {
      descriptor.set.call(el, nextText);
    } else {
      el.value = nextText;
    }
    if (typeof caretPos === "number" && typeof el.setSelectionRange === "function") {
      try {
        el.setSelectionRange(caretPos, caretPos);
      } catch (_err) {
        // Some input types (e.g. email) disallow setSelectionRange.
      }
    }
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  }

  function replaceSingleIssue(el, issue, replacement) {
    const text = getElementText(el);
    const charStart = utf8ByteToCharIndex(text, issue.start);
    const charEnd = utf8ByteToCharIndex(text, issue.end);

    if (el.tagName === "TEXTAREA" || el.tagName === "INPUT") {
      const updated = applyUtf8ByteReplacement(text, issue.start, issue.end, replacement);
      setInputOrTextareaValue(el, updated, charStart + replacement.length);
      return;
    }

    // Surgical Range edit preserves formatting, mentions, emojis, and undo history in Lexical/Slate/Gmail.
    el.focus();
    const range = buildContentEditableRange(el, text, charStart, charEnd);
    const sel = window.getSelection();
    if (range && sel) {
      sel.removeAllRanges();
      sel.addRange(range);
      if (document.execCommand && document.execCommand("insertText", false, replacement)) {
        return;
      }
    }

    const updated = applyUtf8ByteReplacement(text, issue.start, issue.end, replacement);
    if (sel) {
      sel.selectAllChildren(el);
      if (document.execCommand && document.execCommand("insertText", false, updated)) {
        return;
      }
    }
    el.innerText = updated;
    el.dispatchEvent(
      new InputEvent("input", {
        bubbles: true,
        inputType: "insertText",
        data: updated,
      })
    );
  }

  function applyAllFixesInElement(el, issues) {
    const sorted = [...issues]
      .filter((i) => Array.isArray(i.replacements) && i.replacements.length > 0)
      .sort((a, b) => b.start - a.start);
    let lastStart = Infinity;
    const actionable = [];
    for (const issue of sorted) {
      if (issue.end > lastStart) {
        continue;
      }
      actionable.push(issue);
      lastStart = issue.start;
    }
    if (!actionable.length) {
      return;
    }

    if (el.tagName === "TEXTAREA" || el.tagName === "INPUT") {
      let updated = getElementText(el);
      for (const issue of actionable) {
        updated = applyUtf8ByteReplacement(updated, issue.start, issue.end, issue.replacements[0]);
      }
      setInputOrTextareaValue(el, updated);
      return;
    }

    // Apply in reverse offset order surgically so earlier ranges stay valid.
    for (const issue of actionable) {
      replaceSingleIssue(el, issue, issue.replacements[0]);
    }
  }

  function parseRgba(colorStr) {
    if (!colorStr || colorStr === "transparent") {
      return null;
    }
    const m = colorStr.match(/rgba?\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)(?:\s*,\s*([\d.]+))?\s*\)/);
    if (!m) {
      return null;
    }
    const a = m[4] === undefined ? 1 : parseFloat(m[4]);
    if (a < 0.08) {
      return null;
    }
    return { r: parseFloat(m[1]), g: parseFloat(m[2]), b: parseFloat(m[3]), a };
  }

  function detectDarkTheme(el) {
    let cur = el;
    for (let depth = 0; cur && depth < 12; depth += 1) {
      try {
        const bg = parseRgba(window.getComputedStyle(cur).backgroundColor);
        if (bg) {
          const lum = 0.299 * bg.r + 0.587 * bg.g + 0.114 * bg.b;
          return lum < 140;
        }
      } catch (_err) {
        break;
      }
      cur = cur.parentElement;
    }
    return Boolean(window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches);
  }

  function ensureUi() {
    if (hostEl && hostEl.isConnected) {
      return;
    }
    hostEl = document.createElement("grammarcraft-overlay");
    shadowRoot = hostEl.attachShadow({ mode: "open" });

    const styleEl = document.createElement("style");
    styleEl.textContent = SHADOW_STYLES;
    shadowRoot.appendChild(styleEl);

    rootWrapEl = document.createElement("div");
    rootWrapEl.className = "gc-root";
    shadowRoot.appendChild(rootWrapEl);

    underlineLayerEl = document.createElement("div");
    underlineLayerEl.className = "gc-underline-layer";
    underlineLayerEl.hidden = true;
    rootWrapEl.appendChild(underlineLayerEl);

    pillEl = document.createElement("button");
    pillEl.type = "button";
    pillEl.className = "gc-pill";
    pillEl.hidden = true;
    // Prevent focus theft when clicking the badge inside chat/rich editors.
    pillEl.addEventListener("mousedown", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
    });
    pillEl.addEventListener("click", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      if (!popoverEl) {
        return;
      }
      if (!popoverEl.hidden && popoverMode === "pill") {
        closePopover();
        return;
      }
      openPopover(currentIssues, pillEl.getBoundingClientRect(), "pill");
    });
    rootWrapEl.appendChild(pillEl);

    popoverEl = document.createElement("div");
    popoverEl.className = "gc-popover";
    popoverEl.hidden = true;
    popoverEl.addEventListener("mousedown", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
    });
    popoverEl.addEventListener("mouseenter", () => {
      clearTimeout(hoverCloseTimer);
    });
    popoverEl.addEventListener("mouseleave", () => {
      if (popoverMode === "issue") {
        scheduleHoverClose();
      }
    });
    rootWrapEl.appendChild(popoverEl);

    (document.documentElement || document.body).appendChild(hostEl);
  }

  function closePopover() {
    clearTimeout(hoverOpenTimer);
    clearTimeout(hoverCloseTimer);
    popoverMode = null;
    popoverAnchorRect = null;
    if (popoverEl) {
      popoverEl.classList.remove("gc-open");
      popoverEl.hidden = true;
    }
  }

  function scheduleHoverClose() {
    clearTimeout(hoverCloseTimer);
    hoverCloseTimer = setTimeout(() => {
      if (popoverMode === "issue") {
        closePopover();
      }
    }, HOVER_CLOSE_DELAY_MS);
  }

  function isRectVisibleInViewport(rect) {
    if (!rect || rect.width < MIN_FIELD_WIDTH || rect.height < MIN_FIELD_HEIGHT) {
      return false;
    }
    return (
      rect.bottom > 4 &&
      rect.top < window.innerHeight - 4 &&
      rect.right > 4 &&
      rect.left < window.innerWidth - 4
    );
  }

  function computePillCoords(rect, pillW, pillH) {
    const visTop = Math.max(VIEWPORT_MARGIN, rect.top);
    const visBottom = Math.min(window.innerHeight - VIEWPORT_MARGIN, rect.bottom);
    const visHeight = Math.max(0, visBottom - visTop);

    // Single-line / compact composer (WhatsApp, Slack, Discord): vertically centered cleanly.
    // Multi-line field (textarea, Gmail, docs): anchored neatly to the bottom-right corner.
    let top;
    if (rect.height <= 56 || visHeight <= 56) {
      top = rect.top + (rect.height - pillH) / 2;
    } else {
      top = visBottom - pillH - 8;
    }
    const left = rect.right - pillW - 10;

    return {
      top: Math.round(Math.max(VIEWPORT_MARGIN, Math.min(window.innerHeight - pillH - VIEWPORT_MARGIN, top))),
      left: Math.round(Math.max(VIEWPORT_MARGIN, Math.min(window.innerWidth - pillW - VIEWPORT_MARGIN, left))),
    };
  }

  function computePopoverCoords(anchor, popW, popH, alignRight) {
    const gap = 8;
    const spaceBelow = window.innerHeight - anchor.bottom - VIEWPORT_MARGIN;
    const spaceAbove = anchor.top - VIEWPORT_MARGIN;

    let top;
    if (spaceBelow >= popH + gap || spaceBelow >= spaceAbove) {
      top = anchor.bottom + gap;
    } else {
      top = anchor.top - popH - gap;
    }
    top = Math.max(VIEWPORT_MARGIN, Math.min(window.innerHeight - popH - VIEWPORT_MARGIN, top));

    let left = alignRight ? anchor.right - popW : anchor.left;
    left = Math.max(VIEWPORT_MARGIN, Math.min(window.innerWidth - popW - VIEWPORT_MARGIN, left));

    return { top: Math.round(top), left: Math.round(left) };
  }

  function positionUi() {
    if (!activeElement || !activeElement.isConnected || !pillEl || isHostDisabled) {
      hideAllOverlay();
      return;
    }
    const rect = activeElement.getBoundingClientRect();
    const shouldShowPill =
      isRectVisibleInViewport(rect) && (lastTextNonEmpty || currentIssues.length > 0);

    if (!shouldShowPill) {
      pillEl.classList.remove("gc-visible");
      pillEl.hidden = true;
      if (underlineLayerEl) {
        underlineLayerEl.hidden = true;
      }
      closePopover();
      return;
    }

    if (rootWrapEl) {
      rootWrapEl.classList.toggle("gc-dark", detectDarkTheme(activeElement));
    }

    pillEl.hidden = false;
    const pillW = pillEl.offsetWidth || 26;
    const pillH = pillEl.offsetHeight || 24;
    const pillPos = computePillCoords(rect, pillW, pillH);
    pillEl.style.top = `${pillPos.top}px`;
    pillEl.style.left = `${pillPos.left}px`;
    requestAnimationFrame(() => {
      if (pillEl && !pillEl.hidden) {
        pillEl.classList.add("gc-visible");
      }
    });

    if (popoverEl && !popoverEl.hidden) {
      const anchor =
        popoverMode === "pill"
          ? pillEl.getBoundingClientRect()
          : popoverAnchorRect || pillEl.getBoundingClientRect();
      const popW = popoverEl.offsetWidth || 304;
      const popH = popoverEl.offsetHeight || 160;
      const pos = computePopoverCoords(anchor, popW, popH, popoverMode === "pill");
      popoverEl.style.top = `${pos.top}px`;
      popoverEl.style.left = `${pos.left}px`;
    }
  }

  function scheduleReposition(withUnderlines = false) {
    if (rafPositionId !== null) {
      return;
    }
    rafPositionId = requestAnimationFrame(() => {
      rafPositionId = null;
      if (withUnderlines) {
        renderUnderlines();
      }
      positionUi();
    });
  }

  function hideAllOverlay() {
    if (pillEl) {
      pillEl.classList.remove("gc-visible");
      pillEl.hidden = true;
    }
    if (underlineLayerEl) {
      underlineLayerEl.hidden = true;
    }
    closePopover();
  }

  function underlineClass(category) {
    const cat = String(category || "").toLowerCase();
    if (cat.includes("clarity")) {
      return "gc-underline gc-underline-clarity";
    }
    if (cat.includes("style") || cat.includes("tone")) {
      return "gc-underline gc-underline-style";
    }
    return "gc-underline";
  }

  function addMark(layerRect, r, issue) {
    if (r.width <= 0 || r.height <= 0) {
      return;
    }
    // Skip marks completely outside the visible editor box.
    if (
      r.bottom < layerRect.top ||
      r.top > layerRect.bottom ||
      r.right < layerRect.left ||
      r.left > layerRect.right
    ) {
      return;
    }
    const mark = document.createElement("span");
    mark.className = underlineClass(issue.category);
    mark.style.left = `${Math.round(r.left - layerRect.left)}px`;
    mark.style.top = `${Math.round(r.top - layerRect.top)}px`;
    mark.style.width = `${Math.round(r.width)}px`;
    mark.style.height = `${Math.round(r.height)}px`;

    mark.addEventListener("mousedown", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
    });
    mark.addEventListener("mouseenter", () => {
      clearTimeout(hoverCloseTimer);
      clearTimeout(hoverOpenTimer);
      hoverOpenTimer = setTimeout(() => {
        openPopover([issue], mark.getBoundingClientRect(), "issue");
      }, HOVER_OPEN_DELAY_MS);
    });
    mark.addEventListener("mouseleave", () => {
      clearTimeout(hoverOpenTimer);
      scheduleHoverClose();
    });
    mark.addEventListener("click", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      clearTimeout(hoverOpenTimer);
      clearTimeout(hoverCloseTimer);
      openPopover([issue], mark.getBoundingClientRect(), "issue");
    });
    underlineLayerEl.appendChild(mark);
  }

  function renderUnderlines() {
    ensureUi();
    underlineLayerEl.innerHTML = "";
    if (!activeElement || !activeElement.isConnected || currentIssues.length === 0 || isHostDisabled) {
      underlineLayerEl.hidden = true;
      return;
    }

    const rect = activeElement.getBoundingClientRect();
    if (!isRectVisibleInViewport(rect)) {
      underlineLayerEl.hidden = true;
      return;
    }

    underlineLayerEl.style.top = `${Math.round(rect.top)}px`;
    underlineLayerEl.style.left = `${Math.round(rect.left)}px`;
    underlineLayerEl.style.width = `${Math.round(rect.width)}px`;
    underlineLayerEl.style.height = `${Math.round(rect.height)}px`;
    underlineLayerEl.hidden = false;

    const text = getElementText(activeElement);
    if (activeElement.isContentEditable) {
      for (const issue of currentIssues.slice(0, 16)) {
        const cStart = utf8ByteToCharIndex(text, issue.start);
        const cEnd = utf8ByteToCharIndex(text, issue.end);
        const range = buildContentEditableRange(activeElement, text, cStart, cEnd);
        if (!range) {
          continue;
        }
        for (const r of range.getClientRects()) {
          addMark(rect, r, issue);
        }
      }
      return;
    }

    if (activeElement.tagName !== "TEXTAREA" && activeElement.tagName !== "INPUT") {
      return;
    }
    const style = window.getComputedStyle(activeElement);
    const mirror = document.createElement("div");
    for (const prop of [
      "boxSizing",
      "fontFamily",
      "fontSize",
      "fontWeight",
      "fontStyle",
      "letterSpacing",
      "lineHeight",
      "paddingTop",
      "paddingRight",
      "paddingBottom",
      "paddingLeft",
      "borderTopWidth",
      "borderRightWidth",
      "borderBottomWidth",
      "borderLeftWidth",
      "textAlign",
      "textTransform",
      "wordBreak",
      "overflowWrap",
    ]) {
      mirror.style[prop] = style[prop];
    }
    mirror.style.position = "fixed";
    mirror.style.top = `${rect.top}px`;
    mirror.style.left = `${rect.left}px`;
    mirror.style.width = `${rect.width}px`;
    mirror.style.height = `${rect.height}px`;
    mirror.style.visibility = "hidden";
    mirror.style.pointerEvents = "none";
    mirror.style.overflow = "hidden";
    mirror.style.whiteSpace = activeElement.tagName === "INPUT" ? "pre" : "pre-wrap";

    mirror.textContent = text;
    document.body.appendChild(mirror);
    mirror.scrollTop = activeElement.scrollTop;
    mirror.scrollLeft = activeElement.scrollLeft;

    const textNode = mirror.firstChild;
    if (textNode) {
      for (const issue of currentIssues.slice(0, 16)) {
        const cStart = utf8ByteToCharIndex(text, issue.start);
        const cEnd = utf8ByteToCharIndex(text, issue.end);
        if (cStart >= cEnd || cEnd > text.length) {
          continue;
        }
        try {
          const range = document.createRange();
          range.setStart(textNode, cStart);
          range.setEnd(textNode, cEnd);
          for (const r of range.getClientRects()) {
            addMark(rect, r, issue);
          }
        } catch (_err) {
          // Ignore transient range bounds mismatch during rapid edits.
        }
      }
    }
    mirror.remove();
  }

  function renderPill() {
    ensureUi();
    if (!activeElement || !activeElement.isConnected || isHostDisabled) {
      hideAllOverlay();
      return;
    }
    const count = currentIssues.length;
    pillEl.classList.toggle("gc-pill-issues", count > 0);
    pillEl.classList.toggle("gc-pill-busy", isAnalyzing);
    pillEl.innerHTML = "";

    if (isAnalyzing && count === 0) {
      const spin = document.createElement("span");
      spin.className = "gc-spinner";
      pillEl.appendChild(spin);
      pillEl.title = "GrammarCraft: analisando…";
    } else if (count > 0) {
      pillEl.textContent = count > 99 ? "99+" : String(count);
      pillEl.title = `GrammarCraft: ${count} ${count === 1 ? "sugestão" : "sugestões"}`;
    } else {
      pillEl.innerHTML =
        '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 8.5L6.5 11.5L12.5 4.5"/></svg>';
      pillEl.title = "GrammarCraft: tudo certo";
    }
    positionUi();
  }

  function sourceBadgeLabel(source) {
    if (source === "model") {
      return "Modelo INT8";
    }
    if (source === "spelling") {
      return "Ortografia";
    }
    if (source === "rule") {
      return "Gramática";
    }
    return "Revisão";
  }

  function openPopover(list, anchorRect, mode) {
    ensureUi();
    popoverIssues = list || [];
    popoverAnchorRect = anchorRect || null;
    popoverMode = mode || "pill";
    popoverEl.hidden = false;
    renderPopoverContent();
    positionUi();
    requestAnimationFrame(() => {
      if (popoverEl && !popoverEl.hidden) {
        popoverEl.classList.add("gc-open");
      }
    });
  }

  function renderPopoverContent() {
    if (!popoverEl || popoverEl.hidden) {
      return;
    }
    popoverEl.innerHTML = "";

    const header = document.createElement("div");
    header.className = "gc-popover-header";

    const brand = document.createElement("div");
    brand.className = "gc-popover-brand";
    const dot = document.createElement("span");
    dot.className = currentIssues.length > 0 ? "gc-dot gc-dot-err" : "gc-dot";
    brand.appendChild(dot);

    const titleSpan = document.createElement("span");
    titleSpan.textContent =
      currentIssues.length > 0
        ? `GrammarCraft · ${currentIssues.length} ${currentIssues.length === 1 ? "sugestão" : "sugestões"}`
        : "GrammarCraft · Tudo certo";
    brand.appendChild(titleSpan);
    header.appendChild(brand);

    const headerActions = document.createElement("div");
    headerActions.className = "gc-header-actions";

    if (currentIssues.length > 1 && popoverMode === "pill") {
      const fixAll = document.createElement("button");
      fixAll.type = "button";
      fixAll.className = "gc-btn-primary";
      fixAll.textContent = "Corrigir tudo";
      fixAll.addEventListener("click", () => {
        if (!activeElement) {
          return;
        }
        applyAllFixesInElement(activeElement, currentIssues);
        closePopover();
        scheduleAnalyze();
      });
      headerActions.appendChild(fixAll);
    }

    const host = window.location.hostname || "";
    if (host) {
      const pauseBtn = document.createElement("button");
      pauseBtn.type = "button";
      pauseBtn.className = "gc-icon-btn";
      pauseBtn.title = `Pausar GrammarCraft em ${host}`;
      pauseBtn.textContent = "Pausar";
      pauseBtn.addEventListener("click", async () => {
        const res = await sendMsg({ type: "toggleHostDisabled", host });
        if (res && res.ok) {
          isHostDisabled = Boolean(res.disabled);
          if (isHostDisabled) {
            currentIssues = [];
            hideAllOverlay();
          }
        }
      });
      headerActions.appendChild(pauseBtn);
    }

    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "gc-icon-btn";
    closeBtn.title = "Fechar";
    closeBtn.textContent = "×";
    closeBtn.addEventListener("click", () => closePopover());
    headerActions.appendChild(closeBtn);

    header.appendChild(headerActions);
    popoverEl.appendChild(header);

    const body = document.createElement("div");
    body.className = "gc-popover-body";

    if (!popoverIssues.length) {
      const empty = document.createElement("div");
      empty.className = "gc-empty";
      empty.textContent = "Nenhum erro encontrado neste texto.";
      body.appendChild(empty);
      popoverEl.appendChild(body);
      return;
    }

    for (const issue of popoverIssues.slice(0, 6)) {
      const card = document.createElement("div");
      card.className = "gc-issue";

      const top = document.createElement("div");
      top.className = "gc-issue-top";

      const srcBadge = document.createElement("span");
      srcBadge.className = "gc-badge-src";
      srcBadge.textContent = sourceBadgeLabel(issue.source);
      top.appendChild(srcBadge);

      const title = document.createElement("span");
      title.className = "gc-issue-title";
      title.textContent = issue.title;
      top.appendChild(title);
      card.appendChild(top);

      if (issue.explanation) {
        const desc = document.createElement("div");
        desc.className = "gc-issue-desc";
        desc.textContent = issue.explanation;
        card.appendChild(desc);
      }

      const actions = document.createElement("div");
      actions.className = "gc-issue-actions";

      if (Array.isArray(issue.replacements) && issue.replacements.length > 0) {
        for (const rep of issue.replacements.slice(0, 2)) {
          const fixBtn = document.createElement("button");
          fixBtn.type = "button";
          fixBtn.className = "gc-btn-primary";
          fixBtn.textContent = rep;
          fixBtn.addEventListener("click", () => {
            if (!activeElement) {
              return;
            }
            replaceSingleIssue(activeElement, issue, rep);
            closePopover();
            scheduleAnalyze();
          });
          actions.appendChild(fixBtn);
        }
      }

      const dismissBtn = document.createElement("button");
      dismissBtn.type = "button";
      dismissBtn.className = "gc-btn-secondary";
      dismissBtn.textContent = "Ignorar";
      dismissBtn.addEventListener("click", () => {
        dismissedKeys.add(`${issue.rule_id}:${issue.start}:${issue.end}`);
        currentIssues = currentIssues.filter(
          (item) =>
            `${item.rule_id}:${item.start}:${item.end}` !==
            `${issue.rule_id}:${issue.start}:${issue.end}`
        );
        closePopover();
        renderUnderlines();
        renderPill();
      });
      actions.appendChild(dismissBtn);

      card.appendChild(actions);
      body.appendChild(card);
    }

    popoverEl.appendChild(body);
  }

  function computeSingleParagraphDelta(text) {
    const encoder = new TextEncoder();
    const lines = text.split("\n");
    if (!prevParagraphs || prevParagraphs.length !== lines.length || lines.length <= 1) {
      prevParagraphs = lines;
      return { text, offset: 0, char_offset: 0, isDelta: false };
    }
    let changedIdx = -1;
    for (let i = 0; i < lines.length; i += 1) {
      if (lines[i] !== prevParagraphs[i]) {
        if (changedIdx !== -1) {
          prevParagraphs = lines;
          return { text, offset: 0, char_offset: 0, isDelta: false };
        }
        changedIdx = i;
      }
    }
    prevParagraphs = lines;
    if (changedIdx === -1) {
      return null;
    }
    const prefix = lines.slice(0, changedIdx).join("\n") + (changedIdx > 0 ? "\n" : "");
    return {
      text: lines[changedIdx],
      offset: encoder.encode(prefix).length,
      char_offset: prefix.length,
      isDelta: true,
      lineEndOffset: encoder.encode(prefix + lines[changedIdx]).length,
    };
  }

  function attachObservers(el) {
    detachObservers();
    if (!el) {
      return;
    }
    if (typeof ResizeObserver !== "undefined") {
      resizeObserver = new ResizeObserver(() => scheduleReposition(true));
      resizeObserver.observe(el);
    }
    if (el.isContentEditable && typeof MutationObserver !== "undefined") {
      mutationObserver = new MutationObserver(() => {
        if (el === activeElement) {
          scheduleReposition(false);
        }
      });
      mutationObserver.observe(el, { childList: true, subtree: true, characterData: true });
    }
  }

  function detachObservers() {
    if (resizeObserver) {
      resizeObserver.disconnect();
      resizeObserver = null;
    }
    if (mutationObserver) {
      mutationObserver.disconnect();
      mutationObserver = null;
    }
  }

  function activateElement(el) {
    if (!el || el === activeElement) {
      return;
    }
    activeElement = el;
    prevParagraphs = null;
    dismissedKeys.clear();
    currentIssues = [];
    lastTextNonEmpty = getElementText(el).trim().length >= 2;
    closePopover();
    attachObservers(el);
    renderPill();
    scheduleAnalyze();
  }

  function scheduleAnalyze() {
    clearTimeout(debounceTimer);
    if (!activeElement) {
      return;
    }
    const trimmed = getElementText(activeElement).trim();
    lastTextNonEmpty = trimmed.length >= 2;
    if (!lastTextNonEmpty) {
      prevParagraphs = null;
      currentIssues = [];
      isAnalyzing = false;
      renderUnderlines();
      renderPill();
      return;
    }

    isAnalyzing = true;
    renderPill();

    const targetSnapshot = activeElement;
    debounceTimer = setTimeout(async () => {
      if (!activeElement || activeElement !== targetSnapshot || !activeElement.isConnected) {
        isAnalyzing = false;
        return;
      }
      const text = getElementText(activeElement);
      lastTextNonEmpty = text.trim().length >= 2;
      if (!lastTextNonEmpty) {
        prevParagraphs = null;
        currentIssues = [];
        isAnalyzing = false;
        renderUnderlines();
        renderPill();
        return;
      }
      const delta = computeSingleParagraphDelta(text);
      const payload = delta || { text, offset: 0, char_offset: 0, isDelta: false };
      const report = await sendMsg({
        type: "analyze",
        text: payload.text,
        offset: payload.offset,
        char_offset: payload.char_offset,
        fast_only: true,
        host: window.location.hostname || "",
      });
      isAnalyzing = false;
      if (activeElement !== targetSnapshot) {
        return;
      }
      if (!report || !report.ok || report.disabled) {
        isHostDisabled = Boolean(report && report.disabled);
        currentIssues = [];
        renderUnderlines();
        renderPill();
        return;
      }
      isHostDisabled = false;
      const incoming = (report.issues || []).filter(
        (issue) => !dismissedKeys.has(`${issue.rule_id}:${issue.start}:${issue.end}`)
      );
      if (payload.isDelta) {
        const kept = currentIssues.filter(
          (item) => item.end <= payload.offset || item.start >= payload.lineEndOffset
        );
        currentIssues = [...kept, ...incoming];
      } else {
        currentIssues = incoming;
      }
      if (currentIssues.length === 0 && popoverMode === "issue") {
        closePopover();
      } else if (popoverEl && !popoverEl.hidden && popoverMode === "pill") {
        popoverIssues = currentIssues;
        renderPopoverContent();
      }
      renderUnderlines();
      renderPill();
    }, DEBOUNCE_MS);
  }

  document.addEventListener(
    "focusin",
    (event) => {
      const editable = findEditableFromEvent(event);
      if (editable) {
        activateElement(editable);
      }
    },
    true
  );

  document.addEventListener(
    "input",
    (event) => {
      const editable = findEditableFromEvent(event);
      if (editable) {
        if (editable !== activeElement) {
          activateElement(editable);
        } else {
          scheduleAnalyze();
        }
      }
    },
    true
  );

  document.addEventListener(
    "keyup",
    (event) => {
      if (event.key === "Escape") {
        closePopover();
        return;
      }
      if (!activeElement) {
        const editable = findEditableFromEvent(event);
        if (editable) {
          activateElement(editable);
        }
      }
    },
    true
  );

  document.addEventListener(
    "mousedown",
    (event) => {
      const path = typeof event.composedPath === "function" ? event.composedPath() : [event.target];
      if (path.includes(hostEl)) {
        return;
      }
      if (popoverEl && !popoverEl.hidden) {
        closePopover();
      }
      const editable = findEditableFromEvent(event);
      if (editable) {
        activateElement(editable);
      } else if (activeElement && !path.includes(activeElement)) {
        // Softly hide pill when user clicks away to a non-editable area.
        setTimeout(() => {
          const deep = resolveEditableRoot(getDeepActiveElement());
          if (!deep) {
            activeElement = null;
            detachObservers();
            hideAllOverlay();
          }
        }, 40);
      }
    },
    true
  );

  window.addEventListener("scroll", () => scheduleReposition(true), true);
  window.addEventListener("resize", () => scheduleReposition(true));

  // Detect already-focused editable element on initial page load.
  const initialEditable = resolveEditableRoot(getDeepActiveElement());
  if (initialEditable) {
    activateElement(initialEditable);
  }
})();
