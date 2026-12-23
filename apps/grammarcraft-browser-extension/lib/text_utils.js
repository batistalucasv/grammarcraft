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

  const BLOCK_TAGS = new Set(
    ("ADDRESS ARTICLE ASIDE BLOCKQUOTE CAPTION DD DETAILS DIALOG DIV DL DT FIELDSET FIGCAPTION " +
      "FIGURE FOOTER FORM H1 H2 H3 H4 H5 H6 HEADER HR LI MAIN NAV OL P PRE SECTION SUMMARY " +
      "TABLE TBODY TD TFOOT TH THEAD TR UL").split(" ")
  );
  // Elements that show something but contribute no text: an edit must not swallow them.
  const ATOM_TAGS = new Set(
    "AUDIO BUTTON CANVAS EMBED HR IFRAME IMG INPUT MATH OBJECT SELECT SVG TEXTAREA VIDEO".split(" ")
  );

  // The single text model of a contenteditable root: the string that is analyzed, plus where
  // each of its UTF-16 ranges lives in the DOM. `styleOf` is getComputedStyle when available.
  function textModel(root, styleOf) {
    const segments = [];
    const breaks = []; // offsets of newlines that exist in no text node
    const atoms = []; // offsets of non-text elements
    let text = "";
    let lineUsed = false;
    let breakDue = false;
    const newline = () => {
      breaks.push(text.length);
      text += "\n";
    };
    const flush = () => {
      if (breakDue) {
        breakDue = false;
        newline();
      }
    };
    const endLine = () => {
      if (lineUsed) {
        breakDue = true;
        lineUsed = false;
      }
    };
    const styleFor = (el) => (styleOf && el ? styleOf(el) : null) || {};
    const isBlock = (el) => {
      const display = styleFor(el).display;
      if (display) {
        return !/^(inline|contents|ruby)/.test(display);
      }
      return BLOCK_TAGS.has(String(el.tagName).toUpperCase());
    };

    const walk = (parent, parentIsBlock, locked) => {
      const children = Array.from(parent.childNodes || []);
      children.forEach((node, index) => {
        if (node.nodeType === 3) {
          let value = String(node.nodeValue || "").replace(/\u00a0/g, " ");
          if (!/^pre|break-spaces/.test(styleFor(parent).whiteSpace || "")) {
            // Source indentation between blocks is not text the user sees.
            const beside = [children[index - 1], children[index + 1]];
            if (
              /^[ \t\r\n]*[\r\n][ \t\r\n]*$/.test(value) &&
              beside.some((n) => !n || (n.nodeType === 1 && isBlock(n)))
            ) {
              return;
            }
            value = value.replace(/[\r\n]/g, " ");
          }
          if (!value) {
            return;
          }
          flush();
          segments.push({ node, start: text.length, end: text.length + value.length, locked });
          text += value;
          lineUsed = true;
          return;
        }
        if (node.nodeType !== 1) {
          return;
        }
        const tag = String(node.tagName).toUpperCase();
        if (tag === "SCRIPT" || tag === "STYLE" || styleFor(node).display === "none") {
          return;
        }
        if (tag === "BR") {
          flush();
          // A <br> closing a block only gives that line its height.
          if (parentIsBlock && index === children.length - 1) {
            lineUsed = true;
          } else {
            newline();
            lineUsed = false;
          }
          return;
        }
        const block = isBlock(node);
        if (block) {
          endLine();
        }
        const fixed = node.getAttribute && node.getAttribute("contenteditable") === "false";
        if (fixed || ATOM_TAGS.has(tag)) {
          atoms.push(text.length + (breakDue ? 1 : 0));
        }
        walk(node, block, locked || Boolean(fixed));
        if (fixed || ATOM_TAGS.has(tag)) {
          atoms.push(text.length);
        }
        if (block) {
          endLine();
        }
      });
    };
    walk(root, true, false);
    return { text, segments, breaks, atoms };
  }

  // DOM boundary points for [start, end), or null when the span cannot be edited in place.
  function locateSpan(model, start, end) {
    if (!(start >= 0 && end > start && end <= model.text.length)) {
      return null;
    }
    const first = model.segments.find((s) => s.start <= start && start < s.end);
    const last = model.segments.find((s) => s.start < end && end <= s.end);
    if (
      !first ||
      !last ||
      model.breaks.some((at) => at >= start && at < end) ||
      model.atoms.some((at) => at > start && at < end) ||
      model.segments.some((s) => s.locked && s.start < end && s.end > start)
    ) {
      return null;
    }
    return {
      startNode: first.node,
      startOffset: start - first.start,
      endNode: last.node,
      endOffset: end - last.start,
    };
  }

  // True when `text` still holds exactly what the edit was computed against, at its offsets.
  function editMatches(text, edit) {
    return (
      Number.isInteger(edit.start) &&
      Number.isInteger(edit.end) &&
      edit.start >= 0 &&
      edit.end > edit.start &&
      edit.end <= text.length &&
      typeof edit.expected === "string" &&
      typeof edit.replacement === "string" &&
      text.slice(edit.start, edit.end) === edit.expected
    );
  }

  // New start of [start, end) after `before` became `after`, or null if the change touched it.
  function rebaseOffset(before, after, start, end) {
    const max = Math.min(before.length, after.length);
    let head = 0;
    while (head < max && before[head] === after[head]) {
      head += 1;
    }
    let tail = 0;
    while (tail < max - head && before[before.length - 1 - tail] === after[after.length - 1 - tail]) {
      tail += 1;
    }
    if (end <= head) {
      return start;
    }
    return start >= before.length - tail ? start + after.length - before.length : null;
  }

  const exportsObj = Object.freeze({
    textModel,
    locateSpan,
    editMatches,
    rebaseOffset,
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
