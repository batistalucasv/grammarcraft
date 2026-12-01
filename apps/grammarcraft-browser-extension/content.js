"use strict";

(() => {
  const api = typeof browser !== "undefined" ? browser : chrome;
  const DEBOUNCE_MS = 350;

  let activeElement = null;
  let debounceTimer = null;
  let pillEl = null;
  let popoverEl = null;
  let currentIssues = [];
  let currentEngine = "wasm";
  let currentTranslateTarget = "off";
  let lastTranslatedText = "";
  let dismissedKeys = new Set();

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

  function ensureUi() {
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

  function positionUi(el) {
    if (!pillEl || !el) {
      return;
    }
    const rect = el.getBoundingClientRect();
    pillEl.style.top = `${Math.max(8, rect.bottom + window.scrollY - 28)}px`;
    pillEl.style.left = `${Math.max(8, rect.right + window.scrollX - 110)}px`;
    if (popoverEl && !popoverEl.hidden) {
      popoverEl.style.top = `${Math.max(8, rect.bottom + window.scrollY + 6)}px`;
      popoverEl.style.left = `${Math.max(8, rect.left + window.scrollX)}px`;
    }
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

  function renderPill() {
    ensureUi();
    if (
      !activeElement ||
      (currentIssues.length === 0 && currentTranslateTarget === "off")
    ) {
      pillEl.hidden = true;
      if (popoverEl) {
        popoverEl.hidden = true;
      }
      return;
    }
    pillEl.textContent =
      currentIssues.length > 0
        ? `GrammarCraft: ${currentIssues.length}`
        : `GrammarCraft · ${currentTranslateTarget.toUpperCase()}`;
    pillEl.hidden = false;
    positionUi(activeElement);
  }

  function triggerFieldTranslation() {
    if (!activeElement || currentTranslateTarget === "off") {
      return;
    }
    const text = getElementText(activeElement);
    if (!text.trim() || text === lastTranslatedText) {
      return;
    }
    api.runtime.sendMessage(
      { type: "translate", text, targetLang: currentTranslateTarget },
      (reply) => {
        if (!reply || !reply.ok || !reply.translated_text || !activeElement) {
          return;
        }
        const trailingSpace = /\s$/.test(text) ? text.slice(-1) : "";
        const nextText = `${reply.translated_text}${trailingSpace}`;
        lastTranslatedText = nextText;
        setElementText(activeElement, nextText);
        scheduleAnalyze();
      }
    );
  }

  function renderPopover() {
    ensureUi();
    if (!popoverEl || popoverEl.hidden) {
      return;
    }
    popoverEl.innerHTML = "";
    const header = document.createElement("div");
    header.className = "gc-ext-popover-header";
    header.textContent = `GrammarCraft (${currentIssues.length})`;
    popoverEl.appendChild(header);

    if (currentIssues.length > 1 || currentTranslateTarget !== "off") {
      const topActions = document.createElement("div");
      topActions.className = "gc-ext-issue-actions";
      topActions.style.marginBottom = "8px";
      if (currentIssues.length > 1) {
        const applyAllBtn = document.createElement("button");
        applyAllBtn.type = "button";
        applyAllBtn.className = "gc-ext-btn-primary";
        applyAllBtn.textContent = "Apply All";
        applyAllBtn.addEventListener("click", () => {
          if (!activeElement) {
            return;
          }
          const nextText = applyAllFixes(
            getElementText(activeElement),
            currentIssues
          );
          setElementText(activeElement, nextText);
          scheduleAnalyze();
        });
        topActions.appendChild(applyAllBtn);
      }
      if (currentTranslateTarget !== "off") {
        const translateBtn = document.createElement("button");
        translateBtn.type = "button";
        translateBtn.className = "gc-ext-btn-secondary";
        translateBtn.textContent = `Translate → ${currentTranslateTarget.toUpperCase()}`;
        translateBtn.addEventListener("click", triggerFieldTranslation);
        topActions.appendChild(translateBtn);
      }
      popoverEl.appendChild(topActions);
    }

    for (const issue of currentIssues.slice(0, 6)) {
      const card = document.createElement("div");
      card.className = "gc-ext-issue";

      const title = document.createElement("div");
      title.className = "gc-ext-issue-title";
      title.textContent = issue.title;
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
        renderPill();
        renderPopover();
      });
      actions.appendChild(dismissBtn);

      card.appendChild(actions);
      popoverEl.appendChild(card);
    }
    positionUi(activeElement);
  }

  function scheduleAnalyze() {
    clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => {
      if (!activeElement) {
        return;
      }
      const text = getElementText(activeElement);
      if (!text.trim()) {
        currentIssues = [];
        renderPill();
        return;
      }
      api.runtime.sendMessage({ type: "analyze", text }, (report) => {
        if (!report || !report.ok) {
          currentIssues = [];
          renderPill();
          return;
        }
        currentEngine = report.engine || "wasm";
        currentTranslateTarget = report.translateTarget || "off";
        currentIssues = (report.issues || []).filter(
          (issue) => !dismissedKeys.has(`${issue.rule_id}:${issue.start}:${issue.end}`)
        );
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
      });
    }, DEBOUNCE_MS);
  }

  document.addEventListener("focusin", (event) => {
    if (isEditableTarget(event.target)) {
      activeElement = event.target;
      dismissedKeys.clear();
      scheduleAnalyze();
    }
  });

  document.addEventListener("input", (event) => {
    if (event.target === activeElement) {
      scheduleAnalyze();
    }
  });
})();
