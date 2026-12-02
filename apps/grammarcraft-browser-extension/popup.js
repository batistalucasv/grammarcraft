"use strict";

(() => {
  const isFirefox = typeof browser !== "undefined";
  const api = isFirefox ? browser : chrome;
  const fields = ["engineMode", "modelProfile", "lang", "audience", "formality", "translateTarget"];
  const clarityToneEl = document.getElementById("clarityToneOptIn");
  const toggleSiteBtn = document.getElementById("toggleSiteBtn");
  const metricsEl = document.getElementById("metrics");
  const nativeStatusEl = document.getElementById("nativeStatus");
  const daemonConfigEl = document.getElementById("daemonConfig");
  const daemonUrlEl = document.getElementById("daemonUrl");
  const daemonTokenEl = document.getElementById("daemonToken");
  const testDaemonBtn = document.getElementById("testDaemonBtn");
  const daemonStatusEl = document.getElementById("daemonStatus");
  const dictCountEl = document.getElementById("dictCount");
  const clearDictBtn = document.getElementById("clearDictBtn");
  let currentHost = "";
  let cachedDisabledHosts = [];
  let daemonHealthChecked = false;

  function renderPersonalDictionary(words) {
    const count = Array.isArray(words) ? words.length : 0;
    if (dictCountEl) {
      dictCountEl.textContent = `Dicionário pessoal: ${count} ${
        count === 1 ? "palavra" : "palavras"
      }`;
    }
    if (clearDictBtn) {
      clearDictBtn.disabled = count === 0;
    }
  }

  function setDaemonStatus(text, kind = "") {
    if (!daemonStatusEl) {
      return;
    }
    daemonStatusEl.textContent = text;
    daemonStatusEl.className = kind ? `daemon-status ${kind}` : "daemon-status";
  }

  async function saveDaemonInputs() {
    const daemonUrl = daemonUrlEl ? daemonUrlEl.value.trim() : "";
    const daemonToken = daemonTokenEl ? daemonTokenEl.value.trim() : "";
    const res = await sendMsg({
      type: "updateSettings",
      settings: {
        daemonUrl: daemonUrl || "http://127.0.0.1:47891",
        daemonToken,
      },
    });
    if (!res || !res.ok) {
      setDaemonStatus((res && res.error) || "Configuração do daemon inválida.", "err");
      return false;
    }
    if (daemonUrlEl && res.settings && res.settings.daemonUrl) {
      daemonUrlEl.value = res.settings.daemonUrl;
    }
    return true;
  }

  async function runDaemonHealthCheck(saveFirst = false) {
    if (saveFirst) {
      const saved = await saveDaemonInputs();
      if (!saved) {
        return;
      }
    }
    setDaemonStatus("Testando conexão...");
    const resp = await sendMsg({
      type: "checkDaemonHealth",
      daemonUrl: daemonUrlEl ? daemonUrlEl.value.trim() : undefined,
      daemonToken: daemonTokenEl ? daemonTokenEl.value.trim() : undefined,
    });
    if (resp && resp.ok) {
      const specialists = Array.isArray(resp.onnx_specialists)
        ? resp.onnx_specialists.filter(Boolean)
        : [];
      if (specialists.length > 0) {
        setDaemonStatus(`Conectado · ONNX: ${specialists.join(", ")}`, "ok");
      } else {
        const ver = resp.version ? ` v${resp.version}` : "";
        setDaemonStatus(`Conectado${ver} · sem modelos ONNX carregados`, "ok");
      }
    } else {
      setDaemonStatus(
        `Desconectado: ${(resp && resp.error) || "daemon inacessível"}`,
        "err"
      );
    }
  }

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
    if (clarityToneEl) {
      clarityToneEl.checked = Boolean(settings.clarityToneOptIn);
    }
    renderPersonalDictionary(settings.personalDictionary);
    const isDaemonMode = settings.engineMode === "daemon";
    if (daemonConfigEl) {
      daemonConfigEl.hidden = !isDaemonMode;
    }
    if (daemonUrlEl && document.activeElement !== daemonUrlEl) {
      daemonUrlEl.value = settings.daemonUrl || "http://127.0.0.1:47891";
    }
    if (daemonTokenEl && document.activeElement !== daemonTokenEl) {
      daemonTokenEl.value = settings.daemonToken || "";
    }
    if (isDaemonMode && !daemonHealthChecked && settings.daemonToken) {
      daemonHealthChecked = true;
      runDaemonHealthCheck(false);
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
        r.engine === "daemon"
          ? "Local Daemon"
          : r.gector_quantized || settings.modelProfile === "gector-compact-int8"
            ? "GECToR INT8"
            : "Rules";
      const fallbackTag = r.daemonFallback ? " (WASM fallback)" : "";
      metricsEl.textContent = `Score: ${r.score ?? "-"}/100 | Words: ${
        r.word_count ?? "-"
      } | Flesch: ${flesch} | Issues: ${count} | Model: ${modelLabel}${fallbackTag}`;
    }
    if (settings.engineMode === "native") {
      nativeStatusEl.textContent =
        "Using grammarcraft-cli native-messaging (requires optional nativeMessaging permission).";
    } else if (isDaemonMode) {
      if (resp.lastReport && resp.lastReport.daemonFallback) {
        nativeStatusEl.textContent = `Local Daemon indisponível — usando fallback WASM (${
          resp.lastReport.daemonError || "sem conexão"
        }).`;
      } else {
        nativeStatusEl.textContent =
          "Using local loopback daemon (127.0.0.1 ONNX — Snap Firefox compatible).";
      }
    } else {
      nativeStatusEl.textContent =
        "Running locally in WebAssembly (no network, no desktop daemon required).";
    }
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
      if (id === "engineMode" && el.value === "daemon") {
        daemonHealthChecked = false;
      }
      await sendMsg({ type: "updateSettings", settings: patch });
      await refresh();
    });
  }

  if (daemonUrlEl) {
    daemonUrlEl.addEventListener("change", async () => {
      await saveDaemonInputs();
    });
  }

  if (daemonTokenEl) {
    daemonTokenEl.addEventListener("change", async () => {
      await saveDaemonInputs();
    });
  }

  if (testDaemonBtn) {
    testDaemonBtn.addEventListener("click", async () => {
      daemonHealthChecked = true;
      await runDaemonHealthCheck(true);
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

  if (clearDictBtn) {
    clearDictBtn.addEventListener("click", async () => {
      if (clearDictBtn.disabled) {
        return;
      }
      const res = await sendMsg({
        type: "clearDictionary",
        action: "clearDictionary",
      });
      if (res && res.ok) {
        renderPersonalDictionary([]);
      }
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
