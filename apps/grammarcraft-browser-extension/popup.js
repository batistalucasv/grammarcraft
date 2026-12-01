"use strict";

(() => {
  const isFirefox = typeof browser !== "undefined";
  const api = isFirefox ? browser : chrome;
  const fields = ["engineMode", "modelProfile", "lang", "audience", "formality", "translateTarget"];
  const autoFixEl = document.getElementById("autoFix");
  const clarityToneEl = document.getElementById("clarityToneOptIn");
  const toggleSiteBtn = document.getElementById("toggleSiteBtn");
  const metricsEl = document.getElementById("metrics");
  const nativeStatusEl = document.getElementById("nativeStatus");
  let currentHost = "";
  let cachedDisabledHosts = [];

  async function resolveCurrentHost() {
    if (!api.tabs || !api.tabs.query) {
      return "";
    }
    try {
      const tabs = isFirefox
        ? await api.tabs.query({ active: true, currentWindow: true })
        : await new Promise((r) =>
            api.tabs.query({ active: true, currentWindow: true }, r)
          );
      const url = tabs && tabs[0] && tabs[0].url;
      return url ? new URL(url).hostname : "";
    } catch {
      return "";
    }
  }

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
    if (clarityToneEl) {
      clarityToneEl.checked = Boolean(settings.clarityToneOptIn);
    }
    cachedDisabledHosts = Array.isArray(settings.disabledHosts)
      ? settings.disabledHosts
      : [];
    if (!currentHost) {
      currentHost = await resolveCurrentHost();
    }
    if (toggleSiteBtn) {
      if (!currentHost) {
        toggleSiteBtn.hidden = true;
      } else {
        toggleSiteBtn.hidden = false;
        const isDisabled = cachedDisabledHosts.includes(currentHost);
        toggleSiteBtn.textContent = isDisabled
          ? `Reativar em ${currentHost}`
          : `Desativar em ${currentHost}`;
      }
    }
    if (resp.lastReport && resp.lastReport.ok) {
      const r = resp.lastReport;
      const count = Array.isArray(r.issues) ? r.issues.length : 0;
      const flesch =
        typeof r.flesch_reading_ease === "number"
          ? r.flesch_reading_ease.toFixed(1)
          : "-";
      const modelLabel =
        r.gector_quantized || settings.modelProfile === "gector-compact-int8"
          ? "GECToR INT8"
          : "Rules";
      metricsEl.textContent = `Score: ${r.score ?? "-"}/100 | Words: ${
        r.word_count ?? "-"
      } | Flesch: ${flesch} | Issues: ${count} | Model: ${modelLabel}`;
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

  if (clarityToneEl) {
    clarityToneEl.addEventListener("change", async () => {
      await sendMsg({
        type: "updateSettings",
        settings: { clarityToneOptIn: clarityToneEl.checked },
      });
      await refresh();
    });
  }

  if (toggleSiteBtn) {
    toggleSiteBtn.addEventListener("click", async () => {
      if (!currentHost) {
        return;
      }
      const next = cachedDisabledHosts.includes(currentHost)
        ? cachedDisabledHosts.filter((h) => h !== currentHost)
        : [...cachedDisabledHosts, currentHost];
      await sendMsg({
        type: "updateSettings",
        settings: { disabledHosts: next },
      });
      await refresh();
    });
  }

  refresh();
})();
