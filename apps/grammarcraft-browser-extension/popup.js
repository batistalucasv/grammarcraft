"use strict";

(() => {
  const isFirefox = typeof browser !== "undefined";
  const api = isFirefox ? browser : chrome;
  const fields = ["engineMode", "lang", "audience", "formality", "translateTarget"];
  const autoFixEl = document.getElementById("autoFix");
  const metricsEl = document.getElementById("metrics");
  const nativeStatusEl = document.getElementById("nativeStatus");

  function sendMsg(msg) {
    if (isFirefox) {
      return api.runtime.sendMessage(msg);
    }
    return new Promise((resolve) => api.runtime.sendMessage(msg, resolve));
  }

  async function refresh() {
    const resp = await sendMsg({ type: "getStatus" });
    if (!resp || !resp.ok) {
      return;
    }
    const settings = resp.settings || {};
    for (const id of fields) {
      const el = document.getElementById(id);
      if (el && settings[id]) {
        el.value = settings[id];
      }
    }
    if (autoFixEl) {
      autoFixEl.checked = Boolean(settings.autoFix);
    }
    if (resp.lastReport && resp.lastReport.ok) {
      const r = resp.lastReport;
      const count = Array.isArray(r.issues) ? r.issues.length : 0;
      const flesch =
        typeof r.flesch_reading_ease === "number"
          ? r.flesch_reading_ease.toFixed(1)
          : "-";
      metricsEl.textContent = `Score: ${r.score ?? "-"}/100 | Words: ${
        r.word_count ?? "-"
      } | Flesch: ${flesch} | Issues: ${count}`;
    }
    nativeStatusEl.textContent =
      settings.engineMode === "native"
        ? "Using grammarcraft-cli native-messaging (requires optional nativeMessaging permission)."
        : "Running locally in WebAssembly (no network, no desktop daemon required).";
  }

  for (const id of fields) {
    const el = document.getElementById(id);
    if (!el) {
      continue;
    }
    el.addEventListener("change", async () => {
      const patch = { [id]: el.value };
      if (id === "engineMode" && el.value === "native" && api.permissions) {
        const granted = await api.permissions.request({
          permissions: ["nativeMessaging"],
        });
        if (!granted) {
          el.value = "wasm";
          patch.engineMode = "wasm";
        }
      }
      await sendMsg({ type: "updateSettings", settings: patch });
      await refresh();
    });
  }

  if (autoFixEl) {
    autoFixEl.addEventListener("change", async () => {
      await sendMsg({
        type: "updateSettings",
        settings: { autoFix: autoFixEl.checked },
      });
      await refresh();
    });
  }

  refresh();
})();
