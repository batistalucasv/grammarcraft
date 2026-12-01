"use strict";

(() => {
  const isFirefox = typeof browser !== "undefined";
  const api = isFirefox ? browser : chrome;
  const DEBOUNCE_MS = 300;

  let activeElement = null;
  let debounceTimer = null;
  let pillEl = null;
  let popoverEl = null;
  let underlineLayerEl = null;
  let currentIssues = [];
  let dismissedKeys = new Set();
  let prevParagraphs = null;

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
      el.dispatchEvent(new Event("input", { bubbles: true }));
      return;
    }
    el.focus();
    const sel = window.getSelection();
    if (sel) {
      sel.selectAllChildren(el);
      if (document.execCommand && document.execCommand("insertText", false, nextText)) {
        return;
      }
    }
    el.innerText = nextText;
    el.dispatchEvent(
      new InputEvent("input", {
        bubbles: true,
        inputType: "insertText",
        data: nextText,
      })
    );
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
      pillEl.addEventListener("click", (ev) => {
        ev.stopPropagation();
        if (!popoverEl) {
          return;
        }
        popoverEl.hidden = !popoverEl.hidden;
        if (!popoverEl.hidden) {
          renderPopover(currentIssues);
        }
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
    pillEl.style.top = `${Math.max(8, rect.bottom + window.scrollY - 34)}px`;
    pillEl.style.left = `${Math.max(8, rect.right + window.scrollX - 38)}px`;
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

  function addMark(rect, r, issue) {
    if (r.width <= 0 || r.height <= 0) {
      return;
    }
    const mark = document.createElement("span");
    mark.className = underlineClass(issue.category);
    mark.style.left = `${r.left - rect.left}px`;
    mark.style.top = `${r.top - rect.top}px`;
    mark.style.width = `${r.width}px`;
    mark.style.height = `${r.height}px`;
    const showCard = (ev) => {
      ev.stopPropagation();
      popoverEl.hidden = false;
      renderPopover([issue], r);
    };
    mark.addEventListener("mouseenter", showCard);
    mark.addEventListener("click", showCard);
    underlineLayerEl.appendChild(mark);
  }

  function renderUnderlines() {
    ensureUi();
    underlineLayerEl.innerHTML = "";
    if (!activeElement || currentIssues.length === 0) {
      underlineLayerEl.hidden = true;
      return;
    }

    const rect = activeElement.getBoundingClientRect();
    underlineLayerEl.style.top = `${rect.top + window.scrollY}px`;
    underlineLayerEl.style.left = `${rect.left + window.scrollX}px`;
    underlineLayerEl.style.width = `${rect.width}px`;
    underlineLayerEl.style.height = `${rect.height}px`;
    underlineLayerEl.hidden = false;

    const text = getElementText(activeElement);
    if (activeElement.isContentEditable) {
      const walker = document.createTreeWalker(activeElement, NodeFilter.SHOW_TEXT);
      const firstText = walker.nextNode();
      if (firstText) {
        for (const issue of currentIssues.slice(0, 12)) {
          const cStart = utf8ByteToCharIndex(text, issue.start);
          const cEnd = utf8ByteToCharIndex(text, issue.end);
          if (cStart >= cEnd || cEnd > firstText.length) {
            continue;
          }
          const range = document.createRange();
          range.setStart(firstText, cStart);
          range.setEnd(firstText, cEnd);
          for (const r of range.getClientRects()) {
            addMark(rect, r, issue);
          }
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
    mirror.style.whiteSpace =
      activeElement.tagName === "INPUT" ? "pre" : "pre-wrap";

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
          addMark(rect, r, issue);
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
    pillEl.classList.toggle("gc-ext-pill-issues", currentIssues.length > 0);
    pillEl.textContent = currentIssues.length > 0 ? String(currentIssues.length) : "✓";
    pillEl.title =
      currentIssues.length > 0
        ? `GrammarCraft: ${currentIssues.length} sugestões`
        : "GrammarCraft: nenhum erro";
    pillEl.hidden = false;
    positionUi(activeElement);
  }

  function renderPopover(list = currentIssues, anchorRect = null) {
    ensureUi();
    if (!popoverEl || popoverEl.hidden) {
      return;
    }
    popoverEl.innerHTML = "";

    const header = document.createElement("div");
    header.className = "gc-ext-popover-header";
    const titleSpan = document.createElement("span");
    titleSpan.textContent =
      currentIssues.length > 0
        ? `GrammarCraft · ${currentIssues.length} sugestões`
        : "GrammarCraft · Tudo certo";
    header.appendChild(titleSpan);

    if (currentIssues.length > 1) {
      const fixAll = document.createElement("button");
      fixAll.type = "button";
      fixAll.className = "gc-ext-btn-primary";
      fixAll.textContent = "Corrigir tudo";
      fixAll.addEventListener("click", () => {
        if (!activeElement) {
          return;
        }
        setElementText(
          activeElement,
          applyAllFixes(getElementText(activeElement), currentIssues)
        );
        popoverEl.hidden = true;
        scheduleAnalyze();
      });
      header.appendChild(fixAll);
    }
    popoverEl.appendChild(header);

    for (const issue of list.slice(0, 5)) {
      const card = document.createElement("div");
      card.className = "gc-ext-issue";

      const title = document.createElement("div");
      title.className = "gc-ext-issue-title";
      const sourceLabel =
        issue.source === "model"
          ? "[Modelo INT8] "
          : issue.source === "spelling"
            ? "[Ortografia] "
            : issue.source === "rule"
              ? "[Regra] "
              : "";
      title.textContent = `${sourceLabel}${issue.title}`;
      card.appendChild(title);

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
          popoverEl.hidden = true;
          scheduleAnalyze();
        });
        actions.appendChild(fixBtn);
      }

      const dismissBtn = document.createElement("button");
      dismissBtn.type = "button";
      dismissBtn.className = "gc-ext-btn-secondary";
      dismissBtn.textContent = "Ignorar";
      dismissBtn.addEventListener("click", () => {
        dismissedKeys.add(`${issue.rule_id}:${issue.start}:${issue.end}`);
        currentIssues = currentIssues.filter(
          (item) =>
            `${item.rule_id}:${item.start}:${item.end}` !==
            `${issue.rule_id}:${issue.start}:${issue.end}`
        );
        popoverEl.hidden = true;
        renderUnderlines();
        renderPill();
      });
      actions.appendChild(dismissBtn);

      card.appendChild(actions);
      popoverEl.appendChild(card);
    }
    positionUi(activeElement, anchorRect);
  }

  function computeSingleParagraphDelta(text) {
    const encoder = new TextEncoder();
    const lines = text.split("\n");
    if (
      !prevParagraphs ||
      prevParagraphs.length !== lines.length ||
      lines.length <= 1
    ) {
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

  function scheduleAnalyze() {
    clearTimeout(debounceTimer);
    debounceTimer = setTimeout(async () => {
      if (!activeElement) {
        return;
      }
      const text = getElementText(activeElement);
      if (!text.trim()) {
        prevParagraphs = null;
        currentIssues = [];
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
      if (!report || !report.ok || report.disabled) {
        currentIssues = [];
        renderUnderlines();
        if (pillEl) {
          pillEl.hidden = Boolean(report && report.disabled);
        }
        return;
      }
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
      if (currentIssues.length === 0 && popoverEl) {
        popoverEl.hidden = true;
      }
      renderUnderlines();
      renderPill();
    }, DEBOUNCE_MS);
  }

  document.addEventListener("focusin", (event) => {
    if (isEditableTarget(event.target)) {
      activeElement = event.target;
      prevParagraphs = null;
      dismissedKeys.clear();
      scheduleAnalyze();
    }
  });

  document.addEventListener("input", (event) => {
    if (event.target === activeElement) {
      scheduleAnalyze();
    }
  });

  document.addEventListener("click", (event) => {
    if (
      popoverEl &&
      !popoverEl.hidden &&
      !popoverEl.contains(event.target) &&
      event.target !== pillEl
    ) {
      popoverEl.hidden = true;
    }
  });

  window.addEventListener("scroll", () => renderUnderlines(), true);
  window.addEventListener("resize", () => renderUnderlines());
})();
