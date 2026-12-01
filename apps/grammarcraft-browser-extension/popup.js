"use strict";

(() => {
  const api = typeof browser !== "undefined" ? browser : chrome;
  const fields = ["engineMode", "lang", "audience", "formality", "translateTarget"];
  const autoFixEl = document.getElementById("autoFix");
  const metricsEl = document.getElementById("metrics");
  const nativeStatusEl = document.getElementById("nativeStatus");

  async function refresh() {
    api.runtime.sendMessage({ type: "getStatus" }, (resp) => {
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
    });
  }

  for (const id of fields) {
    const el = document.getElementById(id);
    if (!el) {
      continue;
    }
    el.addEventListener("change", () => {
      const patch = { [id]: el.value };
      if (id === "engineMode" && el.value === "native" && api.permissions) {
        api.permissions.request({ permissions: ["nativeMessaging"] }, (granted) => {
          if (!granted) {
            el.value = "wasm";
            patch.engineMode = "wasm";
          }
          api.runtime.sendMessage({ type: "updateSettings", settings: patch }, refresh);
        });
        return;
      }
      api.runtime.sendMessage({ type: "updateSettings", settings: patch }, refresh);
    });
  }

  if (autoFixEl) {
    autoFixEl.addEventListener("change", () => {
      api.runtime.sendMessage(
        { type: "updateSettings", settings: { autoFix: autoFixEl.checked } },
        refresh
      );
    });
  }

  refresh();
})();
