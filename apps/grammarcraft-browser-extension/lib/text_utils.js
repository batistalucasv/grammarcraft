"use strict";

(function attachGrammarCraftTextUtils(root) {
  const IDLE_DEBOUNCE_MS = 850;
  const FOCUS_SETTLE_MS = 250;
  const PASTE_SETTLE_MS = 450;
  const HOVER_OPEN_DELAY_MS = 160;
  const HOVER_CLOSE_DELAY_MS = 260;
  const DEFAULT_DAEMON_URL = "http://127.0.0.1:47891";
  const SINGLE_WORD_RE = /^[\p{L}\p{M}'’-]{2,64}$/u;

  function utf8ByteToCharIndex(text, byteIndex) {
    const str = String(text ?? "");
    const target = Number(byteIndex);
    if (!Number.isFinite(target) || target <= 0 || str.length === 0) {
      return 0;
    }
    const encoder = new TextEncoder();
    const decoder = new TextDecoder("utf-8");
    const bytes = encoder.encode(str);
    const clamped = Math.max(0, Math.min(bytes.length, Math.trunc(target)));
    return decoder.decode(bytes.slice(0, clamped)).length;
  }

  function charIndexToUtf8Byte(text, charIndex) {
    const str = String(text ?? "");
    const target = Number(charIndex);
    if (!Number.isFinite(target) || target <= 0 || str.length === 0) {
      return 0;
    }
    const clamped = Math.max(0, Math.min(str.length, Math.trunc(target)));
    const encoder = new TextEncoder();
    return encoder.encode(str.slice(0, clamped)).length;
  }

  function utf8ByteSlice(text, byteStart, byteEnd) {
    const str = String(text ?? "");
    const encoder = new TextEncoder();
    const decoder = new TextDecoder("utf-8");
    const bytes = encoder.encode(str);
    const s = Math.max(
      0,
      Math.min(bytes.length, Number.isFinite(Number(byteStart)) ? Math.trunc(Number(byteStart)) : 0)
    );
    const e = Math.max(
      s,
      Math.min(bytes.length, Number.isFinite(Number(byteEnd)) ? Math.trunc(Number(byteEnd)) : s)
    );
    return decoder.decode(bytes.slice(s, e));
  }

  function applyUtf8ByteReplacement(text, byteStart, byteEnd, replacement) {
    const str = String(text ?? "");
    const encoder = new TextEncoder();
    const decoder = new TextDecoder("utf-8");
    const bytes = encoder.encode(str);
    const s = Math.max(
      0,
      Math.min(bytes.length, Number.isFinite(Number(byteStart)) ? Math.trunc(Number(byteStart)) : 0)
    );
    const e = Math.max(
      s,
      Math.min(bytes.length, Number.isFinite(Number(byteEnd)) ? Math.trunc(Number(byteEnd)) : s)
    );
    const before = decoder.decode(bytes.slice(0, s));
    const after = decoder.decode(bytes.slice(e));
    return `${before}${String(replacement ?? "")}${after}`;
  }

  function normalizeDictionaryWord(raw) {
    return String(raw ?? "").trim().toLowerCase();
  }

  function isSingleWordSnippet(snippet) {
    return typeof snippet === "string" && SINGLE_WORD_RE.test(snippet.trim());
  }

  function normalizeHostname(rawUrlOrHost) {
    const candidate = String(rawUrlOrHost ?? "").trim();
    if (!candidate) {
      return "";
    }
    if (candidate.includes("://")) {
      try {
        return new URL(candidate).hostname.toLowerCase().replace(/\.$/, "");
      } catch {
        return "";
      }
    }
    const stripped = candidate
      .split(/[/?#]/)[0]
      .replace(/:\d+$/, "")
      .trim()
      .toLowerCase()
      .replace(/\.$/, "");
    if (!stripped || /\s/.test(stripped)) {
      return "";
    }
    return stripped;
  }

  function normalizeLoopbackUrl(rawUrl, fallbackUrl = DEFAULT_DAEMON_URL) {
    const candidate = String(rawUrl || fallbackUrl).trim();
    if (!candidate) {
      return fallbackUrl;
    }
    let parsed;
    try {
      parsed = new URL(candidate);
    } catch {
      throw new Error(
        "Invalid daemon URL. Use http://127.0.0.1:<port> or http://localhost:<port>."
      );
    }
    if (parsed.protocol !== "http:") {
      throw new Error("Daemon URL must use http:// on loopback (127.0.0.1 or localhost).");
    }
    if (parsed.username || parsed.password) {
      throw new Error("Daemon URL must not include embedded credentials.");
    }
    const host = parsed.hostname.toLowerCase();
    if (host !== "127.0.0.1" && host !== "localhost") {
      throw new Error(
        `Remote host "${host}" is blocked for privacy. Only 127.0.0.1 or localhost is allowed.`
      );
    }
    return parsed.origin;
  }

  const exportsObj = Object.freeze({
    IDLE_DEBOUNCE_MS,
    FOCUS_SETTLE_MS,
    PASTE_SETTLE_MS,
    HOVER_OPEN_DELAY_MS,
    HOVER_CLOSE_DELAY_MS,
    DEFAULT_DAEMON_URL,
    SINGLE_WORD_RE,
    utf8ByteToCharIndex,
    charIndexToUtf8Byte,
    utf8ByteSlice,
    applyUtf8ByteReplacement,
    normalizeDictionaryWord,
    isSingleWordSnippet,
    normalizeHostname,
    normalizeLoopbackUrl,
  });

  if (root && typeof root === "object") {
    root.GrammarCraftTextUtils = exportsObj;
  }
  if (typeof module !== "undefined" && module && module.exports) {
    module.exports = exportsObj;
  }
})(
  typeof globalThis !== "undefined"
    ? globalThis
    : typeof window !== "undefined"
      ? window
      : typeof self !== "undefined"
        ? self
        : this
);
