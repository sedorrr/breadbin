// Gestaltung der Plugins (Recht ui.extend, Feld ui.style) – gemeinsam für Hauptfenster,
// Plugin-Fenster und Anleitungsfenster.
// Einstellungen eines Gestaltungs-Plugins (Auswahl, Ja/Nein) kommen als Merkmal am <html>
// (`data-<plugin>-<schlüssel>="wert"`) und als CSS-Variable (`--<plugin>-<schlüssel>`) an.
"use strict";

let pluginStyleAttrs = [];

/** Stylesheets als <style data-plugin> ans Ende des Kopfs (nach style.css, damit sie gelten). */
function applyPluginStyles(styles) {
  const root = document.documentElement;
  document.querySelectorAll("style[data-plugin]").forEach((s) => s.remove());
  for (const [attr, prop] of pluginStyleAttrs) {
    root.removeAttribute(attr);
    root.style.removeProperty(prop);
  }
  pluginStyleAttrs = [];
  for (const s of styles ?? []) {
    for (const [key, value] of s.settings ?? []) {
      const attr = `data-${s.plugin}-${key}`, prop = `--${s.plugin}-${key}`;
      root.setAttribute(attr, value);
      root.style.setProperty(prop, value);
      pluginStyleAttrs.push([attr, prop]);
    }
    const el = document.createElement("style");
    el.dataset.plugin = s.plugin;
    el.textContent = s.css;
    document.head.appendChild(el);
  }
}
