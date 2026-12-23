"use strict";

(() => {
  // Prevent double-injection in iframes or hot reloads.
  if (window.__GRAMMARCRAFT_OVERLAY_LOADED__) {
    return;
  }
  // Never mount an independent overlay inside Google Docs' hidden 1x1 keyboard iframe;
  // the top-frame Google Docs adapter attaches directly to its contentDocument.
  try {
    if (
      window !== window.top &&
      window.frameElement &&
      window.frameElement.classList &&
      window.frameElement.classList.contains("docs-texteventtarget-iframe")
    ) {
      return;
    }
  } catch (_err) {
    // Cross-origin frameElement access throws SecurityError; safe to ignore.
  }
  window.__GRAMMARCRAFT_OVERLAY_LOADED__ = true;

  const isFirefox = typeof browser !== "undefined";
  const api = isFirefox ? browser : chrome;
  const TextUtils =
    typeof globalThis !== "undefined" && globalThis.GrammarCraftTextUtils
      ? globalThis.GrammarCraftTextUtils
      : null;
  const IDLE_DEBOUNCE_MS = TextUtils ? TextUtils.IDLE_DEBOUNCE_MS : 850;
  const FOCUS_SETTLE_MS = TextUtils ? TextUtils.FOCUS_SETTLE_MS : 250;
  const PASTE_SETTLE_MS = TextUtils ? TextUtils.PASTE_SETTLE_MS : 450;
  const HOVER_OPEN_DELAY_MS = TextUtils ? TextUtils.HOVER_OPEN_DELAY_MS : 160;
  const HOVER_CLOSE_DELAY_MS = TextUtils ? TextUtils.HOVER_CLOSE_DELAY_MS : 260;
  const MIN_FIELD_WIDTH = 120;
  const MIN_FIELD_HEIGHT = 20;
  const VIEWPORT_MARGIN = 12;
  const SINGLE_WORD_RE = TextUtils ? TextUtils.SINGLE_WORD_RE : /^[\p{L}\p{M}'’-]{2,64}$/u;
  const NON_TYPING_KEYS = new Set([
    "Shift",
    "Control",
    "Alt",
    "AltGraph",
    "Meta",
    "OS",
    "CapsLock",
    "NumLock",
    "ScrollLock",
    "Escape",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "ContextMenu",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
  ]);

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
  let toastEl = null;
  let toastTimer = null;

  let currentIssues = [];
  let pendingWrite = null; // { el, abort } while a correction is being written
  // Editors that own their model apply input after the command returns.
  const WRITE_POLL_MS = 16;
  const WRITE_POLLS = 25; // about 400 ms
  const STABLE_POLLS = 5;
  const USER_INPUT_TYPE_RE = /^(insertReplacementText|insertFromDrop|insertFromPaste|insertCompositionText|history|deleteByCut|deleteByDrag)/;
  let dismissedKeys = new Set();
  let sessionDictionaryWords = new Set();
  let lastCheck = null; // { text, ok } for the last check that ended, good or bad
  let dismissedIssues = []; // anchored like the issues, so they follow the text
  const CHECK_TIMEOUT_MS = 20000;
  const CHECK_FAILED_MESSAGE = "Não foi possível verificar o texto.";
  let isTyping = false;
  let analysisSeq = 0;
  let lastPasteAt = 0;
  let isApplyingProgrammaticEdit = false;
  let isAnalyzing = false;
  let isHostDisabled = false;
  let isGoogleDocsMode = false;
  let gdocsAdapter = null;
  let popoverMode = null; // "pill" | "issue" | null
  let popoverAnchorRect = null;
  let popoverIssues = [];
  let lastTextNonEmpty = false;
  let rewriteState = {
    status: "idle", // "idle" | "loading" | "done" | "error"
    proposals: [],
    baseText: "",
    baseCharOffset: 0,
    message: "",
  };

  const SHADOW_STYLES = `
    :host {
      all: initial;
      position: fixed;
      inset: 0;
      pointer-events: none;
      z-index: 2147483647;
      font-family: -apple-system, BlinkMacSystemFont, "Inter", "Segoe UI", Roboto, system-ui, sans-serif;
      -webkit-font-smoothing: antialiased;
    }

    .gc-root {
      --gc-bg: rgba(255, 255, 255, 0.96);
      --gc-surface: rgba(248, 250, 252, 0.9);
      --gc-surface-hover: rgba(241, 245, 249, 0.95);
      --gc-border: rgba(15, 23, 42, 0.09);
      --gc-border-strong: rgba(15, 23, 42, 0.14);
      --gc-text: #0f172a;
      --gc-text-soft: #334155;
      --gc-muted: #64748b;
      --gc-shadow: 0 18px 44px -10px rgba(15, 23, 42, 0.18), 0 4px 12px -2px rgba(15, 23, 42, 0.07), 0 0 0 1px rgba(15, 23, 42, 0.04);
      --gc-pill-shadow: 0 3px 10px rgba(15, 23, 42, 0.16), 0 0 0 1.5px rgba(255, 255, 255, 0.92);
      --gc-accent: #0d9488;
      --gc-accent-hover: #0f766e;
      --gc-accent-soft: rgba(13, 148, 136, 0.1);
      --gc-accent-border: rgba(13, 148, 136, 0.24);
      --gc-ok: #0d9488;
      --gc-ok-hover: #0f766e;
      --gc-err: #e11d48;
      --gc-err-hover: #be123c;
      --gc-err-soft: rgba(225, 29, 72, 0.09);
      --gc-clarity: #2563eb;
      --gc-clarity-soft: rgba(37, 99, 235, 0.1);
      --gc-style: #7c3aed;
      --gc-style-soft: rgba(124, 58, 237, 0.09);
      --gc-style-border: rgba(124, 58, 237, 0.22);
      --gc-ghost-hover: rgba(15, 23, 42, 0.06);
      --gc-divider: rgba(15, 23, 42, 0.07);
      position: fixed;
      inset: 0;
      pointer-events: none;
    }

    .gc-root.gc-dark {
      --gc-bg: rgba(20, 24, 31, 0.96);
      --gc-surface: rgba(255, 255, 255, 0.045);
      --gc-surface-hover: rgba(255, 255, 255, 0.075);
      --gc-border: rgba(255, 255, 255, 0.095);
      --gc-border-strong: rgba(255, 255, 255, 0.16);
      --gc-text: #f1f5f9;
      --gc-text-soft: #cbd5e1;
      --gc-muted: #94a3b8;
      --gc-shadow: 0 22px 52px -10px rgba(0, 0, 0, 0.62), 0 6px 16px -2px rgba(0, 0, 0, 0.4), 0 0 0 1px rgba(255, 255, 255, 0.06);
      --gc-pill-shadow: 0 4px 14px rgba(0, 0, 0, 0.45), 0 0 0 1.5px rgba(20, 24, 31, 0.9);
      --gc-accent: #14b8a6;
      --gc-accent-hover: #2dd4bf;
      --gc-accent-soft: rgba(20, 184, 166, 0.15);
      --gc-accent-border: rgba(45, 212, 191, 0.28);
      --gc-ok: #14b8a6;
      --gc-ok-hover: #2dd4bf;
      --gc-err: #fb7185;
      --gc-err-hover: #f43f5e;
      --gc-err-soft: rgba(251, 113, 133, 0.14);
      --gc-clarity: #60a5fa;
      --gc-clarity-soft: rgba(96, 165, 250, 0.14);
      --gc-style: #a78bfa;
      --gc-style-soft: rgba(167, 139, 250, 0.15);
      --gc-style-border: rgba(167, 139, 250, 0.28);
      --gc-ghost-hover: rgba(255, 255, 255, 0.08);
      --gc-divider: rgba(255, 255, 255, 0.08);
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
      border-radius: 2px 2px 1px 1px;
      cursor: pointer;
      transition: background-color 140ms ease, border-bottom-color 140ms ease;
    }

    .gc-underline:hover {
      background-color: var(--gc-err-soft);
      border-radius: 3px;
    }

    .gc-underline-clarity {
      border-bottom-color: var(--gc-clarity);
    }

    .gc-underline-clarity:hover {
      background-color: var(--gc-clarity-soft);
    }

    .gc-underline-style {
      border-bottom-color: var(--gc-style);
    }

    .gc-underline-style:hover {
      background-color: var(--gc-style-soft);
    }

    .gc-pill {
      position: fixed;
      z-index: 2147483646;
      pointer-events: auto;
      display: inline-flex;
      align-items: center;
      justify-content: center;
      gap: 4px;
      min-width: 26px;
      height: 26px;
      padding: 0 7px;
      border-radius: 999px;
      border: 1px solid var(--gc-border);
      background: var(--gc-bg);
      color: var(--gc-accent);
      font: 700 11.5px/1 -apple-system, BlinkMacSystemFont, "Inter", "Segoe UI", Roboto, sans-serif;
      font-variant-numeric: tabular-nums;
      box-shadow: var(--gc-pill-shadow);
      backdrop-filter: blur(12px);
      -webkit-backdrop-filter: blur(12px);
      cursor: pointer;
      user-select: none;
      opacity: 0;
      transform: scale(0.86);
      transition:
        opacity 160ms ease,
        transform 180ms cubic-bezier(0.16, 1, 0.3, 1),
        background-color 160ms ease,
        color 160ms ease,
        box-shadow 160ms ease;
    }

    .gc-pill.gc-visible {
      opacity: 0.94;
      transform: scale(1);
    }

    .gc-pill.gc-visible:hover {
      opacity: 1;
      transform: translateY(-1px) scale(1.06);
      border-color: var(--gc-accent-border);
      box-shadow: 0 6px 16px rgba(15, 23, 42, 0.2), 0 0 0 1.5px var(--gc-accent-soft);
    }

    .gc-pill.gc-pill-issues {
      background: var(--gc-err);
      border-color: transparent;
      color: #ffffff;
      padding: 0 8px;
      box-shadow: 0 4px 12px rgba(225, 29, 72, 0.32), 0 0 0 1.5px rgba(255, 255, 255, 0.85);
    }

    .gc-root.gc-dark .gc-pill.gc-pill-issues {
      background: #e11d48;
      box-shadow: 0 4px 14px rgba(225, 29, 72, 0.45), 0 0 0 1.5px rgba(20, 24, 31, 0.92);
    }

    .gc-pill.gc-pill-issues:hover {
      background: var(--gc-err-hover);
      border-color: transparent;
      box-shadow: 0 6px 16px rgba(225, 29, 72, 0.42), 0 0 0 2px rgba(225, 29, 72, 0.22);
    }

    .gc-pill.gc-pill-failed {
      border: 2px solid #b45309;
      color: #b45309;
    }

    .gc-root.gc-dark .gc-pill.gc-pill-failed {
      border-color: #fbbf24;
      color: #fbbf24;
    }

    .gc-failed-card {
      display: flex;
      flex-direction: column;
      align-items: flex-start;
      gap: 8px;
      padding: 10px 12px;
      border: 1px solid var(--gc-border-strong);
      border-radius: 10px;
    }

    .gc-pill.gc-pill-busy {
      opacity: 0.88;
    }

    .gc-pill.gc-pill-typing {
      background: var(--gc-bg);
      color: var(--gc-muted);
      border-color: var(--gc-border);
      opacity: 0.68;
      min-width: 24px;
      height: 24px;
      padding: 0 6px;
    }

    .gc-pill.gc-pill-typing:hover {
      opacity: 0.92;
    }

    .gc-typing-dots {
      display: inline-flex;
      align-items: center;
      gap: 2.5px;
    }

    .gc-typing-dot {
      width: 3.5px;
      height: 3.5px;
      border-radius: 50%;
      background: currentColor;
      opacity: 0.72;
      display: block;
    }

    .gc-pill svg {
      width: 14px;
      height: 14px;
      display: block;
      flex-shrink: 0;
    }

    .gc-spinner {
      width: 12px;
      height: 12px;
      border-radius: 50%;
      border: 1.8px solid var(--gc-accent-soft);
      border-top-color: var(--gc-accent);
      animation: gc-spin 0.72s linear infinite;
    }

    @keyframes gc-spin {
      to { transform: rotate(360deg); }
    }

    .gc-popover {
      position: fixed;
      z-index: 2147483647;
      pointer-events: auto;
      width: 332px;
      max-width: calc(100vw - 24px);
      max-height: min(392px, calc(100vh - 24px));
      overflow-y: auto;
      scrollbar-width: thin;
      scrollbar-color: var(--gc-border-strong) transparent;
      border-radius: 14px;
      border: 1px solid var(--gc-border);
      background: var(--gc-bg);
      color: var(--gc-text);
      box-shadow: var(--gc-shadow);
      backdrop-filter: blur(18px) saturate(160%);
      -webkit-backdrop-filter: blur(18px) saturate(160%);
      font: 400 13px/1.45 -apple-system, BlinkMacSystemFont, "Inter", "Segoe UI", Roboto, sans-serif;
      opacity: 0;
      transform: translateY(5px) scale(0.975);
      transition:
        opacity 150ms ease,
        transform 180ms cubic-bezier(0.16, 1, 0.3, 1);
    }

    .gc-popover.gc-popover-compact {
      width: 312px;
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
      padding: 11px 13px 10px;
      border-bottom: 1px solid var(--gc-divider);
    }

    .gc-popover-brand {
      display: inline-flex;
      align-items: center;
      gap: 8px;
      min-width: 0;
    }

    .gc-brand-mark {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      width: 22px;
      height: 22px;
      border-radius: 7px;
      background: var(--gc-accent-soft);
      color: var(--gc-accent);
      flex-shrink: 0;
    }

    .gc-brand-mark.gc-mark-err {
      background: var(--gc-err-soft);
      color: var(--gc-err);
    }

    .gc-brand-mark svg {
      width: 13px;
      height: 13px;
      display: block;
    }

    .gc-brand-title {
      font-weight: 650;
      font-size: 12.5px;
      letter-spacing: -0.01em;
      color: var(--gc-text);
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }

    .gc-count-pill {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      height: 18px;
      padding: 0 6px;
      border-radius: 999px;
      background: var(--gc-err-soft);
      color: var(--gc-err);
      font-size: 11px;
      font-weight: 700;
      font-variant-numeric: tabular-nums;
      flex-shrink: 0;
    }

    .gc-header-actions {
      display: inline-flex;
      align-items: center;
      gap: 3px;
      flex-shrink: 0;
    }

    .gc-icon-btn {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      gap: 4px;
      min-width: 26px;
      height: 26px;
      padding: 0 6px;
      border-radius: 7px;
      border: none;
      background: transparent;
      color: var(--gc-muted);
      font-size: 11.5px;
      font-weight: 500;
      cursor: pointer;
      transition: background-color 120ms ease, color 120ms ease;
    }

    .gc-icon-btn svg {
      width: 13px;
      height: 13px;
      display: block;
      flex-shrink: 0;
    }

    .gc-icon-btn:hover {
      background: var(--gc-ghost-hover);
      color: var(--gc-text);
    }

    .gc-btn-fixall {
      display: inline-flex;
      align-items: center;
      gap: 4px;
      height: 25px;
      padding: 0 9px;
      border-radius: 7px;
      border: none;
      background: var(--gc-accent);
      color: #ffffff;
      font-weight: 600;
      font-size: 11.5px;
      letter-spacing: -0.005em;
      cursor: pointer;
      transition: background-color 120ms ease, transform 100ms ease;
    }

    .gc-btn-fixall:hover {
      background: var(--gc-accent-hover);
    }

    .gc-btn-fixall:active {
      transform: scale(0.97);
    }

    .gc-root.gc-dark .gc-btn-fixall {
      color: #042f2e;
    }

    .gc-popover-body {
      padding: 11px 13px 12px;
    }

    .gc-popover-compact .gc-popover-body {
      padding: 11px 13px 10px;
    }

    .gc-empty-card {
      display: flex;
      align-items: center;
      gap: 10px;
      padding: 6px 2px;
    }

    .gc-empty-icon {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      width: 30px;
      height: 30px;
      border-radius: 999px;
      background: var(--gc-accent-soft);
      color: var(--gc-accent);
      flex-shrink: 0;
    }

    .gc-empty-icon svg {
      width: 15px;
      height: 15px;
      display: block;
    }

    .gc-empty-title {
      font-weight: 650;
      font-size: 13px;
      color: var(--gc-text);
      line-height: 1.25;
    }

    .gc-empty-sub {
      font-size: 12px;
      color: var(--gc-muted);
      line-height: 1.35;
      margin-top: 1px;
    }

    .gc-issue-list {
      display: flex;
      flex-direction: column;
      gap: 8px;
    }

    .gc-issue-card {
      position: relative;
      padding: 9px 10px 9px 12px;
      border-radius: 10px;
      border: 1px solid var(--gc-border);
      background: var(--gc-surface);
      transition: border-color 130ms ease, background-color 130ms ease;
    }

    .gc-issue-card::before {
      content: "";
      position: absolute;
      left: 0;
      top: 8px;
      bottom: 8px;
      width: 3px;
      border-radius: 0 3px 3px 0;
      background: var(--gc-err);
    }

    .gc-issue-card.gc-cat-clarity::before {
      background: var(--gc-clarity);
    }

    .gc-issue-card.gc-cat-style::before {
      background: var(--gc-style);
    }

    .gc-issue-card:hover {
      border-color: var(--gc-border-strong);
      background: var(--gc-surface-hover);
    }

    .gc-quick-head {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 8px;
      margin-bottom: 9px;
    }

    .gc-cat-label {
      display: inline-flex;
      align-items: center;
      gap: 6px;
      font-size: 11.5px;
      font-weight: 600;
      color: var(--gc-muted);
      min-width: 0;
    }

    .gc-cat-dot {
      width: 7px;
      height: 7px;
      border-radius: 50%;
      background: var(--gc-err);
      flex-shrink: 0;
    }

    .gc-cat-dot.gc-cat-clarity {
      background: var(--gc-clarity);
    }

    .gc-cat-dot.gc-cat-style {
      background: var(--gc-style);
    }

    .gc-cat-title {
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }

    .gc-issue-top {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 6px;
      margin-bottom: 6px;
    }

    .gc-diff-row {
      display: flex;
      align-items: center;
      gap: 6px;
      flex-wrap: wrap;
      margin-bottom: 6px;
    }

    .gc-issue-snippet {
      display: inline-block;
      max-width: 140px;
      padding: 2px 6px;
      border-radius: 6px;
      background: var(--gc-err-soft);
      color: var(--gc-err);
      font-size: 12px;
      font-weight: 600;
      text-decoration: line-through;
      text-decoration-thickness: 1.5px;
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }

    .gc-diff-arrow {
      color: var(--gc-muted);
      font-size: 11.5px;
      opacity: 0.7;
      user-select: none;
    }

    .gc-btn-fix {
      display: inline-flex;
      align-items: center;
      gap: 5px;
      max-width: 100%;
      padding: 5px 11px;
      border-radius: 8px;
      border: none;
      background: var(--gc-accent);
      color: #ffffff;
      font-weight: 650;
      font-size: 12.5px;
      line-height: 1.2;
      letter-spacing: -0.005em;
      cursor: pointer;
      box-shadow: 0 1px 2px rgba(13, 148, 136, 0.22);
      transition: background-color 120ms ease, transform 100ms ease, box-shadow 120ms ease;
    }

    .gc-btn-fix svg {
      width: 12px;
      height: 12px;
      display: block;
      flex-shrink: 0;
    }

    .gc-btn-fix:hover {
      background: var(--gc-accent-hover);
      box-shadow: 0 3px 8px rgba(13, 148, 136, 0.28);
    }

    .gc-btn-fix:active {
      transform: scale(0.97);
    }

    .gc-root.gc-dark .gc-btn-fix {
      color: #042f2e;
    }

    .gc-btn-alt {
      display: inline-flex;
      align-items: center;
      padding: 4px 9px;
      border-radius: 8px;
      border: 1px solid var(--gc-accent-border);
      background: var(--gc-accent-soft);
      color: var(--gc-accent);
      font-weight: 600;
      font-size: 12px;
      cursor: pointer;
      transition: background-color 120ms ease, border-color 120ms ease;
    }

    .gc-btn-alt:hover {
      background: var(--gc-accent);
      border-color: var(--gc-accent);
      color: #ffffff;
    }

    .gc-root.gc-dark .gc-btn-alt:hover {
      color: #042f2e;
    }

    .gc-issue-desc {
      font-size: 12px;
      color: var(--gc-muted);
      line-height: 1.42;
      margin-bottom: 2px;
    }

    .gc-micro-actions {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 6px;
      margin-top: 9px;
      padding-top: 8px;
      border-top: 1px solid var(--gc-divider);
      flex-wrap: wrap;
    }

    .gc-micro-group {
      display: inline-flex;
      align-items: center;
      gap: 2px;
      flex-wrap: wrap;
    }

    .gc-card-micro {
      display: flex;
      align-items: center;
      gap: 4px;
      margin-top: 6px;
      flex-wrap: wrap;
    }

    .gc-ghost-btn {
      display: inline-flex;
      align-items: center;
      gap: 4px;
      height: 24px;
      padding: 0 7px;
      border-radius: 6px;
      border: none;
      background: transparent;
      color: var(--gc-muted);
      font-weight: 500;
      font-size: 11.5px;
      cursor: pointer;
      transition: background-color 120ms ease, color 120ms ease;
    }

    .gc-ghost-btn svg {
      width: 12px;
      height: 12px;
      display: block;
      flex-shrink: 0;
    }

    .gc-ghost-btn:hover {
      background: var(--gc-ghost-hover);
      color: var(--gc-text);
    }

    .gc-btn-primary {
      padding: 5px 11px;
      border-radius: 8px;
      border: none;
      background: var(--gc-accent);
      color: #ffffff;
      font-weight: 600;
      font-size: 12px;
      cursor: pointer;
      transition: background-color 120ms ease, transform 100ms ease;
    }

    .gc-btn-primary:hover {
      background: var(--gc-accent-hover);
    }

    .gc-btn-primary:active {
      transform: scale(0.97);
    }

    .gc-root.gc-dark .gc-btn-primary {
      color: #042f2e;
    }

    .gc-btn-secondary {
      padding: 5px 9px;
      border-radius: 8px;
      border: 1px solid var(--gc-border);
      background: transparent;
      color: var(--gc-text-soft);
      font-weight: 500;
      font-size: 11.5px;
      cursor: pointer;
      transition: background-color 120ms ease, border-color 120ms ease;
    }

    .gc-btn-secondary:hover {
      background: var(--gc-ghost-hover);
      border-color: var(--gc-border-strong);
    }

    .gc-toast {
      position: fixed;
      z-index: 2147483647;
      pointer-events: none;
      max-width: min(320px, calc(100vw - 24px));
      padding: 7px 12px;
      border-radius: 10px;
      border: 1px solid var(--gc-border);
      background: var(--gc-bg);
      color: var(--gc-text);
      box-shadow: var(--gc-shadow);
      backdrop-filter: blur(14px);
      -webkit-backdrop-filter: blur(14px);
      font: 600 12px/1.35 -apple-system, BlinkMacSystemFont, "Inter", "Segoe UI", Roboto, sans-serif;
      opacity: 0;
      transform: translateY(4px);
      transition: opacity 140ms ease, transform 160ms cubic-bezier(0.16, 1, 0.3, 1);
    }

    .gc-toast.gc-open {
      opacity: 1;
      transform: translateY(0);
    }

    .gc-toast[hidden] {
      display: none !important;
    }

    .gc-inline-toast {
      margin-bottom: 8px;
      padding: 6px 10px;
      border-radius: 8px;
      border: 1px solid var(--gc-accent-border);
      background: var(--gc-accent-soft);
      color: var(--gc-accent);
      font-size: 11.5px;
      font-weight: 600;
      line-height: 1.35;
    }

    .gc-gdocs-status {
      font-size: 11.5px;
      color: var(--gc-muted);
      margin-bottom: 8px;
      line-height: 1.4;
    }

    .gc-gdocs-footer,
    .gc-popover-footer {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 6px;
      margin-top: 10px;
      padding-top: 9px;
      border-top: 1px solid var(--gc-divider);
      flex-wrap: wrap;
    }

    .gc-btn-rewrite {
      display: inline-flex;
      align-items: center;
      gap: 5px;
      height: 26px;
      padding: 0 9px;
      border-radius: 8px;
      border: 1px solid var(--gc-style-border);
      background: var(--gc-style-soft);
      color: var(--gc-style);
      font-weight: 600;
      font-size: 11.5px;
      cursor: pointer;
      transition: background-color 120ms ease, border-color 120ms ease, transform 100ms ease;
    }

    .gc-btn-rewrite:hover:not(:disabled) {
      background: rgba(124, 58, 237, 0.16);
      border-color: rgba(124, 58, 237, 0.38);
    }

    .gc-btn-rewrite:active:not(:disabled) {
      transform: scale(0.98);
    }

    .gc-btn-rewrite:disabled {
      opacity: 0.58;
      cursor: wait;
    }

    .gc-rewrite-section {
      margin-top: 10px;
      padding-top: 9px;
      border-top: 1px solid var(--gc-divider);
    }

    .gc-rewrite-loading {
      display: flex;
      align-items: center;
      gap: 8px;
      font-size: 12px;
      color: var(--gc-muted);
      padding: 2px 0;
    }

    .gc-rewrite-spinner {
      width: 12px;
      height: 12px;
      border-radius: 50%;
      border: 1.8px solid var(--gc-style-soft);
      border-top-color: var(--gc-style);
      animation: gc-spin 0.72s linear infinite;
      flex-shrink: 0;
    }

    .gc-rewrite-empty {
      padding: 7px 10px;
      border-radius: 9px;
      background: var(--gc-accent-soft);
      border: 1px solid var(--gc-accent-border);
      color: var(--gc-accent);
      font-size: 12px;
      font-weight: 600;
    }

    .gc-rewrite-error {
      font-size: 12px;
      color: var(--gc-muted);
    }

    .gc-rewrite-card {
      position: relative;
      padding: 9px 10px 9px 12px;
      margin-top: 7px;
      border-radius: 10px;
      border: 1px solid var(--gc-border);
      background: var(--gc-surface);
    }

    .gc-rewrite-card::before {
      content: "";
      position: absolute;
      left: 0;
      top: 8px;
      bottom: 8px;
      width: 3px;
      border-radius: 0 3px 3px 0;
      background: var(--gc-style);
    }

    .gc-rewrite-card:first-child {
      margin-top: 0;
    }

    .gc-rewrite-card-head {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 6px;
      margin-bottom: 6px;
    }

    .gc-rewrite-label {
      font-size: 11px;
      font-weight: 650;
      color: var(--gc-style);
      letter-spacing: -0.005em;
    }

    .gc-rewrite-savings {
      padding: 1px 6px;
      border-radius: 999px;
      background: var(--gc-accent-soft);
      color: var(--gc-accent);
      font-size: 10.5px;
      font-weight: 700;
      font-variant-numeric: tabular-nums;
    }

    .gc-rewrite-orig {
      font-size: 11.5px;
      color: var(--gc-muted);
      text-decoration: line-through;
      margin-bottom: 4px;
      word-break: break-word;
      opacity: 0.85;
    }

    .gc-rewrite-next {
      font-size: 12.5px;
      font-weight: 600;
      color: var(--gc-text);
      line-height: 1.4;
      margin-bottom: 5px;
      word-break: break-word;
    }

    .gc-rewrite-reason {
      font-size: 11.5px;
      color: var(--gc-muted);
      margin-bottom: 8px;
    }
  `;

  // Original minimal vector glyphs for the GrammarCraft floating pill & popover.
  const SVG_BRAND_MARK =
    '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12.5 5.4A5.2 5.2 0 1 0 13 9.2H8.4"/><path d="M9.6 10.2l1.6 1.6 3-3.2"/></svg>';
  const SVG_CHECK =
    '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.5 8.5L6.5 11.5L12.5 4.8"/></svg>';
  const SVG_ALERT =
    '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2.2l6.2 11.3H1.8z"/><path d="M8 6.4v3.2M8 11.6v.1"/></svg>';
  const SVG_BOOK_PLUS =
    '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 3.5h5.2a2 2 0 0 1 2 2v7.5H4.5A1.5 1.5 0 0 1 3 11.5v-8z"/><path d="M11.5 6.5h3M13 5v3"/></svg>';
  const SVG_DISMISS =
    '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4.2 4.2l7.6 7.6M11.8 4.2l-7.6 7.6"/></svg>';
  const SVG_PAUSE =
    '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M6 4.2v7.6M10 4.2v7.6"/></svg>';
  const SVG_CLOSE =
    '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M4.5 4.5l7 7M11.5 4.5l-7 7"/></svg>';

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

  // The overlay answers the user only, never events made by a page script.
  function onUser(target, type, handler) {
    target.addEventListener(type, (event) => {
      if (event.isTrusted) {
        handler(event);
      }
    });
  }

  // A rejected, missing or late reply is a failed check.
  async function requestCheck(msg) {
    let timer;
    const late = new Promise((resolve) => {
      timer = setTimeout(resolve, CHECK_TIMEOUT_MS);
    });
    try {
      return await Promise.race([sendMsg(msg), late]);
    } catch (_err) {
      return null;
    } finally {
      clearTimeout(timer);
    }
  }

  function recordCheck(text, ok) {
    if (!ok && (!lastCheck || lastCheck.ok)) {
      showFloatingToast(CHECK_FAILED_MESSAGE, 6000);
    }
    lastCheck = { text, ok };
  }

  // "ok" or "failed" only for exactly this text; anything else has not been checked.
  function checkStatus(text) {
    if (!lastCheck || lastCheck.text !== text) {
      return "pending";
    }
    return lastCheck.ok ? "ok" : "failed";
  }

  function createFailureCard(onRetry) {
    const card = document.createElement("div");
    card.className = "gc-failed-card";
    const message = document.createElement("div");
    message.textContent = CHECK_FAILED_MESSAGE;
    card.appendChild(message);
    const retry = document.createElement("button");
    retry.type = "button";
    retry.className = "gc-btn-rewrite";
    retry.textContent = "Tentar de novo";
    onUser(retry, "click", onRetry);
    card.appendChild(retry);
    return card;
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
    return readRichText(el).text;
  }

  function readRichText(el) {
    return TextUtils.textModel(el, (node) =>
      window.getComputedStyle ? window.getComputedStyle(node) : null
    );
  }

  function utf8ByteToCharIndex(text, byteIndex) {
    if (TextUtils && typeof TextUtils.utf8ByteToCharIndex === "function") {
      return TextUtils.utf8ByteToCharIndex(text, byteIndex);
    }
    const encoder = new TextEncoder();
    const decoder = new TextDecoder("utf-8");
    const bytes = encoder.encode(text);
    const clamped = Math.max(0, Math.min(bytes.length, byteIndex));
    return decoder.decode(bytes.slice(0, clamped)).length;
  }

  function applyUtf8ByteReplacement(text, byteStart, byteEnd, replacement) {
    if (TextUtils && typeof TextUtils.applyUtf8ByteReplacement === "function") {
      return TextUtils.applyUtf8ByteReplacement(text, byteStart, byteEnd, replacement);
    }
    const encoder = new TextEncoder();
    const decoder = new TextDecoder("utf-8");
    const bytes = encoder.encode(text);
    const before = decoder.decode(bytes.slice(0, byteStart));
    const after = decoder.decode(bytes.slice(byteEnd));
    return `${before}${replacement}${after}`;
  }

  function rangeFor(model, start, end) {
    const at = TextUtils.locateSpan(model, start, end);
    if (!at) {
      return null;
    }
    try {
      const range = document.createRange();
      range.setStart(at.startNode, at.startOffset);
      range.setEnd(at.endNode, at.endOffset);
      return range;
    } catch (_err) {
      return null;
    }
  }

  // Ties an issue to the exact text and UTF-16 offsets it is valid for.
  function anchorIssue(issue, snapshot, start, end) {
    return {
      ...issue,
      start: TextUtils.charIndexToUtf8Byte(snapshot, start),
      end: TextUtils.charIndexToUtf8Byte(snapshot, end),
      at: { snapshot, start, end, expected: snapshot.slice(start, end) },
    };
  }

  function anchorReported(issue, snapshot) {
    return anchorIssue(
      issue,
      snapshot,
      utf8ByteToCharIndex(snapshot, issue.start),
      utf8ByteToCharIndex(snapshot, issue.end)
    );
  }

  // Keeps only the issues whose place is provably unaffected by the change to `text`.
  function rebaseIssues(issues, text) {
    const kept = [];
    for (const issue of issues) {
      const at = issue.at;
      if (!at) {
        continue;
      }
      const start = TextUtils.rebaseOffset(at.snapshot, text, at.start, at.end);
      if (start !== null) {
        kept.push(anchorIssue(issue, text, start, start + at.end - at.start));
      }
    }
    return kept;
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

  const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

  // A word left selected by a write that did not happen would be replaced by the next key.
  function releaseSelection() {
    const sel = window.getSelection();
    if (sel && sel.rangeCount && !sel.isCollapsed && typeof sel.collapseToEnd === "function") {
      sel.collapseToEnd();
    }
  }

  function abortWrite(why) {
    if (pendingWrite && !pendingWrite.abort) {
      releaseSelection();
      pendingWrite.abort = why;
    }
  }

  function selectionHolds(sel, expected) {
    const flat = (text) => text.replace(/[\u00a0\r\n]/g, " ");
    return sel.rangeCount > 0 && flat(String(sel.getRangeAt(0))) === flat(expected);
  }

  function announceInput(el, range, text) {
    const init = {
      bubbles: true,
      cancelable: true,
      composed: true,
      inputType: text ? "insertText" : "deleteContentBackward",
      data: text || null,
    };
    if (typeof StaticRange === "function") {
      const { startContainer, startOffset, endContainer, endOffset } = range;
      init.targetRanges = [
        new StaticRange({ startContainer, startOffset, endContainer, endOffset }),
      ];
    }
    return el.dispatchEvent(new InputEvent("beforeinput", init)) === false;
  }

  // Waits, within a bound, for the editor to show the result of the one write made.
  async function awaitWrite(el, before, wanted, op) {
    let last = before;
    let stable = 0;
    for (let poll = 0; ; poll += 1) {
      if (!el.isConnected) {
        return "interrupted";
      }
      const actual = getElementText(el);
      if (actual === wanted) {
        return "";
      }
      if (op.abort) {
        return "interrupted";
      }
      stable = actual === last ? stable + 1 : 0;
      last = actual;
      if (poll >= WRITE_POLLS || (actual !== before && stable >= STABLE_POLLS)) {
        return actual === before ? "rejected" : "unexpected";
      }
      await pause(WRITE_POLL_MS);
    }
  }

  // Selects exactly the edit's range in a rich editor and types over it. Never writes twice.
  async function writeRichEdit(el, edit, op) {
    el.focus();
    const model = readRichText(el);
    if (!TextUtils.editMatches(model.text, edit)) {
      return "changed";
    }
    const range = /[\r\n]/.test(edit.replacement) ? null : rangeFor(model, edit.start, edit.end);
    const sel = window.getSelection();
    if (!range || !sel || !document.execCommand) {
      return "unmappable";
    }
    sel.removeAllRanges();
    sel.addRange(range);
    if (!selectionHolds(sel, edit.expected)) {
      return "unmappable";
    }
    // The browser reports the selection later, and a key pressed meanwhile would replace the
    // word. Tell the editor now and write in this same task.
    document.dispatchEvent(new Event("selectionchange"));
    if (getElementText(el) !== model.text) {
      return "changed";
    }
    if (!selectionHolds(sel, edit.expected)) {
      return "unmappable";
    }
    // Editors that own their model act on `beforeinput`, which execCommand may not send.
    // Offer it first; type natively only if nobody claimed it, so there is one write.
    const claimed = announceInput(el, range, edit.replacement);
    if (!claimed && getElementText(el) === model.text) {
      if (edit.replacement) {
        document.execCommand("insertText", false, edit.replacement);
      } else {
        document.execCommand("delete", false);
      }
    }
    const wanted =
      model.text.slice(0, edit.start) +
      edit.replacement.replace(/\u00a0/g, " ") +
      model.text.slice(edit.end);
    return awaitWrite(el, model.text, wanted, op);
  }

  // The only write path into a page field. `edits` carry UTF-16 offsets into `snapshot`
  // plus the text expected there; anything that cannot be proven is refused.
  async function applyEdits(el, snapshot, edits, op) {
    const ordered = [];
    for (const edit of [...edits].sort((a, b) => b.start - a.start)) {
      if (!ordered.length || edit.end <= ordered[ordered.length - 1].start) {
        ordered.push(edit);
      }
    }
    const result = { ok: false, reason: "changed", total: ordered.length, done: [], text: snapshot };
    if (
      !el ||
      !el.isConnected ||
      !ordered.length ||
      getElementText(el) !== snapshot ||
      !ordered.every((edit) => TextUtils.editMatches(snapshot, edit))
    ) {
      return result;
    }
    const splice = (text, edit) =>
      text.slice(0, edit.start) + edit.replacement + text.slice(edit.end);

    isApplyingProgrammaticEdit = true;
    try {
      if (el.tagName === "TEXTAREA" || el.tagName === "INPUT") {
        const updated = ordered.reduce(splice, snapshot);
        if (el.readOnly || el.disabled) {
          return { ...result, reason: "rejected" };
        }
        if (el.maxLength >= 0 && updated.length > el.maxLength) {
          return { ...result, reason: "rejected" };
        }
        typeIntoField(el, snapshot, updated, ordered);
        if (el.value !== updated) {
          return { ...result, reason: "unexpected" };
        }
        return { ...result, ok: true, reason: "", done: ordered, text: updated };
      }

      for (const edit of ordered) {
        if (result.done.length) {
          await pause(WRITE_POLL_MS); // Let the editor settle; nothing is selected by us here.
        }
        const gone = op.abort || !el.isConnected || activeElement !== el;
        const reason = gone ? "interrupted" : await writeRichEdit(el, edit, op);
        if (reason) {
          if (reason !== "interrupted") {
            releaseSelection();
          }
          return { ...result, reason };
        }
        result.done.push(edit);
        result.text = splice(result.text, edit);
      }
      return { ...result, ok: true, reason: "" };
    } finally {
      isApplyingProgrammaticEdit = false;
    }
  }

  const REFUSAL_MESSAGES = {
    changed: "O texto mudou. Verificando de novo…",
    unmappable: "Não dá para aplicar neste trecho com segurança.",
    rejected: "O editor não aceitou a alteração.",
    unexpected: "O editor alterou o texto de forma inesperada. Confira (Ctrl+Z desfaz).",
    interrupted: "Aplicação interrompida. Confira o texto.",
  };

  function reportRefusal(el, snapshot, result) {
    // "Nothing changed" is only said when the field still holds the analyzed text.
    let prefix = el && el.isConnected && getElementText(el) === snapshot ? "Nada foi alterado. " : "";
    if (result.total > 1) {
      prefix = `Aplicadas ${result.done.length} de ${result.total} correções. `;
    }
    showFloatingToast(prefix + REFUSAL_MESSAGES[result.reason], 6000);
  }

  // Writes, then retires every offset the write (or the refusal) made stale.
  async function commitEdits(el, snapshot, edits) {
    if (pendingWrite) {
      showFloatingToast("Aguarde a correção anterior terminar.");
      return { ok: false, reason: "busy" };
    }
    const op = { el, abort: "" };
    pendingWrite = op;
    // Nothing analyzed before or during the write may be applied.
    clearTimeout(debounceTimer);
    debounceTimer = null;
    lastCheck = null;
    analysisSeq += 1;
    isAnalyzing = false;
    clearUnderlinesWhileTyping();
    let result;
    try {
      result = await applyEdits(el, snapshot, edits, op);
    } finally {
      pendingWrite = null;
    }
    if (!result.ok) {
      reportRefusal(el, snapshot, result);
    }
    if (activeElement !== el) {
      return result; // The issues on screen now belong to another field.
    }
    if (result.ok && !op.abort) {
      // `done` is ordered last to first, so each shift leaves the earlier offsets intact.
      for (const edit of result.done) {
        const shift = edit.replacement.length - (edit.end - edit.start);
        currentIssues = currentIssues
          .filter((i) => i.at && (i.at.end <= edit.start || i.at.start >= edit.end))
          .map((i) =>
            i.at.start >= edit.end
              ? { ...i, at: { ...i.at, start: i.at.start + shift, end: i.at.end + shift } }
              : i
          );
      }
      currentIssues = currentIssues.map((i) => anchorIssue(i, result.text, i.at.start, i.at.end));
    } else {
      currentIssues = [];
    }
    popoverIssues = currentIssues;
    renderUnderlines();
    renderPill();
    // While the user types, their own debounce will run the next analysis.
    scheduleAnalyze(FOCUS_SETTLE_MS);
    return result;
  }

  function issueEdit(issue, replacement) {
    const at = issue.at || {};
    return { start: at.start, end: at.end, expected: at.expected, replacement };
  }

  function replaceSingleIssue(el, issue, replacement) {
    return commitEdits(el, issue.at && issue.at.snapshot, [issueEdit(issue, replacement)]);
  }

  function applyAllFixesInElement(el, issues) {
    const actionable = issues.filter(
      (i) => Array.isArray(i.replacements) && i.replacements.length > 0
    );
    if (!actionable.length) {
      return;
    }
    const snapshot = actionable[0].at && actionable[0].at.snapshot;
    commitEdits(
      el,
      snapshot,
      actionable.map((i) => issueEdit(i, i.replacements[0]))
    );
  }

  // Types the change as one native edit, so the field's own undo reverts it.
  function typeIntoField(el, before, updated, ordered) {
    const start = ordered[ordered.length - 1].start;
    const end = ordered[0].end;
    const inserted = updated.slice(start, updated.length - (before.length - end));
    let selected = false;
    try {
      el.focus();
      el.setSelectionRange(start, end);
      selected = true;
    } catch (_err) {
      // Some input types (e.g. email) have no selection API.
    }
    if (!selected || !document.execCommand) {
      const single = ordered.length === 1;
      setInputOrTextareaValue(el, updated, single ? start + inserted.length : null);
      return;
    }
    document.execCommand(inserted ? "insertText" : "delete", false, inserted);
    el.dispatchEvent(new Event("change", { bubbles: true }));
  }

  function isNonTypingKeyEvent(event) {
    if (!event) {
      return true;
    }
    const key = String(event.key || "");
    if (!key || NON_TYPING_KEYS.has(key)) {
      return true;
    }
    if ((event.ctrlKey || event.metaKey) && !event.altKey) {
      const lower = key.toLowerCase();
      if (
        lower !== "v" &&
        lower !== "x" &&
        lower !== "z" &&
        lower !== "y" &&
        key !== "Backspace" &&
        key !== "Delete"
      ) {
        return true;
      }
    }
    return false;
  }

  function getIssueSnippet(text, issue) {
    if (!text || !issue) {
      return "";
    }
    if (issue.at) {
      return issue.at.expected.trim();
    }
    if (
      typeof issue.start === "number" &&
      typeof issue.end === "number" &&
      issue.end > issue.start
    ) {
      const cStart = utf8ByteToCharIndex(text, issue.start);
      const cEnd = utf8ByteToCharIndex(text, issue.end);
      if (cEnd > cStart) {
        return text.slice(cStart, cEnd).trim();
      }
    }
    return "";
  }

  function isSingleWordSnippet(snippet) {
    if (TextUtils && typeof TextUtils.isSingleWordSnippet === "function") {
      return TextUtils.isSingleWordSnippet(snippet);
    }
    return typeof snippet === "string" && SINGLE_WORD_RE.test(snippet.trim());
  }

  function resetRewriteState() {
    rewriteState = {
      status: "idle",
      proposals: [],
      baseText: "",
      baseCharOffset: 0,
      message: "",
    };
  }

  function clearUnderlinesWhileTyping() {
    if (underlineLayerEl) {
      underlineLayerEl.innerHTML = "";
      underlineLayerEl.hidden = true;
    }
  }

  function filterIssuesAgainstSessionDict(issues, text) {
    if (!Array.isArray(issues) || issues.length === 0 || sessionDictionaryWords.size === 0) {
      return issues || [];
    }
    return issues.filter((item) => {
      const snippet = getIssueSnippet(text, item).toLowerCase();
      return !snippet || !sessionDictionaryWords.has(snippet);
    });
  }

  async function addWordToPersonalDictionary(word, textForFiltering) {
    const clean = String(word || "").trim();
    const normalized = clean.toLowerCase();
    if (!normalized) {
      return;
    }
    closePopover();
    const reply = await sendMsg({
      type: "addDictionaryWord",
      action: "addDictionaryWord",
      word: clean,
    }).catch(() => null);
    if (!reply || !reply.ok) {
      showFloatingToast(
        reply && reply.full
          ? `Dicionário pessoal cheio: "${clean}" não foi adicionada.`
          : `Não foi possível adicionar "${clean}" ao dicionário.`,
        6000
      );
      return;
    }
    sessionDictionaryWords.add(normalized);
    const text =
      !isGoogleDocsMode && activeElement ? getElementText(activeElement) : textForFiltering;
    currentIssues = filterIssuesAgainstSessionDict(currentIssues, text);
    popoverIssues = currentIssues;
    if (!isGoogleDocsMode) {
      renderUnderlines();
    }
    renderPill();
    showFloatingToast(`"${clean}" adicionada ao dicionário`);
  }

  function extractRewriteTargetFromElement(el) {
    const fullText = getElementText(el);
    if (!fullText || fullText.trim().length < 2) {
      return { text: "", baseCharOffset: 0 };
    }
    if (fullText.length <= 4000) {
      return { text: fullText, baseCharOffset: 0 };
    }
    // For very long fields, isolate the paragraph around the focused issue (or tail).
    let anchorChar = fullText.length;
    if (popoverIssues && popoverIssues.length === 1) {
      const issue = popoverIssues[0];
      if (issue.at) {
        anchorChar = Math.min(fullText.length, issue.at.start);
      } else if (typeof issue.start === "number") {
        anchorChar = utf8ByteToCharIndex(fullText, issue.start);
      }
    }
    const prevNl = fullText.lastIndexOf("\n", Math.max(0, anchorChar - 1));
    const start = prevNl === -1 ? 0 : prevNl + 1;
    const nextNl = fullText.indexOf("\n", anchorChar);
    const end = nextNl === -1 ? fullText.length : nextNl;
    const slice = fullText.slice(start, end);
    if (slice.trim().length >= 2) {
      return { text: slice, baseCharOffset: start };
    }
    const tailStart = Math.max(0, fullText.length - 4000);
    return { text: fullText.slice(tailStart), baseCharOffset: tailStart };
  }

  async function applyRewriteProposalInElement(el, snapshot, baseText, proposal, baseCharOffset = 0) {
    if (!el || !proposal || typeof proposal.rewritten !== "string") {
      return false;
    }
    // Proposal byte offsets are relative to the text that was sent for rewriting.
    const hasSpan =
      typeof proposal.start === "number" &&
      typeof proposal.end === "number" &&
      String(snapshot).slice(baseCharOffset, baseCharOffset + baseText.length) === baseText;
    const edit = {
      start: hasSpan ? baseCharOffset + utf8ByteToCharIndex(baseText, proposal.start) : -1,
      end: hasSpan ? baseCharOffset + utf8ByteToCharIndex(baseText, proposal.end) : -1,
      expected: proposal.original,
      replacement: proposal.rewritten,
    };
    return (await commitEdits(el, snapshot, [edit])).ok;
  }

  async function requestSentenceRewrite(targetText, baseCharOffset = 0) {
    const clean = String(targetText || "");
    if (clean.trim().length < 2) {
      rewriteState = {
        status: "done",
        proposals: [],
        baseText: clean,
        baseCharOffset,
        message: "Digite uma frase para melhorar a clareza.",
      };
      renderPopoverContent();
      positionUi();
      return;
    }
    const reqSeq = analysisSeq;
    const snapshot = activeElement ? getElementText(activeElement) : "";
    rewriteState = {
      status: "loading",
      proposals: [],
      baseText: clean,
      baseCharOffset,
      message: "",
    };
    renderPopoverContent();
    positionUi();

    const res = await sendMsg({
      type: "rewrite",
      action: "rewrite",
      text: clean,
    });
    if (!popoverEl || popoverEl.hidden || isTyping || reqSeq !== analysisSeq) {
      return;
    }
    if (!res || !res.ok) {
      rewriteState = {
        status: "error",
        proposals: [],
        baseText: clean,
        baseCharOffset,
        message: (res && res.error) || "Não foi possível gerar sugestão de reescrita.",
      };
    } else {
      const proposals = Array.isArray(res.proposals) ? res.proposals : [];
      rewriteState = {
        status: "done",
        proposals,
        snapshot,
        baseText: clean,
        baseCharOffset,
        message: proposals.length === 0 ? "Frase já está clara e concisa!" : "",
      };
    }
    renderPopoverContent();
    positionUi();
  }

  function renderRewriteSection(bodyEl, onApplyProposal) {
    if (!rewriteState || rewriteState.status === "idle") {
      return;
    }
    const section = document.createElement("div");
    section.className = "gc-rewrite-section";

    if (rewriteState.status === "loading") {
      const loading = document.createElement("div");
      loading.className = "gc-rewrite-loading";
      const spin = document.createElement("span");
      spin.className = "gc-rewrite-spinner";
      loading.appendChild(spin);
      const txt = document.createElement("span");
      txt.textContent = "Analisando clareza da frase…";
      loading.appendChild(txt);
      section.appendChild(loading);
      bodyEl.appendChild(section);
      return;
    }

    if (rewriteState.status === "error") {
      const errEl = document.createElement("div");
      errEl.className = "gc-rewrite-error";
      errEl.textContent = rewriteState.message || "Não foi possível melhorar a frase.";
      section.appendChild(errEl);
      bodyEl.appendChild(section);
      return;
    }

    if (!rewriteState.proposals.length) {
      const empty = document.createElement("div");
      empty.className = "gc-rewrite-empty";
      empty.textContent = rewriteState.message || "Frase já está clara e concisa!";
      section.appendChild(empty);
      bodyEl.appendChild(section);
      return;
    }

    for (const proposal of rewriteState.proposals.slice(0, 3)) {
      const card = document.createElement("div");
      card.className = "gc-rewrite-card";

      const head = document.createElement("div");
      head.className = "gc-rewrite-card-head";
      const badge = document.createElement("span");
      badge.className = "gc-rewrite-label";
      badge.textContent = "✨ Melhorar frase";
      head.appendChild(badge);

      if (typeof proposal.savings_chars === "number" && proposal.savings_chars > 0) {
        const savings = document.createElement("span");
        savings.className = "gc-rewrite-savings";
        savings.textContent = `-${proposal.savings_chars} caracteres`;
        head.appendChild(savings);
      }
      card.appendChild(head);

      if (proposal.original) {
        const orig = document.createElement("div");
        orig.className = "gc-rewrite-orig";
        orig.textContent = proposal.original;
        card.appendChild(orig);
      }

      const next = document.createElement("div");
      next.className = "gc-rewrite-next";
      next.textContent = proposal.rewritten;
      card.appendChild(next);

      if (proposal.reason) {
        const reason = document.createElement("div");
        reason.className = "gc-rewrite-reason";
        reason.textContent = proposal.reason;
        card.appendChild(reason);
      }

      const actions = document.createElement("div");
      actions.className = "gc-issue-actions";

      const applyBtn = document.createElement("button");
      applyBtn.type = "button";
      applyBtn.className = "gc-btn-primary";
      applyBtn.textContent = "Aplicar";
      onUser(applyBtn, "click", () => {
        onApplyProposal(proposal, rewriteState.baseText, rewriteState.baseCharOffset);
      });
      actions.appendChild(applyBtn);

      card.appendChild(actions);
      section.appendChild(card);
    }

    bodyEl.appendChild(section);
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
    shadowRoot = hostEl.attachShadow({ mode: "closed" });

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
    pillEl.setAttribute("aria-label", "GrammarCraft");
    pillEl.hidden = true;
    // Prevent focus theft when clicking the badge inside chat/rich editors.
    onUser(pillEl, "mousedown", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
    });
    onUser(pillEl, "click", (ev) => {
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
    popoverEl.setAttribute("role", "dialog");
    popoverEl.setAttribute("aria-label", "Sugestões do GrammarCraft");
    popoverEl.hidden = true;
    onUser(popoverEl, "mousedown", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
    });
    onUser(popoverEl, "mouseenter", () => {
      clearTimeout(hoverCloseTimer);
    });
    onUser(popoverEl, "mouseleave", () => {
      if (popoverMode === "issue") {
        scheduleHoverClose();
      }
    });
    rootWrapEl.appendChild(popoverEl);

    toastEl = document.createElement("div");
    toastEl.className = "gc-toast";
    toastEl.setAttribute("role", "status");
    toastEl.setAttribute("aria-live", "polite");
    toastEl.hidden = true;
    rootWrapEl.appendChild(toastEl);

    (document.documentElement || document.body).appendChild(hostEl);
  }

  function closePopover() {
    clearTimeout(hoverOpenTimer);
    clearTimeout(hoverCloseTimer);
    popoverMode = null;
    popoverAnchorRect = null;
    resetRewriteState();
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
    if (isGoogleDocsMode && gdocsAdapter) {
      gdocsAdapter.positionUi();
      return;
    }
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
      const defaultW = popoverMode === "issue" ? 312 : 332;
      const popW = popoverEl.offsetWidth || defaultW;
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
    if (toastEl) {
      clearTimeout(toastTimer);
      toastEl.classList.remove("gc-open");
      toastEl.hidden = true;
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

    onUser(mark, "mousedown", (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
    });
    onUser(mark, "mouseenter", () => {
      clearTimeout(hoverCloseTimer);
      clearTimeout(hoverOpenTimer);
      hoverOpenTimer = setTimeout(() => {
        openPopover([issue], mark.getBoundingClientRect(), "issue");
      }, HOVER_OPEN_DELAY_MS);
    });
    onUser(mark, "mouseleave", () => {
      clearTimeout(hoverOpenTimer);
      scheduleHoverClose();
    });
    onUser(mark, "click", (ev) => {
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
    if (
      isTyping ||
      !activeElement ||
      !activeElement.isConnected ||
      currentIssues.length === 0 ||
      isHostDisabled
    ) {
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

    const model = activeElement.isContentEditable ? readRichText(activeElement) : null;
    const text = model ? model.text : getElementText(activeElement);
    // Offsets from an older text would underline the wrong words.
    const current = currentIssues.filter((i) => i.at && i.at.snapshot === text).slice(0, 16);
    if (model) {
      for (const issue of current) {
        const range = rangeFor(model, issue.at.start, issue.at.end);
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
      for (const issue of current) {
        const cStart = issue.at.start;
        const cEnd = issue.at.end;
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

  function renderTypingDots(container) {
    const wrap = document.createElement("span");
    wrap.className = "gc-typing-dots";
    for (let i = 0; i < 3; i += 1) {
      const dot = document.createElement("span");
      dot.className = "gc-typing-dot";
      wrap.appendChild(dot);
    }
    container.appendChild(wrap);
  }

  function renderPill() {
    if (isGoogleDocsMode && gdocsAdapter) {
      gdocsAdapter.renderPill();
      return;
    }
    ensureUi();
    if (!activeElement || !activeElement.isConnected || isHostDisabled) {
      hideAllOverlay();
      return;
    }
    const count = currentIssues.length;
    const status = checkStatus(getElementText(activeElement));
    const failed = !isTyping && !isAnalyzing && status === "failed";
    pillEl.classList.toggle("gc-pill-typing", isTyping);
    pillEl.classList.toggle("gc-pill-failed", failed);
    pillEl.classList.toggle("gc-pill-issues", !isTyping && !failed && count > 0);
    pillEl.classList.toggle("gc-pill-busy", !isTyping && isAnalyzing);
    pillEl.innerHTML = "";

    if (isTyping) {
      // Calm, steady indicator while typing: never flash red counts or a busy spinner mid-word.
      renderTypingDots(pillEl);
      pillEl.title = "GrammarCraft: aguardando pausa na digitação…";
    } else if (failed) {
      pillEl.innerHTML = SVG_ALERT;
      pillEl.title = `GrammarCraft: ${CHECK_FAILED_MESSAGE} Clique para tentar de novo.`;
    } else if (count > 0) {
      pillEl.textContent = count > 99 ? "99+" : String(count);
      pillEl.title = `GrammarCraft: ${count} ${count === 1 ? "sugestão" : "sugestões"}`;
    } else if (!isAnalyzing && status === "ok") {
      pillEl.innerHTML = SVG_BRAND_MARK;
      pillEl.title = "GrammarCraft: tudo certo — clique para melhorar frases";
    } else {
      const spin = document.createElement("span");
      spin.className = "gc-spinner";
      pillEl.appendChild(spin);
      pillEl.title = "GrammarCraft: analisando…";
    }
    pillEl.setAttribute("aria-label", pillEl.title);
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

  function issueCategoryTone(category) {
    const cat = String(category || "").toLowerCase();
    if (cat.includes("clarity")) {
      return "gc-cat-clarity";
    }
    if (cat.includes("style") || cat.includes("tone")) {
      return "gc-cat-style";
    }
    return "";
  }

  function createDiffRow(snippet, replacements, onApply, buttonTitle) {
    const row = document.createElement("div");
    row.className = "gc-diff-row";

    const cleanSnippet = snippet && snippet.length <= 42 ? snippet : "";
    if (cleanSnippet) {
      const orig = document.createElement("span");
      orig.className = "gc-issue-snippet";
      orig.textContent = cleanSnippet;
      row.appendChild(orig);
    }

    if (Array.isArray(replacements) && replacements.length > 0) {
      if (cleanSnippet) {
        const arrow = document.createElement("span");
        arrow.className = "gc-diff-arrow";
        arrow.textContent = "→";
        arrow.setAttribute("aria-hidden", "true");
        row.appendChild(arrow);
      }
      replacements.slice(0, 2).forEach((rep, idx) => {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = idx === 0 ? "gc-btn-fix" : "gc-btn-alt";
        if (idx === 0) {
          btn.innerHTML = SVG_CHECK;
          const labelSpan = document.createElement("span");
          labelSpan.textContent = rep;
          btn.appendChild(labelSpan);
        } else {
          btn.textContent = rep;
        }
        if (buttonTitle) {
          btn.title = buttonTitle;
        }
        onUser(btn, "click", () => onApply(rep));
        row.appendChild(btn);
      });
    }

    return row;
  }

  function createDictButton(snippet, onAdd) {
    const dictBtn = document.createElement("button");
    dictBtn.type = "button";
    dictBtn.className = "gc-ghost-btn";
    dictBtn.innerHTML = SVG_BOOK_PLUS;
    const lbl = document.createElement("span");
    lbl.textContent = "+ Dicionário";
    dictBtn.appendChild(lbl);
    dictBtn.title = `Adicionar "${snippet}" ao dicionário pessoal`;
    onUser(dictBtn, "click", onAdd);
    return dictBtn;
  }

  function createDismissButton(onDismiss) {
    const dismissBtn = document.createElement("button");
    dismissBtn.type = "button";
    dismissBtn.className = "gc-ghost-btn";
    dismissBtn.innerHTML = SVG_DISMISS;
    const lbl = document.createElement("span");
    lbl.textContent = "Ignorar";
    dismissBtn.appendChild(lbl);
    onUser(dismissBtn, "click", onDismiss);
    return dismissBtn;
  }

  function openPopover(list, anchorRect, mode) {
    ensureUi();
    resetRewriteState();
    popoverIssues = list || [];
    popoverAnchorRect = anchorRect || null;
    popoverMode = mode || "pill";
    popoverEl.classList.toggle("gc-popover-compact", popoverMode === "issue");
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
    if (isGoogleDocsMode && gdocsAdapter) {
      gdocsAdapter.renderPopoverContent();
      return;
    }
    popoverEl.innerHTML = "";
    const fieldText = activeElement ? getElementText(activeElement) : "";
    const isCompactQuickFix = popoverMode === "issue" && popoverIssues.length === 1;
    popoverEl.classList.toggle("gc-popover-compact", isCompactQuickFix);

    const applyRewriteCb = (proposal, baseText, baseCharOffset) => {
      if (!activeElement) {
        return;
      }
      const pending = applyRewriteProposalInElement(
        activeElement,
        rewriteState.snapshot,
        baseText,
        proposal,
        baseCharOffset
      );
      closePopover();
      pending.then((applied) => {
        if (applied) {
          showFloatingToast("Frase melhorada aplicada");
        }
      });
    };

    const dismissIssue = (issue) => {
      dismissedIssues.push(issue);
      currentIssues = currentIssues.filter(
        (item) =>
          `${item.rule_id}:${item.start}:${item.end}` !==
          `${issue.rule_id}:${issue.start}:${issue.end}`
      );
      closePopover();
      renderUnderlines();
      renderPill();
    };

    // --- Mode 1: Ultra-clean single-issue Quick-Fix card on hover ---
    if (isCompactQuickFix) {
      const issue = popoverIssues[0];
      const body = document.createElement("div");
      body.className = "gc-popover-body";

      const head = document.createElement("div");
      head.className = "gc-quick-head";

      const catLabel = document.createElement("div");
      catLabel.className = "gc-cat-label";
      const catDot = document.createElement("span");
      const tone = issueCategoryTone(issue.category);
      catDot.className = tone ? `gc-cat-dot ${tone}` : "gc-cat-dot";
      catLabel.appendChild(catDot);
      const catTitle = document.createElement("span");
      catTitle.className = "gc-cat-title";
      catTitle.textContent = issue.title
        ? `${sourceBadgeLabel(issue.source)} · ${issue.title}`
        : sourceBadgeLabel(issue.source);
      catLabel.appendChild(catTitle);
      head.appendChild(catLabel);

      const closeBtn = document.createElement("button");
      closeBtn.type = "button";
      closeBtn.className = "gc-icon-btn";
      closeBtn.title = "Fechar";
      closeBtn.setAttribute("aria-label", "Fechar");
      closeBtn.innerHTML = SVG_CLOSE;
      onUser(closeBtn, "click", () => closePopover());
      head.appendChild(closeBtn);
      body.appendChild(head);

      const snippet = getIssueSnippet(fieldText, issue);
      const diffRow = createDiffRow(
        snippet,
        issue.replacements,
        (rep) => {
          if (!activeElement) {
            return;
          }
          replaceSingleIssue(activeElement, issue, rep);
          closePopover();
        },
        "Aplicar correção"
      );
      if (diffRow.childNodes.length > 0) {
        body.appendChild(diffRow);
      }

      if (issue.explanation) {
        const desc = document.createElement("div");
        desc.className = "gc-issue-desc";
        desc.textContent = issue.explanation;
        body.appendChild(desc);
      }

      renderRewriteSection(body, applyRewriteCb);

      const micro = document.createElement("div");
      micro.className = "gc-micro-actions";

      const leftGroup = document.createElement("div");
      leftGroup.className = "gc-micro-group";
      if (isSingleWordSnippet(snippet)) {
        leftGroup.appendChild(
          createDictButton(snippet, () => addWordToPersonalDictionary(snippet, fieldText))
        );
      }
      leftGroup.appendChild(createDismissButton(() => dismissIssue(issue)));
      micro.appendChild(leftGroup);

      if (fieldText.trim().length >= 2) {
        const rewriteBtn = document.createElement("button");
        rewriteBtn.type = "button";
        rewriteBtn.className = "gc-btn-rewrite";
        rewriteBtn.disabled = rewriteState.status === "loading";
        rewriteBtn.textContent =
          rewriteState.status === "loading" ? "✨ Melhorando…" : "✨ Melhorar frase";
        onUser(rewriteBtn, "click", () => {
          if (!activeElement) {
            return;
          }
          const target = extractRewriteTargetFromElement(activeElement);
          requestSentenceRewrite(target.text, target.baseCharOffset);
        });
        micro.appendChild(rewriteBtn);
      }

      body.appendChild(micro);
      popoverEl.appendChild(body);
      return;
    }

    // --- Mode 2: Full pill panel with clean brand header & scannable cards ---
    const header = document.createElement("div");
    header.className = "gc-popover-header";

    const brand = document.createElement("div");
    brand.className = "gc-popover-brand";

    const mark = document.createElement("span");
    mark.className =
      currentIssues.length > 0 ? "gc-brand-mark gc-mark-err" : "gc-brand-mark";
    mark.innerHTML = SVG_BRAND_MARK;
    brand.appendChild(mark);

    const titleSpan = document.createElement("span");
    titleSpan.className = "gc-brand-title";
    titleSpan.textContent = "GrammarCraft";
    brand.appendChild(titleSpan);

    if (currentIssues.length > 0) {
      const countPill = document.createElement("span");
      countPill.className = "gc-count-pill";
      countPill.textContent = String(currentIssues.length);
      brand.appendChild(countPill);
    }
    header.appendChild(brand);

    const headerActions = document.createElement("div");
    headerActions.className = "gc-header-actions";

    if (currentIssues.length > 1 && popoverMode === "pill") {
      const fixAll = document.createElement("button");
      fixAll.type = "button";
      fixAll.className = "gc-btn-fixall";
      fixAll.textContent = "Corrigir tudo";
      onUser(fixAll, "click", () => {
        if (!activeElement) {
          return;
        }
        applyAllFixesInElement(activeElement, currentIssues);
        closePopover();
      });
      headerActions.appendChild(fixAll);
    }

    const host = window.location.hostname || "";
    if (host) {
      const pauseBtn = document.createElement("button");
      pauseBtn.type = "button";
      pauseBtn.className = "gc-icon-btn";
      pauseBtn.title = `Pausar GrammarCraft em ${host}`;
      pauseBtn.setAttribute("aria-label", `Pausar em ${host}`);
      pauseBtn.innerHTML = SVG_PAUSE;
      onUser(pauseBtn, "click", async () => {
        const res = await sendMsg({ type: "toggleHostDisabled", host });
        if (res && res.ok) {
          isHostDisabled = Boolean(res.disabled);
          if (isHostDisabled) {
            currentIssues = [];
            lastCheck = null;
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
    closeBtn.setAttribute("aria-label", "Fechar");
    closeBtn.innerHTML = SVG_CLOSE;
    onUser(closeBtn, "click", () => closePopover());
    headerActions.appendChild(closeBtn);

    header.appendChild(headerActions);
    popoverEl.appendChild(header);

    const body = document.createElement("div");
    body.className = "gc-popover-body";

    const status = checkStatus(fieldText);
    if (status === "failed") {
      body.appendChild(
        createFailureCard(() => {
          lastCheck = null;
          closePopover();
          scheduleAnalyze(0);
          renderPill();
        })
      );
    }

    if (!popoverIssues.length && status === "pending") {
      const pendingCard = document.createElement("div");
      pendingCard.className = "gc-empty-sub";
      pendingCard.textContent = "Este texto ainda não foi verificado.";
      body.appendChild(pendingCard);
    } else if (!popoverIssues.length && status === "ok") {
      const emptyCard = document.createElement("div");
      emptyCard.className = "gc-empty-card";
      const iconWrap = document.createElement("span");
      iconWrap.className = "gc-empty-icon";
      iconWrap.innerHTML = SVG_CHECK;
      emptyCard.appendChild(iconWrap);
      const copyWrap = document.createElement("div");
      const emptyTitle = document.createElement("div");
      emptyTitle.className = "gc-empty-title";
      emptyTitle.textContent = "Tudo certo por aqui";
      copyWrap.appendChild(emptyTitle);
      const emptySub = document.createElement("div");
      emptySub.className = "gc-empty-sub";
      emptySub.textContent = "Nenhuma correção pendente neste texto.";
      copyWrap.appendChild(emptySub);
      emptyCard.appendChild(copyWrap);
      body.appendChild(emptyCard);
    } else if (popoverIssues.length) {
      const listEl = document.createElement("div");
      listEl.className = "gc-issue-list";

      for (const issue of popoverIssues.slice(0, 6)) {
        const tone = issueCategoryTone(issue.category);
        const card = document.createElement("div");
        card.className = tone ? `gc-issue-card ${tone}` : "gc-issue-card";

        const top = document.createElement("div");
        top.className = "gc-issue-top";

        const catLabel = document.createElement("div");
        catLabel.className = "gc-cat-label";
        const catTitle = document.createElement("span");
        catTitle.className = "gc-cat-title";
        catTitle.textContent = issue.title
          ? `${sourceBadgeLabel(issue.source)} · ${issue.title}`
          : sourceBadgeLabel(issue.source);
        catLabel.appendChild(catTitle);
        top.appendChild(catLabel);
        card.appendChild(top);

        const snippet = getIssueSnippet(fieldText, issue);
        const diffRow = createDiffRow(
          snippet,
          issue.replacements,
          (rep) => {
            if (!activeElement) {
              return;
            }
            replaceSingleIssue(activeElement, issue, rep);
            closePopover();
          },
          "Aplicar correção"
        );
        if (diffRow.childNodes.length > 0) {
          card.appendChild(diffRow);
        }

        if (issue.explanation) {
          const desc = document.createElement("div");
          desc.className = "gc-issue-desc";
          desc.textContent = issue.explanation;
          card.appendChild(desc);
        }

        const cardMicro = document.createElement("div");
        cardMicro.className = "gc-card-micro";
        if (isSingleWordSnippet(snippet)) {
          cardMicro.appendChild(
            createDictButton(snippet, () => addWordToPersonalDictionary(snippet, fieldText))
          );
        }
        cardMicro.appendChild(createDismissButton(() => dismissIssue(issue)));
        card.appendChild(cardMicro);

        listEl.appendChild(card);
      }

      body.appendChild(listEl);
    }

    renderRewriteSection(body, applyRewriteCb);

    if (fieldText.trim().length >= 2) {
      const footer = document.createElement("div");
      footer.className = "gc-popover-footer";

      const rewriteBtn = document.createElement("button");
      rewriteBtn.type = "button";
      rewriteBtn.className = "gc-btn-rewrite";
      rewriteBtn.disabled = rewriteState.status === "loading";
      rewriteBtn.textContent =
        rewriteState.status === "loading" ? "✨ Melhorando…" : "✨ Melhorar frase";
      onUser(rewriteBtn, "click", () => {
        if (!activeElement) {
          return;
        }
        const target = extractRewriteTargetFromElement(activeElement);
        requestSentenceRewrite(target.text, target.baseCharOffset);
      });
      footer.appendChild(rewriteBtn);
      body.appendChild(footer);
    }

    popoverEl.appendChild(body);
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

  function activateElement(el, options = {}) {
    if (!el || el === activeElement) {
      return;
    }
    abortWrite("moved");
    clearTimeout(debounceTimer);
    debounceTimer = null;
    analysisSeq += 1;
    activeElement = el;
    lastCheck = null;
    dismissedIssues = [];
    currentIssues = [];
    isTyping = Boolean(options.typing);
    isAnalyzing = false;
    lastTextNonEmpty = getElementText(el).trim().length >= 2;
    closePopover();
    attachObservers(el);
    renderUnderlines();
    renderPill();
    if (!options.skipInitialAnalyze && !isTyping && lastTextNonEmpty) {
      scheduleAnalyze(FOCUS_SETTLE_MS);
    }
  }

  function markUserTyping(el, delayMs = IDLE_DEBOUNCE_MS) {
    if (!el) {
      return;
    }
    abortWrite("typing");
    if (el !== activeElement) {
      activateElement(el, { typing: true, skipInitialAnalyze: true });
    }
    isTyping = true;
    analysisSeq += 1;
    const seq = analysisSeq;
    clearTimeout(debounceTimer);
    debounceTimer = null;
    isAnalyzing = false;

    if (popoverEl && !popoverEl.hidden) {
      closePopover();
    }
    clearUnderlinesWhileTyping();

    const trimmed = getElementText(el).trim();
    lastTextNonEmpty = trimmed.length >= 2;
    if (!lastTextNonEmpty) {
      currentIssues = [];
      isTyping = false;
      renderUnderlines();
      renderPill();
      return;
    }

    renderPill();

    const targetSnapshot = el;
    debounceTimer = setTimeout(() => {
      debounceTimer = null;
      if (seq !== analysisSeq || activeElement !== targetSnapshot || !targetSnapshot.isConnected) {
        return;
      }
      isTyping = false;
      runAnalysis(targetSnapshot, seq);
    }, delayMs);
  }

  function scheduleAnalyze(delayMs = IDLE_DEBOUNCE_MS) {
    clearTimeout(debounceTimer);
    debounceTimer = null;
    if (!activeElement || isTyping || pendingWrite) {
      return;
    }
    const trimmed = getElementText(activeElement).trim();
    lastTextNonEmpty = trimmed.length >= 2;
    if (!lastTextNonEmpty) {
      currentIssues = [];
      isAnalyzing = false;
      renderUnderlines();
      renderPill();
      return;
    }

    analysisSeq += 1;
    const seq = analysisSeq;
    const targetSnapshot = activeElement;
    debounceTimer = setTimeout(() => {
      debounceTimer = null;
      if (
        seq !== analysisSeq ||
        isTyping ||
        !activeElement ||
        activeElement !== targetSnapshot ||
        !activeElement.isConnected
      ) {
        return;
      }
      runAnalysis(targetSnapshot, seq);
    }, delayMs);
  }

  async function runAnalysis(targetSnapshot, seq) {
    if (
      seq !== analysisSeq ||
      pendingWrite ||
      isTyping ||
      !activeElement ||
      activeElement !== targetSnapshot ||
      !activeElement.isConnected
    ) {
      isAnalyzing = false;
      return;
    }
    const text = getElementText(activeElement);
    lastTextNonEmpty = text.trim().length >= 2;
    if (!lastTextNonEmpty) {
      currentIssues = [];
      isAnalyzing = false;
      renderUnderlines();
      renderPill();
      return;
    }

    // While the check runs, and if it fails, keep only what this text still proves.
    currentIssues = rebaseIssues(currentIssues, text);
    dismissedIssues = rebaseIssues(dismissedIssues, text);
    isAnalyzing = true;
    renderPill();

    const report = await requestCheck({
      type: "analyze",
      text,
      fast_only: true,
      host: window.location.hostname || "",
    });
    // Discard stale in-flight response immediately if user resumed typing or switched fields.
    if (seq !== analysisSeq || isTyping || activeElement !== targetSnapshot) {
      if (seq === analysisSeq) {
        isAnalyzing = false;
      }
      return;
    }
    isAnalyzing = false;
    if (pendingWrite) {
      return;
    }
    // A page can change the field without an input event; that text needs its own check.
    if (getElementText(activeElement) !== text) {
      renderPill();
      scheduleAnalyze();
      return;
    }
    isHostDisabled = Boolean(report && report.disabled);
    if (isHostDisabled) {
      currentIssues = [];
      renderUnderlines();
      renderPill();
      return;
    }
    const ok = Boolean(report && report.ok);
    recordCheck(text, ok);
    if (ok) {
      const dismissed = (issue) =>
        dismissedIssues.some(
          (d) => d.rule_id === issue.rule_id && d.start === issue.start && d.end === issue.end
        );
      currentIssues = filterIssuesAgainstSessionDict(
        (report.issues || [])
          .map((issue) => anchorReported(issue, text))
          .filter((issue) => !dismissed(issue)),
        text
      );
    }
    if (currentIssues.length === 0 && popoverMode === "issue") {
      closePopover();
    } else if (popoverEl && !popoverEl.hidden && popoverMode === "pill") {
      popoverIssues = currentIssues;
      renderPopoverContent();
    }
    renderUnderlines();
    renderPill();
  }

  // ---------------------------------------------------------------------------
  // Dedicated Google Docs (docs.google.com/document/*) Canvas Adapter
  // ---------------------------------------------------------------------------

  const GDOCS_CONTAINER_SELECTORS = [
    ".kix-appview-editor",
    ".kix-rotatingtilemanager",
    "#docs-editor",
    "#docs-editor-container",
  ];
  const GDOCS_IFRAME_SELECTOR = "iframe.docs-texteventtarget-iframe";
  const GDOCS_MAX_BUFFER_CHARS = 1800;
  const GDOCS_MAX_BUFFER_PARAGRAPHS = 6;
  const GDOCS_MAX_DOM_CHARS = 4000;
  const GDOCS_CHROME_LABEL_RE =
    /^(document content|conte[úu]do do documento|page\s*\d+|p[áa]gina\s*\d+|header|footer|cabe[çc]alho|rodap[ée]|canvas|tela)$/i;

  function isGoogleDocsLocation(loc, isTopFrame = true) {
    if (!isTopFrame || !loc) {
      return false;
    }
    const hostname = String(loc.hostname || "").toLowerCase();
    const pathname = String(loc.pathname || "");
    return hostname === "docs.google.com" && pathname.startsWith("/document/");
  }

  function cleanGoogleDocsText(raw) {
    return String(raw || "")
      .replace(/[\u200b\u200c\u200d\ufeff\u2060]/g, "")
      .replace(/\u00a0/g, " ")
      .replace(/\r\n?/g, "\n");
  }

  function isGoogleDocsChromeLabel(text) {
    const trimmed = cleanGoogleDocsText(text).trim();
    if (!trimmed) {
      return true;
    }
    return GDOCS_CHROME_LABEL_RE.test(trimmed);
  }

  function createRollingParagraphBuffer(
    maxChars = GDOCS_MAX_BUFFER_CHARS,
    maxParagraphs = GDOCS_MAX_BUFFER_PARAGRAPHS
  ) {
    let text = "";
    let cursor = 0;
    let boundaryPending = false;
    let selectAllPending = false;

    function trimToBounds() {
      if (maxParagraphs > 0) {
        const parts = text.split("\n");
        if (parts.length > maxParagraphs) {
          const dropCount = parts.length - maxParagraphs;
          const dropped = parts.slice(0, dropCount).join("\n").length + 1;
          text = parts.slice(dropCount).join("\n");
          cursor = Math.max(0, cursor - dropped);
        }
      }
      if (text.length > maxChars) {
        let cut = text.length - maxChars;
        const nl = text.indexOf("\n", cut);
        if (nl !== -1 && nl < text.length - 40) {
          cut = nl + 1;
        } else {
          const sp = text.indexOf(" ", cut);
          if (sp !== -1 && sp < cut + 40) {
            cut = sp + 1;
          }
        }
        text = text.slice(cut);
        cursor = Math.max(0, Math.min(text.length, cursor - cut));
      }
    }

    function insert(raw) {
      const str = cleanGoogleDocsText(raw);
      if (!str) {
        return false;
      }
      if (selectAllPending) {
        text = "";
        cursor = 0;
        selectAllPending = false;
        boundaryPending = false;
      } else if (boundaryPending) {
        if (text.length > 0 && !text.endsWith("\n")) {
          text += "\n";
        }
        cursor = text.length;
        boundaryPending = false;
      }
      text = text.slice(0, cursor) + str + text.slice(cursor);
      cursor += str.length;
      trimToBounds();
      return true;
    }

    function newline() {
      if (selectAllPending) {
        text = "";
        cursor = 0;
        selectAllPending = false;
        boundaryPending = false;
        return true;
      }
      if (boundaryPending) {
        cursor = text.length;
        boundaryPending = false;
      }
      text = text.slice(0, cursor) + "\n" + text.slice(cursor);
      cursor += 1;
      trimToBounds();
      return true;
    }

    function backspace(byWord = false) {
      if (selectAllPending) {
        text = "";
        cursor = 0;
        selectAllPending = false;
        boundaryPending = false;
        return true;
      }
      if (boundaryPending) {
        cursor = text.length;
        boundaryPending = false;
      }
      if (cursor <= 0) {
        return false;
      }
      let nextCursor = cursor - 1;
      if (byWord) {
        let idx = cursor;
        while (idx > 0 && text[idx - 1] === " ") {
          idx -= 1;
        }
        if (idx > 0 && text[idx - 1] === "\n") {
          idx -= 1;
        } else {
          while (idx > 0 && text[idx - 1] !== " " && text[idx - 1] !== "\n") {
            idx -= 1;
          }
        }
        nextCursor = idx;
      } else if (cursor >= 2) {
        const low = text.charCodeAt(cursor - 1);
        const high = text.charCodeAt(cursor - 2);
        if (low >= 0xdc00 && low <= 0xdfff && high >= 0xd800 && high <= 0xdbff) {
          nextCursor = cursor - 2;
        }
      }
      text = text.slice(0, nextCursor) + text.slice(cursor);
      cursor = nextCursor;
      return true;
    }

    function deleteForward(byWord = false) {
      if (selectAllPending) {
        text = "";
        cursor = 0;
        selectAllPending = false;
        boundaryPending = false;
        return true;
      }
      if (boundaryPending) {
        cursor = text.length;
        boundaryPending = false;
      }
      if (cursor >= text.length) {
        return false;
      }
      let delEnd = cursor + 1;
      if (byWord) {
        let idx = cursor;
        while (idx < text.length && text[idx] === " ") {
          idx += 1;
        }
        if (idx < text.length && text[idx] === "\n") {
          idx += 1;
        } else {
          while (idx < text.length && text[idx] !== " " && text[idx] !== "\n") {
            idx += 1;
          }
        }
        delEnd = idx;
      } else if (cursor + 1 < text.length) {
        const high = text.charCodeAt(cursor);
        const low = text.charCodeAt(cursor + 1);
        if (high >= 0xd800 && high <= 0xdbff && low >= 0xdc00 && low <= 0xdfff) {
          delEnd = cursor + 2;
        }
      }
      text = text.slice(0, cursor) + text.slice(delEnd);
      return true;
    }

    function moveCursor(delta) {
      selectAllPending = false;
      if (boundaryPending) {
        return;
      }
      cursor = Math.max(0, Math.min(text.length, cursor + delta));
    }

    function markBoundary() {
      selectAllPending = false;
      boundaryPending = true;
    }

    function markSelectAll() {
      selectAllPending = true;
    }

    function setText(raw) {
      text = cleanGoogleDocsText(raw);
      cursor = text.length;
      boundaryPending = false;
      selectAllPending = false;
      trimToBounds();
    }

    function clear() {
      text = "";
      cursor = 0;
      boundaryPending = false;
      selectAllPending = false;
    }

    function getText() {
      return text;
    }

    function getCurrentParagraph() {
      if (!text) {
        return "";
      }
      const before = text.lastIndexOf("\n", Math.max(0, cursor - 1));
      const start = before === -1 ? 0 : before + 1;
      const after = text.indexOf("\n", cursor);
      const end = after === -1 ? text.length : after;
      const slice = text.slice(start, end);
      if (slice.trim().length > 0) {
        return slice;
      }
      const nonEmpty = text
        .split("\n")
        .map((p) => p.trim())
        .filter(Boolean);
      return nonEmpty.length ? nonEmpty[nonEmpty.length - 1] : "";
    }

    return {
      insert,
      newline,
      backspace,
      deleteForward,
      moveCursor,
      markBoundary,
      markSelectAll,
      setText,
      clear,
      getText,
      getCurrentParagraph,
      getCursor: () => cursor,
    };
  }

  function computeGoogleDocsPillCoords(containerRect, pillW, pillH, viewportW, viewportH) {
    const RIGHT_CLEARANCE = 28;
    const BOTTOM_CLEARANCE = 24;
    const MARGIN = 16;

    let rightEdge = viewportW - RIGHT_CLEARANCE;
    let bottomEdge = viewportH - BOTTOM_CLEARANCE;

    if (
      containerRect &&
      containerRect.width >= MIN_FIELD_WIDTH &&
      containerRect.height >= 120
    ) {
      rightEdge = Math.min(viewportW - MARGIN, containerRect.right - RIGHT_CLEARANCE);
      bottomEdge = Math.min(viewportH - MARGIN, containerRect.bottom - BOTTOM_CLEARANCE);
    }

    const left = Math.round(
      Math.max(MARGIN, Math.min(viewportW - pillW - MARGIN, rightEdge - pillW))
    );
    const top = Math.round(
      Math.max(MARGIN, Math.min(viewportH - pillH - MARGIN, bottomEdge - pillH))
    );
    return { top, left };
  }

  function extractGoogleDocsDomText(rootDoc, container) {
    const scope = container || rootDoc;
    if (!scope || typeof scope.querySelectorAll !== "function") {
      return "";
    }

    function finalizeText(chunks) {
      const joined = cleanGoogleDocsText(chunks.join("\n"))
        .replace(/[ \t]+\n/g, "\n")
        .replace(/\n{3,}/g, "\n\n")
        .trim();
      if (!joined || isGoogleDocsChromeLabel(joined)) {
        return "";
      }
      if (joined.length > GDOCS_MAX_DOM_CHARS) {
        const tail = joined.slice(joined.length - GDOCS_MAX_DOM_CHARS);
        const nl = tail.indexOf("\n");
        return nl !== -1 && nl < 200 ? tail.slice(nl + 1).trim() : tail.trim();
      }
      return joined;
    }

    // 1a. Legacy / accessibility paragraph or line nodes.
    const paragraphs = scope.querySelectorAll(".kix-paragraphrenderer");
    if (paragraphs && paragraphs.length > 0) {
      const lines = [];
      for (const p of paragraphs) {
        const t = cleanGoogleDocsText(p.textContent || "").trim();
        if (t && !isGoogleDocsChromeLabel(t)) {
          lines.push(t);
        }
      }
      const res = finalizeText(lines);
      if (res.length >= 2) {
        return res;
      }
    }

    const lineBlocks = scope.querySelectorAll(".kix-lineview-text-block");
    if (lineBlocks && lineBlocks.length > 0) {
      const lines = [];
      for (const lb of lineBlocks) {
        const t = cleanGoogleDocsText(lb.textContent || "").trim();
        if (t && !isGoogleDocsChromeLabel(t)) {
          lines.push(t);
        }
      }
      const res = finalizeText(lines);
      if (res.length >= 2) {
        return res;
      }
    }

    const wordNodes = scope.querySelectorAll(".kix-wordhtmlgenerator-word-node");
    if (wordNodes && wordNodes.length > 0) {
      const words = [];
      for (const wn of wordNodes) {
        const t = cleanGoogleDocsText(wn.textContent || "");
        if (t) {
          words.push(t);
        }
      }
      const res = finalizeText([words.join("")]);
      if (res.length >= 2) {
        return res;
      }
    }

    // 1b. Modern canvas accessibility SVG layer (rect[aria-label] inside paragraph groups).
    const svgLabels = scope.querySelectorAll(
      'svg [role="paragraph"] [aria-label], svg rect[aria-label]'
    );
    if (svgLabels && svgLabels.length > 0) {
      const lines = [];
      for (const el of svgLabels) {
        const label = cleanGoogleDocsText(el.getAttribute && el.getAttribute("aria-label") || "").trim();
        if (label && !isGoogleDocsChromeLabel(label)) {
          lines.push(label);
        }
      }
      const res = finalizeText(lines);
      if (res.length >= 2) {
        return res;
      }
    }

    // 1c. Accessibility textbox region inside the editor container (excluding hidden 1x1 iframe).
    const textboxes = scope.querySelectorAll('[role="textbox"]');
    if (textboxes && textboxes.length > 0) {
      const chunks = [];
      for (const tb of textboxes) {
        if (tb.tagName === "IFRAME") {
          continue;
        }
        const rect = typeof tb.getBoundingClientRect === "function" ? tb.getBoundingClientRect() : null;
        if (rect && rect.width <= 2 && rect.height <= 2) {
          continue;
        }
        const t = cleanGoogleDocsText(tb.innerText || tb.textContent || "").trim();
        if (t && !isGoogleDocsChromeLabel(t)) {
          chunks.push(t);
        }
      }
      const res = finalizeText(chunks);
      if (res.length >= 2) {
        return res;
      }
    }

    return "";
  }

  async function copyTextToClipboard(text) {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      try {
        await navigator.clipboard.writeText(text);
        return true;
      } catch (_err) {
        // Fall through to execCommand fallback.
      }
    }
    try {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.setAttribute("readonly", "");
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      ta.style.pointerEvents = "none";
      ta.style.left = "-9999px";
      (document.body || document.documentElement).appendChild(ta);
      ta.select();
      const ok = Boolean(document.execCommand && document.execCommand("copy"));
      ta.remove();
      return ok;
    } catch (_err) {
      return false;
    }
  }

  async function readClipboardTextSafe() {
    if (navigator.clipboard && typeof navigator.clipboard.readText === "function") {
      try {
        return cleanGoogleDocsText(await navigator.clipboard.readText());
      } catch (_err) {
        return "";
      }
    }
    return "";
  }

  function showFloatingToast(message, durationMs = 2800) {
    ensureUi();
    if (!toastEl || !pillEl) {
      return;
    }
    clearTimeout(toastTimer);
    toastEl.hidden = false;
    toastEl.textContent = message;

    const anchor = pillEl.getBoundingClientRect();
    const toastW = toastEl.offsetWidth || 260;
    const toastH = toastEl.offsetHeight || 32;
    const top = Math.max(
      VIEWPORT_MARGIN,
      Math.min(window.innerHeight - toastH - VIEWPORT_MARGIN, anchor.top - toastH - 10)
    );
    const left = Math.max(
      VIEWPORT_MARGIN,
      Math.min(window.innerWidth - toastW - VIEWPORT_MARGIN, anchor.right - toastW)
    );
    toastEl.style.top = `${Math.round(top)}px`;
    toastEl.style.left = `${Math.round(left)}px`;

    requestAnimationFrame(() => {
      if (toastEl && !toastEl.hidden) {
        toastEl.classList.add("gc-open");
      }
    });

    toastTimer = setTimeout(() => {
      if (toastEl) {
        toastEl.classList.remove("gc-open");
        setTimeout(() => {
          if (toastEl && !toastEl.classList.contains("gc-open")) {
            toastEl.hidden = true;
          }
        }, 160);
      }
    }, durationMs);
  }

  function initGoogleDocsAdapter() {
    const buffer = createRollingParagraphBuffer();
    let containerEl = null;
    let boundIframe = null;
    let boundIframeDoc = null;
    let boundIframeEditable = null;
    let containerResizeObserver = null;
    let domWatchObserver = null;
    let domWatchDebounce = null;
    let selectionTimer = null;
    let gdocsIdlePollTimer = null;
    let lastGdocsKeystrokeAt = 0;
    let lastGdocsTextChangeAt = 0;
    let lastObservedDomText = "";

    let isComposing = false;
    let lastInserted = { text: "", ts: 0, via: "" };
    let lastControl = { key: "", ts: 0 };
    let pendingKeyTimer = null;
    let pendingKeyChar = null;

    let analyzedText = "";
    let sourceMode = "idle"; // "idle" | "buffer" | "selection" | "dom" | "clipboard"
    let inlineNotice = "";
    let inlineNoticeTimer = null;

    function extractGoogleDocsText() {
      return extractGoogleDocsDomText(document, containerEl);
    }

    function markGdocsTypingActivity(isPaste = false) {
      lastGdocsKeystrokeAt = Date.now();
      isTyping = true;
      analysisSeq += 1;
      isAnalyzing = false;
      clearTimeout(debounceTimer);
      debounceTimer = null;
      if (popoverEl && !popoverEl.hidden) {
        closePopover();
      }
      if (!isPaste) {
        renderGoogleDocsPill();
      }
    }

    function setInlineNotice(msg, durationMs = 3000) {
      clearTimeout(inlineNoticeTimer);
      inlineNotice = msg;
      if (popoverEl && !popoverEl.hidden) {
        renderPopoverContent();
        positionUi();
      }
      if (msg) {
        inlineNoticeTimer = setTimeout(() => {
          inlineNotice = "";
          if (popoverEl && !popoverEl.hidden) {
            renderPopoverContent();
          }
        }, durationMs);
      }
    }

    function findContainer() {
      for (const sel of GDOCS_CONTAINER_SELECTORS) {
        const el = document.querySelector(sel);
        if (el && el.isConnected) {
          const rect = el.getBoundingClientRect();
          if (rect.width >= MIN_FIELD_WIDTH && rect.height >= 120) {
            return el;
          }
        }
      }
      return null;
    }

    function refreshContainerBinding() {
      const next = findContainer();
      if (next === containerEl) {
        return;
      }
      if (containerResizeObserver) {
        containerResizeObserver.disconnect();
        containerResizeObserver = null;
      }
      containerEl = next;
      if (containerEl && typeof ResizeObserver !== "undefined") {
        containerResizeObserver = new ResizeObserver(() => scheduleReposition(false));
        containerResizeObserver.observe(containerEl);
      }
      positionGoogleDocsUi();
    }

    function readIframeSelectionText() {
      try {
        if (!boundIframeDoc) {
          return "";
        }
        const sel = boundIframeDoc.getSelection && boundIframeDoc.getSelection();
        const selText = sel ? cleanGoogleDocsText(sel.toString()).trim() : "";
        if (selText.length >= 1) {
          return selText;
        }
        if (boundIframeEditable) {
          const inner = cleanGoogleDocsText(
            boundIframeEditable.innerText || boundIframeEditable.textContent || ""
          ).trim();
          if (inner.length >= 2 && !isGoogleDocsChromeLabel(inner)) {
            return inner;
          }
        }
      } catch (_err) {
        // Ignore transient detached iframe errors.
      }
      return "";
    }

    function readAnySelectionText() {
      const iframeSel = readIframeSelectionText();
      if (iframeSel.length >= 2) {
        return iframeSel;
      }
      try {
        const topSel = window.getSelection && window.getSelection();
        const topText = topSel ? cleanGoogleDocsText(topSel.toString()).trim() : "";
        if (topText.length >= 2 && !isGoogleDocsChromeLabel(topText)) {
          return topText;
        }
      } catch (_err) {
        // Ignore selection read errors.
      }
      return "";
    }

    function flushPendingKey() {
      if (pendingKeyTimer) {
        clearTimeout(pendingKeyTimer);
        pendingKeyTimer = null;
      }
      if (pendingKeyChar !== null) {
        const ch = pendingKeyChar;
        pendingKeyChar = null;
        if (buffer.insert(ch)) {
          lastInserted = { text: ch, ts: Date.now(), via: "keydown" };
          onBufferMutated();
        }
      }
    }

    function onBufferMutated(isPaste = false) {
      const text = buffer.getText();
      lastGdocsTextChangeAt = Date.now();
      analysisSeq += 1;
      sourceMode = text.trim().length >= 2 ? "buffer" : "idle";
      scheduleGoogleDocsAnalyze(
        text,
        sourceMode,
        false,
        isPaste ? PASTE_SETTLE_MS : IDLE_DEBOUNCE_MS
      );
    }

    function bindEventIframe() {
      const iframe = document.querySelector(GDOCS_IFRAME_SELECTOR);
      if (!iframe || !iframe.isConnected) {
        return false;
      }
      let iframeDoc = null;
      try {
        iframeDoc = iframe.contentDocument || (iframe.contentWindow && iframe.contentWindow.document);
      } catch (_err) {
        return false;
      }
      if (!iframeDoc) {
        return false;
      }
      if (iframe === boundIframe && iframeDoc === boundIframeDoc) {
        if (!boundIframeEditable || !boundIframeEditable.isConnected) {
          boundIframeEditable =
            iframeDoc.querySelector('[contenteditable="true"], [contenteditable=""], [role="textbox"]') ||
            iframeDoc.body;
        }
        return true;
      }

      if (iframe !== boundIframe) {
        iframe.addEventListener("load", () => bindEventIframe(), { once: true });
      }
      boundIframe = iframe;
      boundIframeDoc = iframeDoc;
      boundIframeEditable =
        iframeDoc.querySelector('[contenteditable="true"], [contenteditable=""], [role="textbox"]') ||
        iframeDoc.body;

      iframeDoc.addEventListener(
        "compositionstart",
        () => {
          isComposing = true;
          clearTimeout(pendingKeyTimer);
          pendingKeyTimer = null;
          pendingKeyChar = null;
          markGdocsTypingActivity(false);
        },
        true
      );

      iframeDoc.addEventListener(
        "compositionupdate",
        () => {
          markGdocsTypingActivity(false);
        },
        true
      );

      iframeDoc.addEventListener(
        "beforeinput",
        (ev) => {
          const inputType = (ev && ev.inputType) || "";
          markGdocsTypingActivity(inputType === "insertFromPaste");
        },
        true
      );

      iframeDoc.addEventListener(
        "compositionend",
        (ev) => {
          isComposing = false;
          clearTimeout(pendingKeyTimer);
          pendingKeyTimer = null;
          pendingKeyChar = null;
          const data = cleanGoogleDocsText(ev && ev.data);
          if (data && buffer.insert(data)) {
            lastInserted = { text: data, ts: Date.now(), via: "compositionend" };
            onBufferMutated(false);
          }
        },
        true
      );

      iframeDoc.addEventListener(
        "paste",
        (ev) => {
          clearTimeout(pendingKeyTimer);
          pendingKeyTimer = null;
          pendingKeyChar = null;
          markGdocsTypingActivity(true);
          const pasted = cleanGoogleDocsText(
            ev && ev.clipboardData && ev.clipboardData.getData("text/plain")
          );
          if (pasted && buffer.insert(pasted)) {
            lastInserted = { text: pasted, ts: Date.now(), via: "paste" };
            onBufferMutated(true);
          }
        },
        true
      );

      iframeDoc.addEventListener(
        "copy",
        (ev) => {
          const copied = cleanGoogleDocsText(
            (ev && ev.clipboardData && ev.clipboardData.getData("text/plain")) ||
              readAnySelectionText()
          ).trim();
          if (copied.length >= 2) {
            sourceMode = "selection";
            scheduleGoogleDocsAnalyze(copied, "selection", true);
          }
        },
        false
      );

      iframeDoc.addEventListener(
        "input",
        (ev) => {
          clearTimeout(pendingKeyTimer);
          pendingKeyTimer = null;
          pendingKeyChar = null;

          const inputType = (ev && ev.inputType) || "";
          const now = Date.now();
          if (isComposing || inputType === "insertCompositionText") {
            return;
          }
          if (inputType === "insertFromPaste" && lastInserted.via === "paste" && now - lastInserted.ts < 80) {
            return;
          }
          if (inputType === "deleteContentBackward" || inputType === "deleteWordBackward") {
            if (lastControl.key === "Backspace" && now - lastControl.ts < 60) {
              return;
            }
            if (buffer.backspace(inputType === "deleteWordBackward")) {
              onBufferMutated();
            }
            return;
          }
          if (inputType === "deleteContentForward" || inputType === "deleteWordForward") {
            if (lastControl.key === "Delete" && now - lastControl.ts < 60) {
              return;
            }
            if (buffer.deleteForward(inputType === "deleteWordForward")) {
              onBufferMutated();
            }
            return;
          }
          if (inputType === "insertParagraph" || inputType === "insertLineBreak") {
            if (lastControl.key === "Enter" && now - lastControl.ts < 60) {
              return;
            }
            if (buffer.newline()) {
              onBufferMutated();
            }
            return;
          }
          const data = cleanGoogleDocsText(ev && ev.data);
          if (data) {
            if (
              lastInserted.via === "compositionend" &&
              lastInserted.text === data &&
              now - lastInserted.ts < 80
            ) {
              return;
            }
            if (buffer.insert(data)) {
              lastInserted = { text: data, ts: now, via: "input" };
              onBufferMutated();
            }
          }
        },
        true
      );

      iframeDoc.addEventListener(
        "keydown",
        (ev) => {
          if (!ev) {
            return;
          }
          if (ev.key === "Escape") {
            if (ev.isTrusted) {
              closePopover();
            }
            return;
          }
          if (!isNonTypingKeyEvent(ev)) {
            markGdocsTypingActivity(false);
          }
          if (ev.isComposing || ev.key === "Dead" || ev.key === "Process" || isComposing) {
            return;
          }
          const now = Date.now();
          const hasMod = Boolean(ev.ctrlKey || ev.metaKey);

          if (hasMod && !ev.altKey) {
            const lower = String(ev.key || "").toLowerCase();
            if (lower === "a") {
              buffer.markSelectAll();
              return;
            }
            if (lower === "z" || lower === "y") {
              buffer.markBoundary();
              return;
            }
            if (lower === "x") {
              buffer.markBoundary();
              return;
            }
            if (ev.key === "Backspace") {
              flushPendingKey();
              lastControl = { key: "Backspace", ts: now };
              if (buffer.backspace(true)) {
                onBufferMutated();
              }
              return;
            }
            if (ev.key === "Delete") {
              flushPendingKey();
              lastControl = { key: "Delete", ts: now };
              if (buffer.deleteForward(true)) {
                onBufferMutated();
              }
              return;
            }
            return;
          }

          if (ev.key === "Backspace") {
            flushPendingKey();
            lastControl = { key: "Backspace", ts: now };
            if (buffer.backspace(Boolean(ev.altKey))) {
              onBufferMutated();
            }
            return;
          }
          if (ev.key === "Delete") {
            flushPendingKey();
            lastControl = { key: "Delete", ts: now };
            if (buffer.deleteForward(Boolean(ev.altKey))) {
              onBufferMutated();
            }
            return;
          }
          if (ev.key === "Enter") {
            flushPendingKey();
            lastControl = { key: "Enter", ts: now };
            if (buffer.newline()) {
              onBufferMutated();
            }
            return;
          }
          if (ev.key === "ArrowLeft") {
            flushPendingKey();
            buffer.moveCursor(-1);
            return;
          }
          if (ev.key === "ArrowRight") {
            flushPendingKey();
            buffer.moveCursor(1);
            return;
          }
          if (
            ev.key === "ArrowUp" ||
            ev.key === "ArrowDown" ||
            ev.key === "Home" ||
            ev.key === "End" ||
            ev.key === "PageUp" ||
            ev.key === "PageDown"
          ) {
            flushPendingKey();
            buffer.markBoundary();
            return;
          }
          if (ev.key === "Tab") {
            flushPendingKey();
            if (buffer.insert(" ")) {
              onBufferMutated();
            }
            return;
          }
          if (typeof ev.key === "string" && ev.key.length === 1 && !ev.altKey && !hasMod) {
            flushPendingKey();
            pendingKeyChar = ev.key;
            pendingKeyTimer = setTimeout(() => {
              flushPendingKey();
            }, 20);
          }
        },
        true
      );

      iframeDoc.addEventListener("selectionchange", () => {
        scheduleSelectionSync(false);
      });

      return true;
    }

    function scheduleSelectionSync(fromMouseUp) {
      clearTimeout(selectionTimer);
      selectionTimer = setTimeout(() => {
        const sel = readAnySelectionText();
        if (sel.length >= 2) {
          sourceMode = "selection";
          scheduleGoogleDocsAnalyze(sel, "selection", false);
          return;
        }
        if (fromMouseUp) {
          // Clicking onto a new spot on the canvas without selection starts a clean boundary.
          buffer.markBoundary();
          const domText = extractGoogleDocsDomText(document, containerEl);
          if (domText.length >= 2 && domText !== analyzedText && buffer.getText().trim().length < 2) {
            sourceMode = "dom";
            scheduleGoogleDocsAnalyze(domText, "dom", false);
          }
        }
      }, 45);
    }

    function scheduleGoogleDocsAnalyze(
      textOverride = null,
      modeOverride = null,
      immediate = false,
      delayOverride = null
    ) {
      clearTimeout(debounceTimer);
      debounceTimer = null;
      if (isHostDisabled) {
        return;
      }

      let candidate = textOverride !== null ? cleanGoogleDocsText(textOverride) : "";
      let mode = modeOverride || sourceMode;

      if (candidate.trim().length < 2) {
        const domText = extractGoogleDocsText();
        if (domText.length >= 2) {
          candidate = domText;
          mode = "dom";
        } else {
          const bufText = buffer.getText();
          if (bufText.trim().length >= 2) {
            candidate = bufText;
            mode = "buffer";
          }
        }
      }

      const trimmed = candidate.trim();
      lastTextNonEmpty = trimmed.length >= 2;
      if (!lastTextNonEmpty) {
        analyzedText = "";
        lastCheck = null;
        sourceMode = "idle";
        currentIssues = [];
        isTyping = false;
        isAnalyzing = false;
        renderGoogleDocsPill();
        if (popoverEl && !popoverEl.hidden) {
          popoverIssues = [];
          renderPopoverContent();
        }
        return;
      }

      sourceMode = mode;

      const run = async () => {
        const reqSeq = ++analysisSeq;
        isTyping = false;
        isAnalyzing = true;
        renderGoogleDocsPill();

        const report = await requestCheck({
          type: "analyze",
          text: candidate,
          offset: 0,
          char_offset: 0,
          fast_only: true,
          host: window.location.hostname || "docs.google.com",
        });
        if (reqSeq !== analysisSeq || isTyping) {
          if (reqSeq === analysisSeq) {
            isAnalyzing = false;
          }
          return;
        }
        isAnalyzing = false;
        isHostDisabled = Boolean(report && report.disabled);
        if (isHostDisabled) {
          currentIssues = [];
          renderGoogleDocsPill();
          return;
        }
        const ok = Boolean(report && report.ok);
        recordCheck(candidate, ok);
        if (!ok) {
          if (analyzedText !== candidate) {
            currentIssues = [];
          }
          popoverIssues = currentIssues;
          renderPopoverContent();
          renderGoogleDocsPill();
          return;
        }
        analyzedText = candidate;
        currentIssues = filterIssuesAgainstSessionDict(
          (report.issues || []).filter(
            (issue) => !dismissedKeys.has(`${issue.rule_id}:${issue.start}:${issue.end}`)
          ),
          candidate
        );
        if (popoverEl && !popoverEl.hidden && popoverMode === "pill") {
          popoverIssues = currentIssues;
          renderPopoverContent();
        }
        renderGoogleDocsPill();
      };

      if (immediate) {
        isTyping = false;
        run();
        return;
      }

      const minDelay =
        typeof delayOverride === "number" ? delayOverride : IDLE_DEBOUNCE_MS;
      const scheduledSeq = analysisSeq;

      const scheduleWhenIdle = () => {
        clearTimeout(debounceTimer);
        debounceTimer = null;
        if (scheduledSeq !== analysisSeq) {
          return;
        }
        const now = Date.now();
        const sinceKeystroke = lastGdocsKeystrokeAt ? now - lastGdocsKeystrokeAt : Infinity;
        const sinceTextChange = lastGdocsTextChangeAt ? now - lastGdocsTextChangeAt : Infinity;
        const remaining = Math.max(
          minDelay - sinceKeystroke,
          minDelay - sinceTextChange,
          0
        );
        if (remaining > 0) {
          isTyping = true;
          renderGoogleDocsPill();
          debounceTimer = setTimeout(scheduleWhenIdle, remaining + 15);
          return;
        }
        isTyping = false;
        run();
      };

      if (isTyping) {
        renderGoogleDocsPill();
      }
      debounceTimer = setTimeout(scheduleWhenIdle, minDelay);
    }

    function positionGoogleDocsUi() {
      if (!pillEl || isHostDisabled) {
        hideAllOverlay();
        return;
      }
      if (!containerEl || !containerEl.isConnected) {
        containerEl = findContainer();
      }
      const containerRect = containerEl ? containerEl.getBoundingClientRect() : null;

      if (rootWrapEl) {
        rootWrapEl.classList.toggle("gc-dark", detectDarkTheme(containerEl || document.body));
      }

      if (underlineLayerEl) {
        underlineLayerEl.hidden = true;
      }

      pillEl.hidden = false;
      const pillW = pillEl.offsetWidth || 26;
      const pillH = pillEl.offsetHeight || 24;
      const pillPos = computeGoogleDocsPillCoords(
        containerRect,
        pillW,
        pillH,
        window.innerWidth,
        window.innerHeight
      );
      pillEl.style.top = `${pillPos.top}px`;
      pillEl.style.left = `${pillPos.left}px`;
      requestAnimationFrame(() => {
        if (pillEl && !pillEl.hidden) {
          pillEl.classList.add("gc-visible");
        }
      });

      if (popoverEl && !popoverEl.hidden) {
        const anchor = pillEl.getBoundingClientRect();
        const popW = popoverEl.offsetWidth || 332;
        const popH = popoverEl.offsetHeight || 180;
        const pos = computePopoverCoords(anchor, popW, popH, true);
        popoverEl.style.top = `${pos.top}px`;
        popoverEl.style.left = `${pos.left}px`;
      }
    }

    function renderGoogleDocsPill() {
      ensureUi();
      if (isHostDisabled) {
        hideAllOverlay();
        return;
      }
      const count = currentIssues.length;
      const failed = !isTyping && !isAnalyzing && lastCheck !== null && !lastCheck.ok;
      pillEl.classList.toggle("gc-pill-typing", isTyping);
      pillEl.classList.toggle("gc-pill-failed", failed);
      pillEl.classList.toggle("gc-pill-issues", !isTyping && !failed && count > 0);
      pillEl.classList.toggle("gc-pill-busy", !isTyping && isAnalyzing);
      pillEl.innerHTML = "";

      if (isTyping) {
        renderTypingDots(pillEl);
        pillEl.title = "GrammarCraft (Google Docs): aguardando pausa na digitação…";
      } else if (failed) {
        pillEl.innerHTML = SVG_ALERT;
        pillEl.title = `GrammarCraft (Google Docs): ${CHECK_FAILED_MESSAGE} Clique para tentar de novo.`;
      } else if (isAnalyzing && count === 0) {
        const spin = document.createElement("span");
        spin.className = "gc-spinner";
        pillEl.appendChild(spin);
        pillEl.title = "GrammarCraft (Google Docs): analisando…";
      } else if (count > 0) {
        pillEl.textContent = count > 99 ? "99+" : String(count);
        pillEl.title = `GrammarCraft (Google Docs): ${count} ${count === 1 ? "sugestão" : "sugestões"}`;
      } else {
        pillEl.innerHTML = SVG_BRAND_MARK;
        pillEl.title =
          sourceMode === "idle"
            ? "GrammarCraft (Google Docs): pronto — clique para revisar"
            : "GrammarCraft (Google Docs): tudo certo — clique para melhorar frases";
      }
      pillEl.setAttribute("aria-label", pillEl.title);
      positionGoogleDocsUi();
    }

    function tryDirectIframeApply(originalSlice, replacement) {
      if (!originalSlice || !boundIframeDoc || !boundIframeEditable) {
        return false;
      }
      try {
        const iframeSel = boundIframeDoc.getSelection && boundIframeDoc.getSelection();
        const selText = iframeSel ? cleanGoogleDocsText(iframeSel.toString()).trim() : "";
        if (!selText || selText !== originalSlice.trim()) {
          return false;
        }
        boundIframeEditable.focus();
        if (boundIframeDoc.execCommand && boundIframeDoc.execCommand("insertText", false, replacement)) {
          return true;
        }
      } catch (_err) {
        // Never risk mutating Google Docs on unexpected selection state.
      }
      return false;
    }

    async function applyGoogleDocsReplacement(issue, replacement) {
      let originalSlice = "";
      if (analyzedText && typeof issue.start === "number" && typeof issue.end === "number") {
        const cStart = utf8ByteToCharIndex(analyzedText, issue.start);
        const cEnd = utf8ByteToCharIndex(analyzedText, issue.end);
        originalSlice = analyzedText.slice(cStart, cEnd);
      }

      if (tryDirectIframeApply(originalSlice, replacement)) {
        const key = `${issue.rule_id}:${issue.start}:${issue.end}`;
        currentIssues = currentIssues.filter(
          (item) => `${item.rule_id}:${item.start}:${item.end}` !== key
        );
        popoverIssues = currentIssues;
        const msg = "Correção aplicada no Google Docs";
        setInlineNotice(msg);
        showFloatingToast(msg);
        renderGoogleDocsPill();
        return;
      }

      const copied = await copyTextToClipboard(replacement);
      const msg = copied
        ? "Sugestão copiada — pressione Ctrl+V"
        : `Copie manualmente: ${replacement}`;
      setInlineNotice(msg);
      showFloatingToast(msg);
    }

    async function copyAllCorrectedText() {
      if (!analyzedText || !currentIssues.length) {
        return;
      }
      const sorted = [...currentIssues]
        .filter((i) => Array.isArray(i.replacements) && i.replacements.length > 0)
        .sort((a, b) => b.start - a.start);
      let lastStart = Infinity;
      let updated = analyzedText;
      for (const issue of sorted) {
        if (issue.end > lastStart) {
          continue;
        }
        updated = applyUtf8ByteReplacement(updated, issue.start, issue.end, issue.replacements[0]);
        lastStart = issue.start;
      }
      const copied = await copyTextToClipboard(updated);
      const msg = copied
        ? "Texto corrigido copiado — pressione Ctrl+V"
        : "Não foi possível copiar o texto corrigido.";
      setInlineNotice(msg);
      showFloatingToast(msg);
    }

    async function reviewSelectionOrClipboard() {
      const selected = readAnySelectionText();
      if (selected.length >= 2) {
        dismissedKeys.clear();
        setInlineNotice("");
        scheduleGoogleDocsAnalyze(selected, "selection", true);
        return;
      }
      const domText = extractGoogleDocsDomText(document, containerEl);
      if (domText.length >= 2) {
        dismissedKeys.clear();
        setInlineNotice("");
        scheduleGoogleDocsAnalyze(domText, "dom", true);
        return;
      }
      const clip = (await readClipboardTextSafe()).trim();
      if (clip.length >= 2) {
        dismissedKeys.clear();
        setInlineNotice("Texto da área de transferência analisado.");
        scheduleGoogleDocsAnalyze(clip, "clipboard", true);
        return;
      }
      const bufText = buffer.getText().trim();
      if (bufText.length >= 2) {
        dismissedKeys.clear();
        setInlineNotice("");
        scheduleGoogleDocsAnalyze(buffer.getText(), "buffer", true);
        return;
      }
      setInlineNotice(
        "Selecione um trecho no Google Docs e pressione Ctrl+C, depois clique novamente.",
        4200
      );
    }

    function statusLabelForMode() {
      if (isAnalyzing) {
        return "Analisando texto do Google Docs…";
      }
      if (sourceMode === "selection") {
        return "Analisando texto selecionado no Google Docs";
      }
      if (sourceMode === "clipboard") {
        return "Analisando texto colado / copiado";
      }
      if (sourceMode === "dom") {
        return "Analisando texto acessível do documento";
      }
      if (sourceMode === "buffer") {
        return "Analisando parágrafo digitado em tempo real";
      }
      return "Digite no documento ou selecione um trecho para revisar.";
    }

    function renderGoogleDocsPopoverContent() {
      if (!popoverEl || popoverEl.hidden) {
        return;
      }
      popoverEl.classList.remove("gc-popover-compact");
      popoverEl.innerHTML = "";

      const header = document.createElement("div");
      header.className = "gc-popover-header";

      const brand = document.createElement("div");
      brand.className = "gc-popover-brand";

      const mark = document.createElement("span");
      mark.className =
        currentIssues.length > 0 ? "gc-brand-mark gc-mark-err" : "gc-brand-mark";
      mark.innerHTML = SVG_BRAND_MARK;
      brand.appendChild(mark);

      const titleSpan = document.createElement("span");
      titleSpan.className = "gc-brand-title";
      titleSpan.textContent =
        sourceMode === "idle" && currentIssues.length === 0
          ? "GrammarCraft · Docs"
          : "GrammarCraft";
      brand.appendChild(titleSpan);

      if (currentIssues.length > 0) {
        const countPill = document.createElement("span");
        countPill.className = "gc-count-pill";
        countPill.textContent = String(currentIssues.length);
        brand.appendChild(countPill);
      }
      header.appendChild(brand);

      const headerActions = document.createElement("div");
      headerActions.className = "gc-header-actions";

      const actionableCount = currentIssues.filter(
        (i) => Array.isArray(i.replacements) && i.replacements.length > 0
      ).length;
      if (actionableCount > 1) {
        const copyAllBtn = document.createElement("button");
        copyAllBtn.type = "button";
        copyAllBtn.className = "gc-btn-fixall";
        copyAllBtn.textContent = "Copiar tudo";
        copyAllBtn.title = "Copia o texto com todas as correções aplicadas";
        onUser(copyAllBtn, "click", () => {
          copyAllCorrectedText();
        });
        headerActions.appendChild(copyAllBtn);
      }

      const host = window.location.hostname || "docs.google.com";
      const pauseBtn = document.createElement("button");
      pauseBtn.type = "button";
      pauseBtn.className = "gc-icon-btn";
      pauseBtn.title = `Pausar GrammarCraft em ${host}`;
      pauseBtn.setAttribute("aria-label", `Pausar em ${host}`);
      pauseBtn.innerHTML = SVG_PAUSE;
      onUser(pauseBtn, "click", async () => {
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

      const closeBtn = document.createElement("button");
      closeBtn.type = "button";
      closeBtn.className = "gc-icon-btn";
      closeBtn.title = "Fechar";
      closeBtn.setAttribute("aria-label", "Fechar");
      closeBtn.innerHTML = SVG_CLOSE;
      onUser(closeBtn, "click", () => closePopover());
      headerActions.appendChild(closeBtn);

      header.appendChild(headerActions);
      popoverEl.appendChild(header);

      const body = document.createElement("div");
      body.className = "gc-popover-body";

      if (inlineNotice) {
        const noticeEl = document.createElement("div");
        noticeEl.className = "gc-inline-toast";
        noticeEl.textContent = inlineNotice;
        body.appendChild(noticeEl);
      }

      const statusEl = document.createElement("div");
      statusEl.className = "gc-gdocs-status";
      statusEl.textContent = statusLabelForMode();
      body.appendChild(statusEl);

      const list = popoverIssues && popoverIssues.length ? popoverIssues : currentIssues;
      const failed = lastCheck !== null && !lastCheck.ok;
      if (failed) {
        body.appendChild(
          createFailureCard(() => {
            const { text } = lastCheck;
            lastCheck = null;
            closePopover();
            scheduleGoogleDocsAnalyze(text, sourceMode, true);
          })
        );
      }
      if (!list.length && !failed) {
        const emptyCard = document.createElement("div");
        emptyCard.className = "gc-empty-card";
        const iconWrap = document.createElement("span");
        iconWrap.className = "gc-empty-icon";
        iconWrap.innerHTML = SVG_CHECK;
        emptyCard.appendChild(iconWrap);
        const copyWrap = document.createElement("div");
        const emptyTitle = document.createElement("div");
        emptyTitle.className = "gc-empty-title";
        emptyTitle.textContent =
          sourceMode === "idle" ? "Pronto para revisar" : "Tudo certo por aqui";
        copyWrap.appendChild(emptyTitle);
        const emptySub = document.createElement("div");
        emptySub.className = "gc-empty-sub";
        emptySub.textContent =
          sourceMode === "idle"
            ? "Digite no documento ou clique abaixo para revisar o texto selecionado."
            : "Nenhum erro encontrado neste trecho.";
        copyWrap.appendChild(emptySub);
        emptyCard.appendChild(copyWrap);
        body.appendChild(emptyCard);
      } else if (list.length) {
        const listEl = document.createElement("div");
        listEl.className = "gc-issue-list";

        for (const issue of list.slice(0, 8)) {
          const tone = issueCategoryTone(issue.category);
          const card = document.createElement("div");
          card.className = tone ? `gc-issue-card ${tone}` : "gc-issue-card";

          const top = document.createElement("div");
          top.className = "gc-issue-top";

          const catLabel = document.createElement("div");
          catLabel.className = "gc-cat-label";
          const catTitle = document.createElement("span");
          catTitle.className = "gc-cat-title";
          catTitle.textContent = issue.title
            ? `${sourceBadgeLabel(issue.source)} · ${issue.title}`
            : sourceBadgeLabel(issue.source);
          catLabel.appendChild(catTitle);
          top.appendChild(catLabel);
          card.appendChild(top);

          const snippetWord = getIssueSnippet(analyzedText, issue);
          const diffRow = createDiffRow(
            snippetWord,
            issue.replacements,
            (rep) => applyGoogleDocsReplacement(issue, rep),
            "Aplicar ou copiar sugestão (Ctrl+V)"
          );
          if (diffRow.childNodes.length > 0) {
            card.appendChild(diffRow);
          }

          if (issue.explanation) {
            const desc = document.createElement("div");
            desc.className = "gc-issue-desc";
            desc.textContent = issue.explanation;
            card.appendChild(desc);
          }

          const cardMicro = document.createElement("div");
          cardMicro.className = "gc-card-micro";
          if (isSingleWordSnippet(snippetWord)) {
            cardMicro.appendChild(
              createDictButton(snippetWord, () =>
                addWordToPersonalDictionary(snippetWord, analyzedText)
              )
            );
          }
          cardMicro.appendChild(
            createDismissButton(() => {
              const key = `${issue.rule_id}:${issue.start}:${issue.end}`;
              dismissedKeys.add(key);
              currentIssues = currentIssues.filter(
                (item) => `${item.rule_id}:${item.start}:${item.end}` !== key
              );
              popoverIssues = currentIssues;
              renderGoogleDocsPopoverContent();
              renderGoogleDocsPill();
            })
          );
          card.appendChild(cardMicro);

          listEl.appendChild(card);
        }

        body.appendChild(listEl);
      }

      renderRewriteSection(body, async (proposal) => {
        if (tryDirectIframeApply(proposal.original, proposal.rewritten)) {
          const msg = "Frase melhorada aplicada no Google Docs";
          setInlineNotice(msg);
          showFloatingToast(msg);
          return;
        }
        const copied = await copyTextToClipboard(proposal.rewritten);
        const msg = copied
          ? "Frase melhorada copiada — pressione Ctrl+V"
          : `Copie manualmente: ${proposal.rewritten}`;
        setInlineNotice(msg);
        showFloatingToast(msg);
      });

      const footer = document.createElement("div");
      footer.className = "gc-gdocs-footer";

      const rewriteBtn = document.createElement("button");
      rewriteBtn.type = "button";
      rewriteBtn.className = "gc-btn-rewrite";
      rewriteBtn.disabled = rewriteState.status === "loading";
      rewriteBtn.textContent =
        rewriteState.status === "loading" ? "✨ Melhorando…" : "✨ Melhorar frase";
      onUser(rewriteBtn, "click", () => {
        const candidateText =
          analyzedText ||
          readAnySelectionText() ||
          extractGoogleDocsText() ||
          buffer.getText();
        requestSentenceRewrite(candidateText, 0);
      });
      footer.appendChild(rewriteBtn);

      const reviewBtn = document.createElement("button");
      reviewBtn.type = "button";
      reviewBtn.className = "gc-btn-secondary";
      reviewBtn.textContent = "Revisar texto selecionado / colado";
      onUser(reviewBtn, "click", () => {
        reviewSelectionOrClipboard();
      });
      footer.appendChild(reviewBtn);

      body.appendChild(footer);
      popoverEl.appendChild(body);
    }

    // Bind top-document listeners cleanly for Google Docs canvas mode.
    document.addEventListener(
      "keydown",
      (ev) => {
        if (!ev) {
          return;
        }
        if (ev.key === "Escape") {
          if (ev.isTrusted) {
            closePopover();
          }
          return;
        }
        if (!isNonTypingKeyEvent(ev)) {
          markGdocsTypingActivity(false);
        }
      },
      true
    );

    document.addEventListener(
      "beforeinput",
      (ev) => {
        const inputType = (ev && ev.inputType) || "";
        markGdocsTypingActivity(inputType === "insertFromPaste");
      },
      true
    );

    document.addEventListener(
      "compositionupdate",
      () => {
        markGdocsTypingActivity(false);
      },
      true
    );

    document.addEventListener(
      "mouseup",
      (ev) => {
        const path = typeof ev.composedPath === "function" ? ev.composedPath() : [ev.target];
        if (path.includes(hostEl)) {
          return;
        }
        bindEventIframe();
        scheduleSelectionSync(true);
      },
      true
    );

    document.addEventListener("selectionchange", () => {
      scheduleSelectionSync(false);
    });

    document.addEventListener(
      "copy",
      (ev) => {
        const copied = cleanGoogleDocsText(
          (ev && ev.clipboardData && ev.clipboardData.getData("text/plain")) ||
            readAnySelectionText()
        ).trim();
        if (copied.length >= 2) {
          sourceMode = "selection";
          scheduleGoogleDocsAnalyze(copied, "selection", true);
        }
      },
      false
    );

    document.addEventListener(
      "paste",
      (ev) => {
        const target = ev && ev.target;
        if (
          target &&
          (target.tagName === "INPUT" || target.tagName === "TEXTAREA") &&
          (!containerEl || !containerEl.contains(target))
        ) {
          return;
        }
        const now = Date.now();
        if (lastInserted.via === "paste" && now - lastInserted.ts < 80) {
          return;
        }
        markGdocsTypingActivity(true);
        const pasted = cleanGoogleDocsText(
          ev && ev.clipboardData && ev.clipboardData.getData("text/plain")
        );
        if (pasted && buffer.insert(pasted)) {
          lastInserted = { text: pasted, ts: now, via: "paste" };
          onBufferMutated(true);
        }
      },
      true
    );

    document.addEventListener(
      "keyup",
      (ev) => {
        if (ev && ev.key === "Escape" && ev.isTrusted) {
          closePopover();
        }
      },
      true
    );

    document.addEventListener(
      "mousedown",
      (ev) => {
        const path = typeof ev.composedPath === "function" ? ev.composedPath() : [ev.target];
        if (path.includes(hostEl)) {
          return;
        }
        if (ev.isTrusted && popoverEl && !popoverEl.hidden) {
          closePopover();
        }
      },
      true
    );

    window.addEventListener("scroll", () => scheduleReposition(false), true);
    window.addEventListener("resize", () => scheduleReposition(false));

    function checkGoogleDocsDomTextChange() {
      if (isHostDisabled) {
        return;
      }
      const domText = extractGoogleDocsText();
      if (domText === lastObservedDomText) {
        return;
      }
      lastObservedDomText = domText;
      lastGdocsTextChangeAt = Date.now();
      analysisSeq += 1;
      if (domText.length >= 2 && domText !== analyzedText) {
        scheduleGoogleDocsAnalyze(domText, "dom", false);
      }
    }

    // Watch for asynchronous mount/recreation of Google Docs editor container & event iframe.
    if (typeof MutationObserver !== "undefined" && document.body) {
      domWatchObserver = new MutationObserver(() => {
        if (domWatchDebounce) {
          return;
        }
        domWatchDebounce = setTimeout(() => {
          domWatchDebounce = null;
          if (!containerEl || !containerEl.isConnected) {
            refreshContainerBinding();
          }
          if (!boundIframe || !boundIframe.isConnected) {
            bindEventIframe();
          }
          checkGoogleDocsDomTextChange();
        }, 350);
      });
      domWatchObserver.observe(document.body, { childList: true, subtree: true });
    }

    gdocsIdlePollTimer = setInterval(() => {
      checkGoogleDocsDomTextChange();
    }, 500);

    ensureUi();
    refreshContainerBinding();
    bindEventIframe();

    // Respect persisted host-disabled state right away on Google Docs startup.
    sendMsg({ type: "getStatus" }).then((status) => {
      const disabled =
        status &&
        status.ok &&
        status.settings &&
        Array.isArray(status.settings.disabledHosts)
          ? status.settings.disabledHosts
          : [];
      if (disabled.includes(window.location.hostname || "docs.google.com")) {
        isHostDisabled = true;
        hideAllOverlay();
        return;
      }
      renderGoogleDocsPill();
      const initialDomText = extractGoogleDocsText();
      lastObservedDomText = initialDomText;
      if (initialDomText.length >= 2) {
        scheduleGoogleDocsAnalyze(initialDomText, "dom", false, FOCUS_SETTLE_MS);
      }
    });

    return {
      positionUi: positionGoogleDocsUi,
      renderPill: renderGoogleDocsPill,
      renderPopoverContent: renderGoogleDocsPopoverContent,
      buffer,
      reviewSelectionOrClipboard,
      applyGoogleDocsReplacement,
    };
  }

  if (isGoogleDocsLocation(window.location, window === window.top)) {
    isGoogleDocsMode = true;
    gdocsAdapter = initGoogleDocsAdapter();
    return;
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
    "keydown",
    (event) => {
      if (!event) {
        return;
      }
      if (event.key === "Escape") {
        if (event.isTrusted) {
          closePopover();
        }
        return;
      }
      const editable = findEditableFromEvent(event);
      if (editable && !isNonTypingKeyEvent(event)) {
        markUserTyping(editable, IDLE_DEBOUNCE_MS);
      }
    },
    true
  );

  document.addEventListener(
    "paste",
    (event) => {
      const editable = findEditableFromEvent(event);
      if (editable) {
        lastPasteAt = Date.now();
        markUserTyping(editable, PASTE_SETTLE_MS);
      }
    },
    true
  );

  document.addEventListener(
    "input",
    (event) => {
      // Our own write (and the editor's echo of it) is not typing; anything else is.
      if (isApplyingProgrammaticEdit && !USER_INPUT_TYPE_RE.test((event && event.inputType) || "")) {
        return;
      }
      const editable = findEditableFromEvent(event);
      if (editable) {
        const isPasteInput =
          (event && event.inputType === "insertFromPaste") ||
          Date.now() - lastPasteAt < 80;
        markUserTyping(editable, isPasteInput ? PASTE_SETTLE_MS : IDLE_DEBOUNCE_MS);
      }
    },
    true
  );

  for (const type of ["cut", "drop", "compositionstart"]) {
    document.addEventListener(type, () => abortWrite("typing"), true);
  }

  document.addEventListener(
    "focusout",
    (event) => {
      if (!activeElement) {
        return;
      }
      const leaving = findEditableFromEvent(event);
      if (leaving !== activeElement) {
        return;
      }
      const nextTarget = event && event.relatedTarget;
      if (nextTarget && hostEl && (nextTarget === hostEl || hostEl.contains(nextTarget))) {
        return;
      }
      if (isTyping) {
        isTyping = false;
        clearTimeout(debounceTimer);
        debounceTimer = null;
        analysisSeq += 1;
        // Issues from before the typing are stale: drop them and check the final text.
        const text = getElementText(activeElement);
        currentIssues = currentIssues.filter((i) => i.at && i.at.snapshot === text);
        renderPill();
        scheduleAnalyze(FOCUS_SETTLE_MS);
      }
    },
    true
  );

  document.addEventListener(
    "keyup",
    (event) => {
      if (event.key === "Escape") {
        if (event.isTrusted) {
          closePopover();
        }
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
      if (event.isTrusted && popoverEl && !popoverEl.hidden) {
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
