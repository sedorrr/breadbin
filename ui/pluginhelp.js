// Anleitungsfenster eines Plugins (pluginhelp.html): zeigt den Inhalt, den das Hauptfenster gebaut
// hat (Beschreibung, Rechte, Angebote, Anleitung). Links öffnen im Browser.
// Nutzt aus i18n.js: translateDom; aus pluginstyle.js: applyPluginStyles.
"use strict";

(async () => {
  const { invoke } = window.__TAURI__.core;
  translateDom();
  // Gestaltung der Plugins gilt auch hier.
  invoke("plugin_styles").then((r) => applyPluginStyles(r.styles)).catch(() => {});
  const root = document.getElementById("help");
  try {
    root.innerHTML = await invoke("plugin_help_page");
  } catch (e) {
    root.textContent = String(e);
  }
  root.addEventListener("click", (ev) => {
    const a = ev.target.closest("a[data-url]");
    if (!a) return;
    ev.preventDefault();
    invoke("plugin:opener|open_url", { url: a.dataset.url }).catch(() => {});
  });
})();
