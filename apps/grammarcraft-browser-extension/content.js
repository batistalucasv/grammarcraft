"use strict";

(() => {
  const isFirefox = typeof browser !== "undefined";
  const api = isFirefox ? browser : chrome;
  const DEBOUNCE_MS = 350;

  let activeElement = null;
  let debounceTimer = null;
  let pillEl = null;
  let popoverEl = null;
  let underlineLayerEl = null;
  let currentIssues = [];
  let currentEngine = "wasm";
  let currentLang = "en-US";
  let currentTranslateTarget = "off";
  let currentAutoFix = false;
  let userClosedPopover = false;
  let lastAutoFixedText = "";
  let lastTranslatedText = "";
  let dismissedKeys = new Set();

  function sendMsg(msg) {
    if (isFirefox) {
      return api.runtime.sendMessage(msg);
    }
    return new Promise((resolve) => api.runtime.sendMessage(msg, resolve));
  }

  function isEditableTarget(el) {
    if (!el || el.nodeType !== Node.ELEMENT_NODE) {
      return false;
    }
    if (el.tagName === "TEXTAREA") {
      return !el.readOnly && !el.disabled;
    }
    if (el.tagName === "INPUT") {
      const type = (el.type || "text").toLowerCase();
      return (
        ["text", "search", "email", "url"].includes(type) &&
        !el.readOnly &&
        !el.disabled
      );
    }
    return el.isContentEditable === true;
  }

  function getElementText(el) {
    if (!el) {
      return "";
    }
    if (el.tagName === "TEXTAREA" || el.tagName === "INPUT") {
      return el.value || "";
    }
    return el.innerText || "";
  }

  function utf8ByteToCharIndex(text, byteIndex) {
    const encoder = new TextEncoder();
    const decoder = new TextDecoder("utf-8");
    const bytes = encoder.encode(text);
    return decoder.decode(bytes.slice(0, byteIndex)).length;
  }

  function sliceUtf8Bytes(text, byteStart, byteEnd) {
    const encoder = new TextEncoder();
    const decoder = new TextDecoder("utf-8");
    const bytes = encoder.encode(text);
    return decoder.decode(bytes.slice(byteStart, byteEnd));
  }

  function applyUtf8ByteReplacement(text, byteStart, byteEnd, replacement) {
    const encoder = new TextEncoder();
    const decoder = new TextDecoder("utf-8");
    const bytes = encoder.encode(text);
    const before = decoder.decode(bytes.slice(0, byteStart));
    const after = decoder.decode(bytes.slice(byteEnd));
    return `${before}${replacement}${after}`;
  }

  function setElementText(el, nextText) {
    if (el.tagName === "TEXTAREA" || el.tagName === "INPUT") {
      el.value = nextText;
      el.dispatchEvent(new Event("input", { bubbles: true }));
      return;
    }
    el.innerText = nextText;
    el.dispatchEvent(new Event("input", { bubbles: true }));
  }

  function applyAllFixes(text, issues) {
    const sorted = [...issues]
      .filter((i) => Array.isArray(i.replacements) && i.replacements.length > 0)
      .sort((a, b) => b.start - a.start);
    let updated = text;
    let lastStart = Infinity;
    for (const issue of sorted) {
      if (issue.end > lastStart) {
        continue;
      }
      updated = applyUtf8ByteReplacement(
        updated,
        issue.start,
        issue.end,
        issue.replacements[0]
      );
      lastStart = issue.start;
    }
    return updated;
  }

  function ensureUi() {
    if (!underlineLayerEl) {
      underlineLayerEl = document.createElement("div");
      underlineLayerEl.className = "gc-ext-underline-layer";
      underlineLayerEl.hidden = true;
      document.documentElement.appendChild(underlineLayerEl);
    }
    if (!pillEl) {
      pillEl = document.createElement("button");
      pillEl.type = "button";
      pillEl.className = "gc-ext-pill";
      pillEl.hidden = true;
      pillEl.addEventListener("click", () => {
        if (!popoverEl) {
          return;
        }
        popoverEl.hidden = !popoverEl.hidden;
        userClosedPopover = popoverEl.hidden;
        renderPopover();
      });
      document.documentElement.appendChild(pillEl);
    }
    if (!popoverEl) {
      popoverEl = document.createElement("div");
      popoverEl.className = "gc-ext-popover";
      popoverEl.hidden = true;
      document.documentElement.appendChild(popoverEl);
    }
  }

  function positionUi(el, anchorRect) {
    if (!pillEl || !el) {
      return;
    }
    const rect = el.getBoundingClientRect();
    pillEl.style.top = `${Math.max(8, rect.bottom + window.scrollY - 30)}px`;
    pillEl.style.left = `${Math.max(8, rect.right + window.scrollX - 150)}px`;
    if (popoverEl && !popoverEl.hidden) {
      const target = anchorRect || rect;
      popoverEl.style.top = `${Math.max(8, target.bottom + window.scrollY + 6)}px`;
      popoverEl.style.left = `${Math.max(8, target.left + window.scrollX)}px`;
    }
  }

  function underlineClass(category) {
    const cat = String(category || "").toLowerCase();
    if (cat.includes("clarity")) {
      return "gc-ext-underline gc-ext-underline-clarity";
    }
    if (cat.includes("style") || cat.includes("tone")) {
      return "gc-ext-underline gc-ext-underline-style";
    }
    return "gc-ext-underline";
  }

  function renderUnderlines() {
    ensureUi();
    underlineLayerEl.innerHTML = "";
    if (
      !activeElement ||
      currentIssues.length === 0 ||
      (activeElement.tagName !== "TEXTAREA" && activeElement.tagName !== "INPUT")
    ) {
      underlineLayerEl.hidden = true;
      return;
    }

    const rect = activeElement.getBoundingClientRect();
    const style = window.getComputedStyle(activeElement);
    underlineLayerEl.style.top = `${rect.top + window.scrollY}px`;
    underlineLayerEl.style.left = `${rect.left + window.scrollX}px`;
    underlineLayerEl.style.width = `${rect.width}px`;
    underlineLayerEl.style.height = `${rect.height}px`;
    underlineLayerEl.hidden = false;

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
      "whiteSpace",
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
    mirror.style.whiteSpace =
      activeElement.tagName === "INPUT" ? "pre" : "pre-wrap";

    const text = getElementText(activeElement);
    mirror.textContent = text;
    document.body.appendChild(mirror);
    mirror.scrollTop = activeElement.scrollTop;
    mirror.scrollLeft = activeElement.scrollLeft;

    const textNode = mirror.firstChild;
    if (textNode) {
      for (const issue of currentIssues.slice(0, 12)) {
        const cStart = utf8ByteToCharIndex(text, issue.start);
        const cEnd = utf8ByteToCharIndex(text, issue.end);
        if (cStart >= cEnd || cEnd > text.length) {
          continue;
        }
        const range = document.createRange();
        range.setStart(textNode, cStart);
        range.setEnd(textNode, cEnd);
        for (const r of range.getClientRects()) {
          if (r.width <= 0 || r.height <= 0) {
            continue;
          }
          const mark = document.createElement("span");
          mark.className = underlineClass(issue.category);
          mark.style.left = `${r.left - rect.left}px`;
          mark.style.top = `${r.top - rect.top}px`;
          mark.style.width = `${r.width}px`;
          mark.style.height = `${r.height}px`;
          mark.title = `${issue.title}: ${issue.explanation}`;
          mark.addEventListener("click", (ev) => {
            ev.stopPropagation();
            userClosedPopover = false;
            popoverEl.hidden = false;
            renderPopover([issue], r);
          });
          underlineLayerEl.appendChild(mark);
        }
      }
    }
    mirror.remove();
  }

  function renderPill() {
    ensureUi();
    if (!activeElement) {
      pillEl.hidden = true;
      if (popoverEl) {
        popoverEl.hidden = true;
      }
      return;
    }
    pillEl.classList.remove("gc-ext-pill-clean", "gc-ext-pill-issues");
    if (currentIssues.length > 0) {
      pillEl.classList.add("gc-ext-pill-issues");
      pillEl.textContent = `GrammarCraft · ${currentIssues.length} (${currentLang})`;
    } else if (currentTranslateTarget !== "off") {
      pillEl.textContent = `GrammarCraft · ${currentTranslateTarget.toUpperCase()}`;
    } else {
      pillEl.classList.add("gc-ext-pill-clean");
      pillEl.textContent = `GrammarCraft ✓ (${currentLang})`;
    }
    pillEl.hidden = false;
    positionUi(activeElement);
  }

  async function triggerFieldTranslation() {
    if (!activeElement || currentTranslateTarget === "off") {
      return;
    }
    const text = getElementText(activeElement);
    if (!text.trim() || text === lastTranslatedText) {
      return;
    }
    const reply = await sendMsg({
      type: "translate",
      text,
      targetLang: currentTranslateTarget,
    });
    if (!reply || !reply.ok || !reply.translated_text || !activeElement) {
      return;
    }
    const trailingSpace = /\s$/.test(text) ? text.slice(-1) : "";
    const nextText = `${reply.translated_text}${trailingSpace}`;
    lastTranslatedText = nextText;
    setElementText(activeElement, nextText);
    scheduleAnalyze();
  }

  function renderPopover(focusedIssues = null, anchorRect = null) {
    ensureUi();
    if (!popoverEl || popoverEl.hidden) {
      return;
    }
    const list = focusedIssues || currentIssues;
    popoverEl.innerHTML = "";

    const header = document.createElement("div");
    header.className = "gc-ext-popover-header";
    header.style.display = "flex";
    header.style.justifyContent = "space-between";
    header.style.alignItems = "center";
    const headerLabel = document.createElement("span");
    headerLabel.textContent = `GrammarCraft (${currentIssues.length} · ${currentLang})`;
    header.appendChild(headerLabel);

    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "gc-ext-btn-secondary";
    closeBtn.textContent = "×";
    closeBtn.addEventListener("click", () => {
      userClosedPopover = true;
      popoverEl.hidden = true;
    });
    header.appendChild(closeBtn);
    popoverEl.appendChild(header);

    const topActions = document.createElement("div");
    topActions.className = "gc-ext-issue-actions";
    topActions.style.marginBottom = "8px";
    if (currentIssues.length > 0) {
      const applyAllBtn = document.createElement("button");
      applyAllBtn.type = "button";
      applyAllBtn.className = "gc-ext-btn-primary";
      applyAllBtn.textContent =
        currentIssues.length > 1 ? "Corrigir Tudo" : "Corrigir";
      applyAllBtn.addEventListener("click", () => {
        if (!activeElement) {
          return;
        }
        const nextText = applyAllFixes(
          getElementText(activeElement),
          currentIssues
        );
        lastAutoFixedText = nextText;
        setElementText(activeElement, nextText);
        scheduleAnalyze();
      });
      topActions.appendChild(applyAllBtn);
    }
    const autoBtn = document.createElement("button");
    autoBtn.type = "button";
    autoBtn.className = currentAutoFix
      ? "gc-ext-btn-primary"
      : "gc-ext-btn-secondary";
    autoBtn.textContent = currentAutoFix ? "Auto: ON" : "Auto: OFF";
    autoBtn.addEventListener("click", async () => {
      currentAutoFix = !currentAutoFix;
      await sendMsg({
        type: "updateSettings",
        settings: { autoFix: currentAutoFix },
      });
      scheduleAnalyze();
    });
    topActions.appendChild(autoBtn);
    if (currentTranslateTarget !== "off") {
      const translateBtn = document.createElement("button");
      translateBtn.type = "button";
      translateBtn.className = "gc-ext-btn-secondary";
      translateBtn.textContent = `Translate → ${currentTranslateTarget.toUpperCase()}`;
      translateBtn.addEventListener("click", triggerFieldTranslation);
      topActions.appendChild(translateBtn);
    }
    popoverEl.appendChild(topActions);

    for (const issue of list.slice(0, 6)) {
      const card = document.createElement("div");
      card.className = "gc-ext-issue";

      const title = document.createElement("div");
      title.className = "gc-ext-issue-title";
      title.textContent = issue.title;
      card.appendChild(title);

      if (activeElement && issue.replacements && issue.replacements.length > 0) {
        const bad = sliceUtf8Bytes(
          getElementText(activeElement),
          issue.start,
          issue.end
        );
        const snippet = document.createElement("div");
        snippet.className = "gc-ext-snippet";
        snippet.textContent = `"${bad}" → "${issue.replacements[0]}"`;
        card.appendChild(snippet);
      }

      const desc = document.createElement("div");
      desc.className = "gc-ext-issue-desc";
      desc.textContent = issue.explanation;
      card.appendChild(desc);

      const actions = document.createElement("div");
      actions.className = "gc-ext-issue-actions";

      if (issue.replacements && issue.replacements.length > 0) {
        const fixBtn = document.createElement("button");
        fixBtn.type = "button";
        fixBtn.className = "gc-ext-btn-primary";
        fixBtn.textContent = issue.replacements[0];
        fixBtn.addEventListener("click", () => {
          if (!activeElement) {
            return;
          }
          const updated = applyUtf8ByteReplacement(
            getElementText(activeElement),
            issue.start,
            issue.end,
            issue.replacements[0]
          );
          setElementText(activeElement, updated);
          scheduleAnalyze();
        });
        actions.appendChild(fixBtn);
      }

      const dismissBtn = document.createElement("button");
      dismissBtn.type = "button";
      dismissBtn.className = "gc-ext-btn-secondary";
      dismissBtn.textContent = "Dismiss";
      dismissBtn.addEventListener("click", () => {
        dismissedKeys.add(`${issue.rule_id}:${issue.start}:${issue.end}`);
        currentIssues = currentIssues.filter(
          (item) =>
            `${item.rule_id}:${item.start}:${item.end}` !==
            `${issue.rule_id}:${issue.start}:${issue.end}`
        );
        renderUnderlines();
        renderPill();
        renderPopover();
      });
      actions.appendChild(dismissBtn);

      card.appendChild(actions);
      popoverEl.appendChild(card);
    }
    positionUi(activeElement, anchorRect);
  }

  function scheduleAnalyze() {
    clearTimeout(debounceTimer);
    debounceTimer = setTimeout(async () => {
      if (!activeElement) {
        return;
      }
      const text = getElementText(activeElement);
      if (!text.trim()) {
        currentIssues = [];
        renderUnderlines();
        renderPill();
        return;
      }
      const report = await sendMsg({ type: "analyze", text });
      if (!report || !report.ok) {
        currentIssues = [];
        renderUnderlines();
        renderPill();
        return;
      }
      currentEngine = report.engine || "wasm";
      currentLang = report.language_tag || "en-US";
      currentTranslateTarget = report.translateTarget || "off";
      currentAutoFix = Boolean(report.autoFix);
      currentIssues = (report.issues || []).filter(
        (issue) => !dismissedKeys.has(`${issue.rule_id}:${issue.start}:${issue.end}`)
      );
      if (
        currentAutoFix &&
        currentIssues.length > 0 &&
        /[.!?,;\s]\s*$/.test(text) &&
        text !== lastAutoFixedText &&
        activeElement
      ) {
        const fixed = applyAllFixes(text, currentIssues);
        if (fixed !== text) {
          lastAutoFixedText = fixed;
          setElementText(activeElement, fixed);
          scheduleAnalyze();
          return;
        }
      }
      if (currentIssues.length > 0 && !userClosedPopover && popoverEl) {
        popoverEl.hidden = false;
      } else if (currentIssues.length === 0 && popoverEl) {
        popoverEl.hidden = true;
      }
      renderUnderlines();
      renderPill();
      renderPopover();
      if (
        currentEngine === "native" &&
        currentTranslateTarget !== "off" &&
        /[.!?]\s$|\n$/.test(text) &&
        text !== lastTranslatedText
      ) {
        triggerFieldTranslation();
      }
    }, DEBOUNCE_MS);
  }

  document.addEventListener("focusin", (event) => {
    if (isEditableTarget(event.target)) {
      activeElement = event.target;
      userClosedPopover = false;
      dismissedKeys.clear();
      scheduleAnalyze();
    }
  });

  document.addEventListener("input", (event) => {
    if (event.target === activeElement) {
      scheduleAnalyze();
    }
  });

  window.addEventListener("scroll", () => renderUnderlines(), true);
  window.addEventListener("resize", () => renderUnderlines());
})();
