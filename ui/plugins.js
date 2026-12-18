// Erweiterungen (Plugins): Liste in der Seitenleiste, Einstellungen, Aktionen mit Vorschau,
// Verlauf mit Zurückholen und automatische Läufe (Programmstart, Uhrzeit).
// Nutzt aus app.js: $, esc, t, invoke, listen, setStatus, devices, LANG, LOCALE.
"use strict";

Object.assign(EN, {
  "Erweiterungen": "Extensions",
  "Plugins ergänzen Breadbin um weitere Funktionen. Jedes Plugin ist ein eigenes Programm und anfangs ausgeschaltet.":
    "Plugins add more functions to Breadbin. Each plugin is a program of its own and starts switched off.",
  "Verlauf …": "History …",
  "Automatik …": "Automation …",
  "Eigene Plugins gehören in diesen Ordner:": "Your own plugins go into this folder:",
  "Keine Plugins gefunden.": "No plugins found.",
  "mitgeliefert": "bundled",
  "Einstellungen …": "Settings …",
  "Anleitung …": "Guide …",
  "Anleitung": "Guide",
  "Beschreibung, Rechte und Anleitung in eigenem Fenster": "Description, permissions and guide in a window of its own",
  "selbst installiert": "installed by you",
  "Was das Plugin darf": "What the plugin may do",
  "Keine besonderen Rechte.": "No special permissions.",
  "Was es anbietet": "What it offers",
  "Knöpfe in der Seitenleiste": "Buttons in the sidebar",
  "Rechtsklick auf Spiele": "Right-click on games",
  "An Listen („Listen verwalten …“)": "At lists (“Manage lists …”)",
  "Im ⋯-Menü der Geräte": "In the ⋯ menu of devices",
  "Spalten in der Spieleliste": "Columns in the game list",
  "Abschnitte in der Detailansicht": "Sections in the detail view",
  "Karten in der Seitenleiste": "Cards in the sidebar",
  "Gestaltung": "Style",
  "ändert Farben und Aussehen von Breadbin": "changes the colours and look of Breadbin",
  "Einstellungen": "Settings",
  "Dieses Plugin bringt keine eigene Anleitung mit.": "This plugin has no guide of its own.",
  "Anleitung lässt sich nicht lesen: {error}": "Guide cannot be read: {error}",
  "Ordner": "Folder",
  "Autor": "Author",
  "Lizenz": "Licence",
  "Einschalten": "Turn on",
  "Ausschalten": "Turn off",
  "Plugin „{name}“ einschalten?": "Turn on plugin “{name}”?",
  "Ein Plugin läuft als eigenes Programm mit deinen Rechten. Schalte nur Plugins ein, denen du vertraust. Es darf:":
    "A plugin runs as a program of its own with your permissions. Only turn on plugins you trust. It may:",
  "deine Bibliothek und Listen lesen": "read your library and lists",
  "deine Geräte sehen (ohne Passwörter)": "see your devices (without passwords)",
  "Ordner auf Geräten lesen und Prüfsummen holen": "read folders on devices and fetch checksums",
  "Änderungen auf Geräten vorschlagen (mit Vorschau)": "propose changes on devices (with preview)",
  "neue lokale Dateien vorschlagen (mit Vorschau)": "propose new local files (with preview)",
  "Defekt": "Broken",
  "Speichern": "Save",
  "Abbrechen": "Cancel",
  "Schließen": "Close",
  "Wählen …": "Choose …",
  "Hinzufügen": "Add",
  "Entfernen": "Remove",
  "Eintrag hinzufügen": "Add entry",
  "Ordner": "Folder",
  "Liste": "List",
  "– kein Gerät –": "– no device –",
  "Ein Muster je Zeile, z. B. *.d64 oder Demos/*": "One pattern per line, e.g. *.d64 or Demos/*",
  "Welches Profil?": "Which profile?",
  "Noch kein Profil angelegt – bitte zuerst in den Einstellungen des Plugins.": "No profile yet – please add one in the plugin's settings first.",
  "Starten": "Start",
  "{name} läuft …": "{name} is running …",
  "Nichts zu tun.": "Nothing to do.",
  "Vorschau": "Preview",
  "Ausführen": "Run",
  "Verwerfen": "Discard",
  "alle": "all",
  "keine": "none",
  "{n} von {m} angehakt": "{n} of {m} ticked",
  "Hinweise": "Notes",
  "Nicht übernommen": "Not accepted",
  "Neu": "New",
  "Geändert": "Changed",
  "Aus der Liste": "From the list",
  "Nur auf dem Gerät": "Only on the device",
  "Nicht mehr in der Liste": "No longer in the list",
  "Auf dem Gerät verändert (bleibt)": "Changed on the device (kept)",
  "Leere Datei (übersprungen)": "Empty file (skipped)",
  "Ausgelassen": "Excluded",
  "Gleich": "Identical",
  "hochladen": "upload",
  "ersetzen": "replace",
  "löschen": "delete",
  "Ordner anlegen": "create folder",
  "kopieren": "copy",
  "herunterladen": "download",
  "{n} Dateien sollen auf dem Gerät gelöscht werden. Vorher wird jede gesichert. Wirklich?":
    "{n} files are to be deleted on the device. Each one is backed up first. Really?",
  "Fertig: {ok} erledigt, {failed} fehlgeschlagen, {skipped} nicht angehakt.": "Done: {ok} done, {failed} failed, {skipped} not ticked.",
  "Abgebrochen.": "Cancelled.",
  "Verlauf": "History",
  "Was Plugins ausgeführt haben. Überschriebene und gelöschte Dateien wurden vorher gesichert und lassen sich zurückholen.":
    "What plugins have run. Overwritten and deleted files were backed up first and can be restored.",
  "Noch nichts ausgeführt.": "Nothing run yet.",
  "automatisch": "automatic",
  "zurückgeholt": "restored",
  "Zurückholen …": "Restore …",
  "Zurückholen": "Restore",
  "Sicherung zurückschreiben": "write backup back",
  "neue Datei entfernen": "remove new file",
  "neue lokale Datei entfernen": "remove new local file",
  "Diesen Lauf zurückholen?": "Restore this run?",
  "Nichts zurückzuholen.": "Nothing to restore.",
  "Zurückgeholt, {n} Fehler.": "Restored, {n} errors.",
  "Automatik": "Automation",
  "Plugin-Aktionen beim Programmstart oder zu festen Zeiten ausführen, solange Breadbin offen ist. Automatische Läufe übertragen nur Neues und Geändertes, ohne Vorschau, und löschen nie. Ein verpasster Termin verfällt.":
    "Run plugin actions at program start or at set times while Breadbin is open. Automatic runs only transfer new and changed files, without a preview, and never delete. A missed time is skipped.",
  "Noch keine automatischen Läufe.": "No automatic runs yet.",
  "Neuer automatischer Lauf": "New automatic run",
  "Automatischer Lauf": "Automatic run",
  "Name": "Name",
  "Aktion": "Action",
  "Eingeschaltet": "Enabled",
  "Beim Programmstart": "At program start",
  "Zu dieser Uhrzeit": "At this time",
  "An diesen Tagen": "On these days",
  "Mo": "Mon", "Di": "Tue", "Mi": "Wed", "Do": "Thu", "Fr": "Fri", "Sa": "Sat", "So": "Sun",
  "Gerät vorher wecken (WLAN)": "Wake device first (Wi-Fi)",
  "Gerät danach ausschalten": "Power device off afterwards",
  "Gerät zum Wecken/Ausschalten": "Device to wake/power off",
  "Jetzt ausführen": "Run now",
  "Bearbeiten": "Edit",
  "Löschen": "Delete",
  "beim Start": "at start",
  "zuletzt {when}": "last {when}",
  "Automatischer Lauf „{label}“: {ok} übertragen, {failed} fehlgeschlagen, {left} offen.":
    "Automatic run “{label}”: {ok} transferred, {failed} failed, {left} left.",
  "Automatischer Lauf „{label}“ gescheitert: {error}": "Automatic run “{label}” failed: {error}",
  "nur wenn geändert": "only if changed",
  "nie": "never",
  "immer": "always",
  "vorschlagen (nicht angehakt)": "suggest (not ticked)",
  "ignorieren": "ignore",
  "Geräte und VICE fernsteuern (Bild, Joystick, Tasten, Reset, Spiele starten)": "remote-control devices and VICE (picture, joystick, keys, reset, starting games)",
  "Die Oberfläche ergänzen (eigene Spalten, Abschnitte, Karten, Knöpfe und Gestaltung)": "extend the interface (own columns, sections, cards, buttons and styling)",
});

translateDom(document.querySelector('section[data-key="plugins"]') ?? document.createElement("div"));

const FORMATS = [
  ["d64", "D64"], ["d71", "D71"], ["d81", "D81"], ["g64", "G64"], ["crt", "CRT"],
  ["prg", "PRG"], ["p00", "P00"], ["t64", "T64"], ["tap", "TAP"], ["zip", "ZIP"],
];
const CHOICE_LABELS = {
  changed: "nur wenn geändert", never: "nie", always: "immer", suggest: "vorschlagen (nicht angehakt)", ignore: "ignorieren",
};
const REASONS = {
  new: "Neu", changed: "Geändert", in_list: "Aus der Liste", device_only: "Nur auf dem Gerät",
  not_in_list: "Nicht mehr in der Liste", changed_on_device: "Auf dem Gerät verändert (bleibt)",
  empty_file: "Leere Datei (übersprungen)", excluded: "Ausgelassen", identical: "Gleich",
};
const OPS = {
  upload: "hochladen", overwrite: "ersetzen", delete: "löschen", mkdir: "Ordner anlegen",
  copy_local: "kopieren", download: "herunterladen",
};
const PERMS = {
  "library.read": "deine Bibliothek und Listen lesen",
  "devices.read": "deine Geräte sehen (ohne Passwörter)",
  "device.read": "Ordner auf Geräten lesen und Prüfsummen holen",
  "plan.device": "Änderungen auf Geräten vorschlagen (mit Vorschau)",
  "plan.local": "neue lokale Dateien vorschlagen (mit Vorschau)",
  "device.control": "Geräte und VICE fernsteuern (Bild, Joystick, Tasten, Reset, Spiele starten)",
  "ui.extend": "Die Oberfläche ergänzen (eigene Spalten, Abschnitte, Karten, Knöpfe und Gestaltung)",
};
const DAYS = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];

/** Rückfrage mit eigenem Bestätigungsknopf; liefert true bei Bestätigung. */
async function pAsk(message, title, okLabel) {
  const answer = await invoke("plugin:dialog|message", {
    message, title, kind: "warning", buttons: { OkCancelCustom: [okLabel, t("Abbrechen")] },
  });
  return confirmed(answer, okLabel);
}

/** Text eines Plugins in der Oberflächensprache. */
function pt(x) {
  if (!x) return "";
  if (typeof x === "string") return x;
  return (LANG === "de" ? x.de || x.en : x.en || x.de) || "";
}

let pluginList = { plugins: [], broken: [], user_dir: "" };
let pluginLists = [];

/** Dialog nach Bedarf anlegen (einmal je Kennung). */
function pDialog(id, wide) {
  let d = document.getElementById(id);
  if (!d) {
    d = document.createElement("dialog");
    d.id = id;
    d.className = "form-dialog" + (wide ? " wide-dialog" : "");
    document.body.appendChild(d);
  }
  return d;
}

/** Geräteliste sicher vorhanden (app.js lädt sie sonst erst beim Zeichnen der Seitenleiste). */
async function ensureDevices() {
  if (!devices.length) {
    try { devices = (await invoke("list_devices")) ?? []; } catch { /* bleibt leer */ }
  }
}

function deviceName(id) {
  return devices.find((d) => d.id === id)?.name ?? `#${id}`;
}

// ------------------------------------------------------------- Seitenleiste

async function loadPlugins() {
  try {
    pluginList = await invoke("plugins_list");
  } catch (e) {
    pluginList = { plugins: [], broken: [], user_dir: "" };
    console.error(e);
  }
  renderPlugins();
  await Promise.all([loadPluginUi(), loadPluginStyles()]);
}

function renderPlugins() {
  const ul = $("#plugins");
  if (!ul) return;
  const { plugins, broken } = pluginList;
  $("#plugins-count").textContent = plugins.length ? String(plugins.filter((p) => p.enabled).length) + "/" + plugins.length : "";
  ul.innerHTML = "";
  const dir = $("#plugins-dir");
  if (dir) dir.textContent = pluginList.user_dir;
  if (!plugins.length && !broken.length) {
    ul.innerHTML = `<li class="meta">${esc(t("Keine Plugins gefunden."))}</li>`;
  }
  for (const p of plugins) {
    const m = p.manifest;
    const li = document.createElement("li");
    const actions = m.actions.filter((a) => a.context === "global");
    li.innerHTML = `
      <div class="plugin-head"><strong>${esc(pt(m.name))}</strong>
        <span class="meta">${esc(m.version)}${p.bundled ? " · " + esc(t("mitgeliefert")) : ""}</span>
        <span class="spacer"></span>
        <button class="small toggle">${esc(t(p.enabled ? "Ausschalten" : "Einschalten"))}</button></div>
      <p class="meta plugin-desc">${esc(pt(m.description))}</p>
      <div class="plugin-actions">
        <button class="small help" title="${esc(t("Beschreibung, Rechte und Anleitung in eigenem Fenster"))}">${esc(t("Anleitung …"))}</button>
        ${p.enabled ? actions.map((a) => `<button class="small run" data-action="${esc(a.id)}">${esc(pt(a.label))}</button>`).join("") : ""}
        ${p.enabled && m.settings.length ? `<button class="small settings">${esc(t("Einstellungen …"))}</button>` : ""}
      </div>`;
    li.querySelector(".plugin-desc").title = pt(m.description);
    li.querySelector(".help").addEventListener("click", () => openPluginHelp(p));
    li.querySelector(".toggle").addEventListener("click", () => togglePlugin(p));
    li.querySelector(".settings")?.addEventListener("click", () => openPluginSettings(p));
    li.querySelectorAll(".run").forEach((b) => b.addEventListener("click", () => startAction(p, m.actions.find((a) => a.id === b.dataset.action))));
    ul.appendChild(li);
  }
  for (const b of broken) {
    const li = document.createElement("li");
    li.innerHTML = `<strong>${esc(t("Defekt"))}</strong> <span class="meta">${esc(b.dir)}</span><p class="meta">${esc(b.error)}</p>`;
    ul.appendChild(li);
  }
}

// ------------------------------------------------------------- Anleitung

/** Inline-Markdown (Text ist schon maskiert): Code, fett, kursiv, Links (nur http/https). */
function mdInline(s) {
  return s
    .replace(/`([^`]+)`/g, "<code>$1</code>")
    .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
    .replace(/(^|[^*])\*([^*\s][^*]*)\*/g, "$1<em>$2</em>")
    .replace(/\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)/g, '<a href="#" data-url="$2">$1</a>');
}

/** Kleiner, sicherer Markdown-Leser für Plugin-Anleitungen (alles wird erst maskiert). */
function mdToHtml(md) {
  const out = [];
  let para = [], code = null;
  const lists = []; // offene Listen, innen zuletzt: {tag, indent, items}
  const flushPara = () => { if (para.length) out.push(`<p>${mdInline(para.join(" "))}</p>`); para = []; };
  const closeList = () => {
    const l = lists.pop();
    const html = `<${l.tag}>${l.items.map((i) => `<li>${i}</li>`).join("")}</${l.tag}>`;
    if (lists.length) { const p = lists[lists.length - 1]; p.items[p.items.length - 1] += html; } else out.push(html);
  };
  const flushLists = () => { while (lists.length) closeList(); };
  for (const raw of md.replace(/\r\n?/g, "\n").split("\n")) {
    if (code) {
      if (/^\s*```/.test(raw)) { out.push(`<pre><code>${code.join("\n")}</code></pre>`); code = null; } else code.push(esc(raw));
      continue;
    }
    if (/^\s*```/.test(raw)) { flushPara(); flushLists(); code = []; continue; }
    const line = esc(raw);
    let m;
    if (!line.trim()) { flushPara(); continue; }
    if ((m = line.match(/^(#{1,4})\s+(.*)$/))) {
      flushPara(); flushLists();
      const n = Math.min(m[1].length + 1, 5);
      out.push(`<h${n}>${mdInline(m[2])}</h${n}>`);
      continue;
    }
    if ((m = line.match(/^(\s*)([-*+]|\d+[.)])\s+(.*)$/))) {
      flushPara();
      const indent = m[1].length, tag = /\d/.test(m[2]) ? "ol" : "ul";
      while (lists.length && indent < lists[lists.length - 1].indent) closeList();
      const top = lists[lists.length - 1];
      if (!top || indent > top.indent) lists.push({ tag, indent, items: [] });
      else if (top.tag !== tag) { closeList(); lists.push({ tag, indent, items: [] }); }
      lists[lists.length - 1].items.push(mdInline(m[3]));
      continue;
    }
    if (lists.length && /^\s{2,}\S/.test(raw)) {
      const l = lists[lists.length - 1];
      l.items[l.items.length - 1] += " " + mdInline(line.trim());
      continue;
    }
    flushLists();
    para.push(line.trim());
  }
  if (code) out.push(`<pre><code>${code.join("\n")}</code></pre>`);
  flushPara(); flushLists();
  return out.join("\n");
}

/** Beschreibung, Rechte, Angebote und Anleitung eines Plugins in eigenem Fenster. */
async function openPluginHelp(p) {
  const m = p.manifest;
  const sec = (title, body) => `<h3>${esc(t(title))}</h3>${body}`;
  const ul = (items) => `<ul>${items.map((i) => `<li>${i}</li>`).join("")}</ul>`;
  const facts = [m.version && `${esc(t("Version"))} ${esc(m.version)}`, m.author && `${esc(t("Autor"))}: ${esc(m.author)}`,
    m.license && `${esc(t("Lizenz"))}: ${esc(m.license)}`, esc(t(p.bundled ? "mitgeliefert" : "selbst installiert"))].filter(Boolean);
  let html = `<h2>${esc(pt(m.name))}</h2><p class="meta">${facts.join(" · ")}</p>`;
  if (pt(m.description)) html += `<p>${esc(pt(m.description))}</p>`;
  html += sec("Was das Plugin darf", m.permissions.length ? ul(m.permissions.map((x) => esc(t(PERMS[x] ?? x)))) : `<p class="meta">${esc(t("Keine besonderen Rechte."))}</p>`);
  const offers = [];
  const byCtx = (ctx, title) => {
    const a = m.actions.filter((x) => x.context === ctx);
    if (a.length) offers.push(`<strong>${esc(t(title))}:</strong> ${a.map((x) => esc(pt(x.label))).join(", ")}`);
  };
  byCtx("global", "Knöpfe in der Seitenleiste");
  byCtx("selection", "Rechtsklick auf Spiele");
  byCtx("list", "An Listen („Listen verwalten …“)");
  byCtx("device", "Im ⋯-Menü der Geräte");
  const ui = m.ui ?? {};
  const named = (arr, title, f) => { if (arr?.length) offers.push(`<strong>${esc(t(title))}:</strong> ${arr.map(f).join(", ")}`); };
  named(ui.columns, "Spalten in der Spieleliste", (c) => esc(pt(c.title) || pt(c.label)));
  named(ui.sections, "Abschnitte in der Detailansicht", (c) => esc(pt(c.label)));
  named(ui.cards, "Karten in der Seitenleiste", (c) => esc(pt(c.label)));
  if (ui.style) offers.push(`<strong>${esc(t("Gestaltung"))}:</strong> ${esc(t("ändert Farben und Aussehen von Breadbin"))}`);
  named(m.settings, "Einstellungen", (s) => esc(pt(s.label) || s.key));
  if (offers.length) html += sec("Was es anbietet", ul(offers));
  let guide = `<p class="meta">${esc(t("Dieses Plugin bringt keine eigene Anleitung mit."))}</p>`;
  try {
    const text = await invoke("plugin_help_text", { id: m.id });
    if (text) guide = `<div class="plugin-guide">${/\.txt$/i.test(pt(m.help)) ? `<pre class="plain">${esc(text)}</pre>` : mdToHtml(text)}</div>`;
  } catch (e) {
    guide = `<p class="meta">${esc(t("Anleitung lässt sich nicht lesen: {error}", { error: String(e) }))}</p>`;
  }
  html += sec("Anleitung", guide);
  html += `<p class="meta plugins-dir">${esc(t("Ordner"))}: ${esc(p.dir)}</p>`;
  try {
    await invoke("plugin_help_open", { id: m.id, title: `${t("Anleitung")}: ${pt(m.name)}`, html });
  } catch (e) {
    setStatus(String(e));
  }
}

async function togglePlugin(p) {
  if (!p.enabled) {
    const perms = p.manifest.permissions.map((x) => "• " + t(PERMS[x] ?? x)).join("\n");
    const ok = await pAsk(
      t("Ein Plugin läuft als eigenes Programm mit deinen Rechten. Schalte nur Plugins ein, denen du vertraust. Es darf:") + "\n\n" + perms,
      t("Plugin „{name}“ einschalten?", { name: pt(p.manifest.name) }), t("Einschalten"),
    );
    if (!ok) return;
  }
  try {
    await invoke("plugin_set_enabled", { id: p.manifest.id, on: !p.enabled });
  } catch (e) {
    setStatus(String(e));
  }
  loadPlugins();
}

// ------------------------------------------------------------- Einstellungen

/** Feld des Einstellungsformulars; liefert {el, get()}. */
function settingField(f, value) {
  const wrap = document.createElement("div");
  wrap.className = "pfield";
  const label = pt(f.label) || f.key;
  const v = value ?? f.default;
  let get;
  switch (f.type) {
    case "color": {
      wrap.innerHTML = `<label class="inline"><input type="color"> ${esc(label)}</label>`;
      const inp = wrap.querySelector("input");
      inp.value = /^#[0-9a-f]{6}$/i.test(v ?? "") ? v : "#000000";
      get = () => inp.value;
      break;
    }
    case "bool": {
      wrap.innerHTML = `<label class="inline"><input type="checkbox"> ${esc(label)}</label>`;
      const cb = wrap.querySelector("input");
      cb.checked = !!v;
      get = () => cb.checked;
      break;
    }
    case "choice": {
      wrap.innerHTML = `<label>${esc(label)} <select></select></label>`;
      const sel = wrap.querySelector("select");
      for (const c of f.choices) sel.add(new Option(pt(f.choice_labels?.[c]) || t(CHOICE_LABELS[c] ?? c), c));
      sel.value = v ?? f.choices[0];
      get = () => sel.value;
      break;
    }
    case "device": {
      wrap.innerHTML = `<label>${esc(label)} <select></select></label>`;
      const sel = wrap.querySelector("select");
      sel.add(new Option(t("– kein Gerät –"), ""));
      for (const d of devices) sel.add(new Option(`${d.name} (${d.host})`, String(d.id)));
      sel.value = v != null ? String(v) : "";
      get = () => (sel.value ? Number(sel.value) : null);
      break;
    }
    case "folder": {
      wrap.innerHTML = `<label>${esc(label)} <span class="prow"><input spellcheck="false"><button type="button" class="small">${esc(t("Wählen …"))}</button></span></label>`;
      const inp = wrap.querySelector("input");
      inp.value = v ?? "";
      wrap.querySelector("button").addEventListener("click", async () => {
        const dir = await invoke("plugin:dialog|open", { options: { directory: true, multiple: false } });
        if (dir) inp.value = dir;
      });
      get = () => inp.value.trim();
      break;
    }
    case "folder_or_list": {
      wrap.innerHTML = `<label>${esc(label)}</label>
        <span class="prow"><select class="kind"><option value="folder">${esc(t("Ordner"))}</option><option value="list">${esc(t("Liste"))}</option></select>
        <input class="path" spellcheck="false"><select class="list" hidden></select>
        <button type="button" class="small pick">${esc(t("Wählen …"))}</button></span>`;
      const kind = wrap.querySelector(".kind"), inp = wrap.querySelector(".path"), list = wrap.querySelector(".list"), pick = wrap.querySelector(".pick");
      for (const l of pluginLists) list.add(new Option(l.name, String(l.id)));
      const sync = () => { const isList = kind.value === "list"; inp.hidden = isList; pick.hidden = isList; list.hidden = !isList; };
      if (typeof v === "string" && v.startsWith("list:")) { kind.value = "list"; list.value = v.slice(5); } else { inp.value = v ?? ""; }
      kind.addEventListener("change", sync);
      sync();
      pick.addEventListener("click", async () => {
        const dir = await invoke("plugin:dialog|open", { options: { directory: true, multiple: false } });
        if (dir) inp.value = dir;
      });
      get = () => (kind.value === "list" ? (list.value ? "list:" + list.value : "") : inp.value.trim());
      break;
    }
    case "patterns": {
      wrap.innerHTML = `<label>${esc(label)} <textarea rows="3" spellcheck="false" placeholder="${esc(t("Ein Muster je Zeile, z. B. *.d64 oder Demos/*"))}"></textarea></label>`;
      const ta = wrap.querySelector("textarea");
      ta.value = (v ?? []).join("\n");
      get = () => ta.value.split("\n").map((s) => s.trim()).filter(Boolean);
      break;
    }
    case "formats": {
      wrap.innerHTML = `<label>${esc(label)}</label><div class="pformats">${FORMATS.map(([k, n]) => `<label class="inline"><input type="checkbox" value="${k}"> ${n}</label>`).join("")}</div>`;
      const set = new Set(v ?? []);
      wrap.querySelectorAll("input").forEach((cb) => { cb.checked = set.has(cb.value); });
      get = () => [...wrap.querySelectorAll("input:checked")].map((cb) => cb.value);
      break;
    }
    case "device_folders": {
      wrap.innerHTML = `<label>${esc(label)}</label><div class="pdf-rows"></div><button type="button" class="small add">${esc(t("Hinzufügen"))}</button>`;
      const rows = wrap.querySelector(".pdf-rows");
      const addRow = (r) => {
        const row = document.createElement("div");
        row.className = "prow";
        row.innerHTML = `<select></select><input spellcheck="false" placeholder="/USB0/Spiele"><button type="button" class="small">${esc(t("Entfernen"))}</button>`;
        const sel = row.querySelector("select");
        for (const d of devices) sel.add(new Option(d.name, String(d.id)));
        if (r) { sel.value = String(r.device); row.querySelector("input").value = r.path ?? ""; }
        row.querySelector("button").addEventListener("click", () => row.remove());
        rows.appendChild(row);
      };
      (v ?? []).forEach(addRow);
      wrap.querySelector(".add").addEventListener("click", () => addRow(null));
      get = () => [...rows.children].map((row) => ({ device: Number(row.querySelector("select").value), path: row.querySelector("input").value.trim() })).filter((r) => r.path);
      break;
    }
    case "group_list": {
      wrap.innerHTML = `<h4>${esc(label)}</h4><div class="pgroup"></div><button type="button" class="small add">${esc(t("Eintrag hinzufügen"))}</button>`;
      const box = wrap.querySelector(".pgroup");
      const entries = [];
      const addEntry = (val) => {
        const card = document.createElement("fieldset");
        card.className = "pcard";
        const fields = f.fields.map((sub) => {
          const x = settingField(sub, val?.[sub.key]);
          card.appendChild(x.el);
          return [sub.key, x];
        });
        const rm = document.createElement("button");
        rm.type = "button";
        rm.className = "small";
        rm.textContent = t("Entfernen");
        const entry = { card, fields };
        rm.addEventListener("click", () => { card.remove(); entries.splice(entries.indexOf(entry), 1); });
        card.appendChild(rm);
        box.appendChild(card);
        entries.push(entry);
      };
      (v ?? []).forEach(addEntry);
      wrap.querySelector(".add").addEventListener("click", () => addEntry(null));
      get = () => entries.map((e) => Object.fromEntries(e.fields.map(([k, x]) => [k, x.get()])));
      break;
    }
    default: {
      // string, device_folder
      wrap.innerHTML = `<label>${esc(label)} <input spellcheck="false" ${f.type === "device_folder" ? 'placeholder="/USB0/Spiele"' : ""}></label>`;
      const inp = wrap.querySelector("input");
      inp.value = v ?? "";
      get = () => inp.value.trim();
    }
  }
  return { el: wrap, get };
}

async function openPluginSettings(p) {
  try { pluginLists = await invoke("lists"); } catch { pluginLists = []; }
  await ensureDevices();
  const d = pDialog("plugin-settings-dialog", true);
  d.innerHTML = `<form method="dialog"><h3>${esc(pt(p.manifest.name))} – ${esc(t("Einstellungen"))}</h3><div class="pfields"></div>
    <div class="dialog-buttons"><span class="spacer"></span><button value="cancel">${esc(t("Abbrechen"))}</button><button type="button" class="primary save">${esc(t("Speichern"))}</button></div></form>`;
  const box = d.querySelector(".pfields");
  const fields = p.manifest.settings.map((f) => {
    const x = settingField(f, p.settings?.[f.key]);
    box.appendChild(x.el);
    return [f.key, x];
  });
  d.querySelector(".save").addEventListener("click", async () => {
    const settings = Object.fromEntries(fields.map(([k, x]) => [k, x.get()]));
    try {
      await invoke("plugin_save_settings", { id: p.manifest.id, settings });
      d.close();
      loadPlugins();
    } catch (e) {
      setStatus(String(e));
    }
  });
  d.showModal();
}

// ------------------------------------------------------------- Aktionen und Vorschau

/** Werte, aus denen eine Aktion mit `choose` wählen lässt (z. B. Profilnamen). */
function chooseValues(p, action) {
  const c = action.choose;
  const list = p.settings?.[c.setting] ?? [];
  return list.map((e) => e?.[c.field]).filter((x) => x !== undefined && x !== "");
}

async function startAction(p, action, extra = {}) {
  let context = { ...extra };
  if (action.choose) {
    const values = chooseValues(p, action);
    if (!values.length) {
      setStatus(t("Noch kein Profil angelegt – bitte zuerst in den Einstellungen des Plugins."));
      return;
    }
    const chosen = values.length === 1 ? values[0] : await pickValue(t("Welches Profil?"), values);
    if (chosen == null) return;
    context[action.choose.key] = chosen;
  }
  setStatus(t("{name} läuft …", { name: pt(action.label) }));
  showPluginBusy(true);
  try {
    const r = await invoke("plugin_run", { id: p.manifest.id, action: action.id, context });
    const msg = r.messages.map(pt).join(" · ");
    setStatus(msg || (r.preview || r.window ? "" : t("Nichts zu tun.")));
    if (r.table) {
      $("#info-title").textContent = pt(action.label);
      $("#info-text").textContent = [r.table.columns.map(pt).join("\t"), ...r.table.rows.map((row) => row.join("\t"))].join("\n");
      $("#info-dialog").showModal();
    }
    if (r.preview) openPreview(r.preview, msg);
  } catch (e) {
    setStatus(String(e));
  } finally {
    showPluginBusy(false);
    if (p.manifest.ui) loadPluginUi();
  }
}

function pickValue(title, values) {
  return new Promise((resolve) => {
    const d = pDialog("plugin-pick-dialog");
    d.innerHTML = `<form method="dialog"><h3>${esc(title)}</h3><label><select></select></label>
      <div class="dialog-buttons"><span class="spacer"></span><button value="cancel">${esc(t("Abbrechen"))}</button><button value="ok" class="primary">${esc(t("Starten"))}</button></div></form>`;
    const sel = d.querySelector("select");
    values.forEach((v) => sel.add(new Option(v, v)));
    d.onclose = () => resolve(d.returnValue === "ok" ? sel.value : null);
    d.showModal();
  });
}

function showPluginBusy(on) {
  const b = $("#btn-plugin-cancel");
  if (b) b.hidden = !on;
}

// Plugin-Fenster (Fernbedienung) fragen nach den gewählten Spielen (markierte, sonst das angezeigte).
listen("panel-selection-request", ({ payload: p }) => {
  const selection = marked.size ? [...marked] : selectedSha1 ? [selectedSha1] : [];
  window.__TAURI__.event.emitTo(p.reply, "panel-selection", { nonce: p.nonce, selection }).catch(() => {});
});

listen("plugin-progress", ({ payload: p }) => {
  setStatus(p.total ? `${p.text} (${p.done}/${p.total})` : p.text);
  showPluginBusy(true);
});
listen("plan-progress", ({ payload: p }) => {
  setStatus(`${p.text} (${p.done}/${p.total})`);
});

function locText(l) {
  if (!l) return "";
  if (l.local) return l.local;
  if (l.device != null) return `${deviceName(l.device)}: ${l.path}`;
  if (l.sha1) return l.sha1.slice(0, 8);
  return "";
}

async function openPreview(pv, summary) {
  await ensureDevices();
  const d = pDialog("plugin-preview-dialog", true);
  const plan = pv.plan;
  const groups = new Map();
  for (const op of plan.ops) {
    if (!groups.has(op.reason)) groups.set(op.reason, []);
    groups.get(op.reason).push(op);
  }
  d.innerHTML = `<form method="dialog"><h3>${esc(t("Vorschau"))}: ${esc(pt(plan.title))}</h3>
    <p class="meta">${esc(summary || "")}</p>
    <p class="meta pv-count"></p>
    <div class="pv-body"></div>
    <div class="dialog-buttons"><span class="spacer"></span>
      <button type="button" class="discard">${esc(t("Verwerfen"))}</button>
      <button type="button" class="primary run">${esc(t("Ausführen"))}</button></div></form>`;
  const body = d.querySelector(".pv-body");
  const boxes = [];
  for (const [reason, ops] of groups) {
    const sec = document.createElement("section");
    sec.className = "pv-group";
    sec.innerHTML = `<h4>${esc(t(REASONS[reason] ?? reason))} (${ops.length})
      <button type="button" class="small all">${esc(t("alle"))}</button><button type="button" class="small none">${esc(t("keine"))}</button></h4><ul class="pv-list"></ul>`;
    const ul = sec.querySelector("ul");
    const mine = [];
    const rowActions = (plan.row_actions ?? []).filter((ra) => ra.reasons.includes(reason));
    for (const op of ops) {
      const li = document.createElement("li");
      li.innerHTML = `<label class="inline"><input type="checkbox"> <span class="pv-op">${esc(t(OPS[op.op] ?? op.op))}</span>
        <span class="pv-path">${esc(locText(op.dst))}</span></label>
        ${rowActions.map((ra) => `<button type="button" class="small ra" data-id="${esc(ra.id)}">${esc(pt(ra.label))}</button>`).join("")}`;
      const cb = li.querySelector("input");
      cb.checked = !!op.checked;
      cb.dataset.id = op.id;
      cb.dataset.op = op.op;
      cb.addEventListener("change", count);
      li.querySelectorAll(".ra").forEach((b) => b.addEventListener("click", async () => {
        try {
          const msgs = await invoke("plugin_row_action", { preview: pv.id, action: b.dataset.id, opId: op.id });
          setStatus(msgs.map(pt).join(" · "));
          cb.checked = false;
          li.remove();
          boxes.splice(boxes.indexOf(cb), 1);
          count();
        } catch (e) {
          setStatus(String(e));
        }
      }));
      ul.appendChild(li);
      boxes.push(cb);
      mine.push(cb);
    }
    sec.querySelector(".all").addEventListener("click", () => { mine.forEach((c) => { c.checked = true; }); count(); });
    sec.querySelector(".none").addEventListener("click", () => { mine.forEach((c) => { c.checked = false; }); count(); });
    body.appendChild(sec);
  }
  if (plan.notes?.length) {
    const sec = document.createElement("section");
    sec.className = "pv-group";
    sec.innerHTML = `<h4>${esc(t("Hinweise"))} (${plan.notes.length})</h4><ul class="pv-list">${plan.notes.map((n) => `<li>${esc(t(REASONS[n.reason] ?? n.reason))}: <span class="pv-path">${esc(n.path)}</span></li>`).join("")}</ul>`;
    body.appendChild(sec);
  }
  if (pv.rejected?.length) {
    const sec = document.createElement("section");
    sec.className = "pv-group";
    sec.innerHTML = `<h4>${esc(t("Nicht übernommen"))} (${pv.rejected.length})</h4><ul class="pv-list">${pv.rejected.map((r) => `<li>${esc(r.op_id)}: ${esc(r.reason)}</li>`).join("")}</ul>`;
    body.appendChild(sec);
  }
  function count() {
    const n = boxes.filter((c) => c.checked).length;
    d.querySelector(".pv-count").textContent = t("{n} von {m} angehakt", { n, m: boxes.length });
    d.querySelector(".run").disabled = n === 0;
  }
  count();
  let done = false;
  d.querySelector(".discard").addEventListener("click", () => d.close());
  d.onclose = () => { if (!done) invoke("plan_discard", { preview: pv.id }); };
  d.querySelector(".run").addEventListener("click", async () => {
    const selected = boxes.filter((c) => c.checked);
    const dels = selected.filter((c) => c.dataset.op === "delete").length;
    if (dels >= 20) {
      const ok = await pAsk(t("{n} Dateien sollen auf dem Gerät gelöscht werden. Vorher wird jede gesichert. Wirklich?", { n: dels }), t("Vorschau"), t("Ausführen"));
      if (!ok) return;
    }
    done = true;
    d.close();
    showPluginBusy(true);
    try {
      const rep = await invoke("plan_execute", { preview: pv.id, selected: selected.map((c) => c.dataset.id) });
      setStatus(rep.cancelled ? t("Abgebrochen.") : t("Fertig: {ok} erledigt, {failed} fehlgeschlagen, {skipped} nicht angehakt.", rep));
      const failed = rep.results.filter((r) => r.error);
      if (failed.length) showErrorsButton(pt(plan.title), failed.map((r) => {
        const op = plan.ops.find((o) => o.id === r.op_id);
        return `${locText(op?.dst)}: ${r.error}`;
      }));
    } catch (e) {
      setStatus(String(e));
    } finally {
      showPluginBusy(false);
      loadPluginUi();
    }
  });
  d.showModal();
}

// ------------------------------------------------------------- Verlauf

async function openJournal() {
  const d = pDialog("plugin-journal-dialog", true);
  let runs = [];
  try { runs = await invoke("journal_runs", { limit: 200 }); } catch (e) { setStatus(String(e)); }
  await ensureDevices();
  d.innerHTML = `<form method="dialog"><h3>${esc(t("Verlauf"))}</h3>
    <p class="meta">${esc(t("Was Plugins ausgeführt haben. Überschriebene und gelöschte Dateien wurden vorher gesichert und lassen sich zurückholen."))}</p>
    <ul class="pv-list journal"></ul>
    <div class="dialog-buttons"><span class="spacer"></span><button class="primary">${esc(t("Schließen"))}</button></div></form>`;
  const ul = d.querySelector("ul");
  if (!runs.length) ul.innerHTML = `<li class="meta">${esc(t("Noch nichts ausgeführt."))}</li>`;
  for (const r of runs) {
    const li = document.createElement("li");
    const flags = [r.unattended ? t("automatisch") : "", r.restored ? t("zurückgeholt") : ""].filter(Boolean).join(", ");
    li.innerHTML = `<div><strong>${esc(pt(r.title))}</strong> <span class="meta">${esc(fmtDate(r.at))}${flags ? " · " + esc(flags) : ""}</span></div>
      <div class="meta">${esc(t("Fertig: {ok} erledigt, {failed} fehlgeschlagen, {skipped} nicht angehakt.", r))}</div>
      ${r.restored ? "" : `<button type="button" class="small restore">${esc(t("Zurückholen …"))}</button>`}`;
    li.querySelector(".restore")?.addEventListener("click", () => restoreRun(r, d));
    ul.appendChild(li);
  }
  if (!d.open) d.showModal();
}

async function restoreRun(r, journalDialog) {
  let steps = [];
  try { steps = await invoke("journal_restore_preview", { run: r.id }); } catch (e) { setStatus(String(e)); return; }
  if (!steps.length) { setStatus(t("Nichts zurückzuholen.")); return; }
  const label = { restore_backup: "Sicherung zurückschreiben", delete_new: "neue Datei entfernen", delete_local_new: "neue lokale Datei entfernen" };
  const text = steps.slice(0, 30).map((s) => `• ${t(label[s.action] ?? s.action)}: ${s.device != null ? deviceName(s.device) + ": " : ""}${s.path}`).join("\n")
    + (steps.length > 30 ? `\n… (+${steps.length - 30})` : "");
  const ok = await pAsk(text, t("Diesen Lauf zurückholen?"), t("Zurückholen"));
  if (!ok) return;
  try {
    const out = await invoke("journal_restore", { run: r.id });
    const errs = out.filter((o) => o.error);
    setStatus(t("Zurückgeholt, {n} Fehler.", { n: errs.length }));
    if (errs.length) showErrorsButton(t("Zurückholen"), errs.map((o) => `${o.step.path}: ${o.error}`));
  } catch (e) {
    setStatus(String(e));
  }
  openJournal(journalDialog);
}

// ------------------------------------------------------------- Automatik

function automaticActions() {
  const out = [];
  for (const p of pluginList.plugins) {
    for (const a of p.manifest.actions) if (a.automatic) out.push({ p, a });
  }
  return out;
}

async function openJobs() {
  const d = pDialog("plugin-jobs-dialog", true);
  let jobs = [];
  try { jobs = await invoke("jobs_list"); } catch (e) { setStatus(String(e)); }
  await ensureDevices();
  d.innerHTML = `<form method="dialog"><h3>${esc(t("Automatik"))}</h3>
    <p class="meta">${esc(t("Plugin-Aktionen beim Programmstart oder zu festen Zeiten ausführen, solange Breadbin offen ist. Automatische Läufe übertragen nur Neues und Geändertes, ohne Vorschau, und löschen nie. Ein verpasster Termin verfällt."))}</p>
    <ul class="pv-list jobs"></ul>
    <div class="dialog-buttons"><button type="button" class="new">${esc(t("Neuer automatischer Lauf"))}</button><span class="spacer"></span><button class="primary">${esc(t("Schließen"))}</button></div></form>`;
  const ul = d.querySelector("ul");
  if (!jobs.length) ul.innerHTML = `<li class="meta">${esc(t("Noch keine automatischen Läufe."))}</li>`;
  for (const j of jobs) {
    const when = [j.on_start ? t("beim Start") : "", j.time ? `${[...j.days].map((n) => t(DAYS[Number(n) - 1])).join(", ")} ${j.time}` : ""].filter(Boolean).join(" · ");
    const li = document.createElement("li");
    li.innerHTML = `<div><strong>${esc(j.label || j.action)}</strong> <span class="meta">${esc(when)}${j.enabled ? "" : " · " + esc(t("Ausschalten"))}${j.last_run ? " · " + esc(t("zuletzt {when}", { when: fmtDate(j.last_run) })) : ""}</span></div>
      <div class="plugin-actions"><button type="button" class="small now">${esc(t("Jetzt ausführen"))}</button>
      <button type="button" class="small edit">${esc(t("Bearbeiten"))}</button><button type="button" class="small del">${esc(t("Löschen"))}</button></div>`;
    li.querySelector(".now").addEventListener("click", async () => {
      setStatus(t("{name} läuft …", { name: j.label }));
      try { await invoke("job_run_now", { id: j.id }); } catch (e) { setStatus(String(e)); }
      openJobs();
    });
    li.querySelector(".edit").addEventListener("click", () => editJob(j));
    li.querySelector(".del").addEventListener("click", async () => { await invoke("job_delete", { id: j.id }); openJobs(); });
    ul.appendChild(li);
  }
  d.querySelector(".new").addEventListener("click", () => editJob(null));
  if (!d.open) d.showModal();
}

function editJob(job) {
  const acts = automaticActions().filter(({ p }) => p.enabled);
  const d = pDialog("plugin-job-edit");
  const j = job ?? { id: 0, plugin: acts[0]?.p.manifest.id ?? "", action: acts[0]?.a.id ?? "", context: {}, label: "", enabled: true, on_start: false, days: "1234567", time: "", device_id: null, wake: false, poweroff: false };
  d.innerHTML = `<form method="dialog"><h3>${esc(t(job ? "Automatischer Lauf" : "Neuer automatischer Lauf"))}</h3>
    <label>${esc(t("Aktion"))} <select class="act"></select></label>
    <label class="choose-wrap">${esc(t("Welches Profil?"))} <select class="choose"></select></label>
    <label>${esc(t("Name"))} <input class="label"></label>
    <label class="inline"><input type="checkbox" class="enabled"> ${esc(t("Eingeschaltet"))}</label>
    <label class="inline"><input type="checkbox" class="start"> ${esc(t("Beim Programmstart"))}</label>
    <label>${esc(t("Zu dieser Uhrzeit"))} <input type="time" class="time"></label>
    <label>${esc(t("An diesen Tagen"))}</label><div class="pformats days">${DAYS.map((n, i) => `<label class="inline"><input type="checkbox" value="${i + 1}"> ${esc(t(n))}</label>`).join("")}</div>
    <label>${esc(t("Gerät zum Wecken/Ausschalten"))} <select class="dev"></select></label>
    <label class="inline"><input type="checkbox" class="wake"> ${esc(t("Gerät vorher wecken (WLAN)"))}</label>
    <label class="inline"><input type="checkbox" class="off"> ${esc(t("Gerät danach ausschalten"))}</label>
    <div class="dialog-buttons"><span class="spacer"></span><button value="cancel">${esc(t("Abbrechen"))}</button><button type="button" class="primary save">${esc(t("Speichern"))}</button></div></form>`;
  const act = d.querySelector(".act"), choose = d.querySelector(".choose"), dev = d.querySelector(".dev");
  acts.forEach(({ p, a }, i) => act.add(new Option(`${pt(p.manifest.name)}: ${pt(a.label)}`, String(i))));
  const cur = acts.findIndex(({ p, a }) => p.manifest.id === j.plugin && a.id === j.action);
  act.value = String(Math.max(cur, 0));
  const fillChoose = () => {
    const sel = acts[Number(act.value)];
    choose.innerHTML = "";
    d.querySelector(".choose-wrap").hidden = !sel?.a.choose;
    if (sel?.a.choose) {
      chooseValues(sel.p, sel.a).forEach((v) => choose.add(new Option(v, v)));
      const want = j.context?.[sel.a.choose.key];
      if (want) choose.value = want;
    }
  };
  act.addEventListener("change", fillChoose);
  fillChoose();
  dev.add(new Option(t("– kein Gerät –"), ""));
  devices.forEach((x) => dev.add(new Option(x.name, String(x.id))));
  dev.value = j.device_id != null ? String(j.device_id) : "";
  d.querySelector(".label").value = j.label;
  d.querySelector(".enabled").checked = j.enabled;
  d.querySelector(".start").checked = j.on_start;
  d.querySelector(".time").value = j.time;
  d.querySelectorAll(".days input").forEach((cb) => { cb.checked = j.days.includes(cb.value); });
  d.querySelector(".wake").checked = j.wake;
  d.querySelector(".off").checked = j.poweroff;
  d.querySelector(".save").addEventListener("click", async () => {
    const sel = acts[Number(act.value)];
    if (!sel) return;
    const context = {};
    if (sel.a.choose) context[sel.a.choose.key] = choose.value;
    const out = {
      id: j.id, plugin: sel.p.manifest.id, action: sel.a.id, context,
      label: d.querySelector(".label").value.trim() || (sel.a.choose ? choose.value : pt(sel.a.label)),
      enabled: d.querySelector(".enabled").checked, on_start: d.querySelector(".start").checked,
      days: [...d.querySelectorAll(".days input:checked")].map((cb) => cb.value).join(""),
      time: d.querySelector(".time").value, device_id: dev.value ? Number(dev.value) : null,
      wake: d.querySelector(".wake").checked, poweroff: d.querySelector(".off").checked,
      last_slot: j.last_slot ?? "", last_run: j.last_run ?? null,
    };
    try {
      await invoke("job_save", { job: out });
      d.close();
      openJobs();
    } catch (e) {
      setStatus(String(e));
    }
  });
  d.showModal();
}

listen("job-finished", ({ payload: f }) => {
  loadPluginUi();
  const text = f.error
    ? t("Automatischer Lauf „{label}“ gescheitert: {error}", { label: f.label, error: f.error })
    : t("Automatischer Lauf „{label}“: {ok} übertragen, {failed} fehlgeschlagen, {left} offen.", { label: f.label, ...f.report });
  setStatus(text);
  try {
    if (f.trigger !== "manual" && "Notification" in window && Notification.permission === "granted") new Notification("Breadbin", { body: text });
  } catch { /* keine Systemmeldung möglich */ }
});

// ------------------------------------------------------------- Oberfläche (ui.extend)
// Spalten, Abschnitte, Karten und Spiel-Knöpfe eingeschalteter Plugins. Breadbin zeichnet alles selbst;
// Werte kommen aus der Bibliothek (vom Plugin gesetzt), Abschnitte fragt Breadbin beim Aufklappen ab.

let pluginUi = { columns: [], sections: [], cards: [], game_actions: [], list_actions: [], device_actions: [] };

Object.assign(EN, {
  "Erweiterungen für dieses Spiel": "Extensions for this game",
  "Spiel zeigen": "Show game",
  "Erweiterungen für die markierten Spiele": "Extensions for the marked games",
  "lädt …": "loading …",
  "Nichts zu zeigen.": "Nothing to show.",
  "Gestaltung von „{name}“ lässt sich nicht laden: {error}": "Cannot load the style of '{name}': {error}",
});

async function loadPluginUi() {
  try {
    pluginUi = await invoke("plugin_ui");
  } catch (e) {
    pluginUi = { columns: [], sections: [], cards: [], game_actions: [], list_actions: [], device_actions: [] };
    console.error(e);
  }
  renderPluginHeader();
  rerenderRowsKeepScroll();
  renderPluginCards();
  injectDevicePluginActions();
  // Offene Detailansicht neu zeichnen (neue Abschnitte/Knöpfe).
  if (selectedSha1 && !$("#details").hidden && marked.size < 2) showDetails(selectedSha1).catch(showError);
}

async function loadPluginStyles() {
  let r = { styles: [], errors: [] };
  try {
    r = await invoke("plugin_styles");
  } catch (e) {
    console.error(e);
  }
  applyPluginStyles(r.styles);
  for (const [id, error] of r.errors) {
    const p = pluginList.plugins.find((x) => x.manifest.id === id);
    setStatus(t("Gestaltung von „{name}“ lässt sich nicht laden: {error}", { name: p ? pt(p.manifest.name) : id, error }));
  }
}

function pluginById(id) {
  return pluginList.plugins.find((p) => p.manifest.id === id);
}

function renderPluginHeader() {
  const tr = $("#list thead tr");
  if (!tr) return;
  tr.querySelectorAll("th.pcol").forEach((th) => th.remove());
  for (const c of pluginUi.columns) {
    const th = document.createElement("th");
    th.className = "pcol" + (c.align === "right" ? " num" : "");
    th.textContent = pt(c.label);
    if (c.title) th.title = pt(c.title);
    // Sortierbar wie die festen Spalten; zuerst kommen die Zeilen mit Wert.
    th.dataset.sort = `p:${c.plugin}/${c.id}`;
    th.addEventListener("click", () => sortBy(th.dataset.sort));
    tr.appendChild(th);
  }
  // Nach einer Plugin-Spalte sortiert, die es nicht mehr gibt (Plugin aus): zurück zum Titel.
  if (sortState.column.startsWith("p:") && !pluginUi.columns.some((c) => `p:${c.plugin}/${c.id}` === sortState.column)) {
    sortBy("title", false);
  } else {
    showSort();
  }
}

/** Zellen der Plugin-Spalten einer Zeile: Wert der ersten Fassung, die einen hat. */
function pluginCells(r) {
  return pluginUi.columns.map((c) => {
    const sha = r.variants.find((s) => c.values[s] != null) ?? (c.values[r.sha1] != null ? r.sha1 : null);
    const v = sha ? c.values[sha] : "";
    return `<td class="pcol${c.align === "right" ? " num" : ""}" title="${esc(v)}">${esc(v)}</td>`;
  }).join("");
}

function rerenderRowsKeepScroll() {
  const wrap = $("#list-wrap");
  if (!wrap || typeof lastRows === "undefined") return;
  const top = wrap.scrollTop;
  const n = shownRows;
  $("#list tbody").innerHTML = "";
  shownRows = 0;
  renderMoreRows(Math.max(0, n - 1));
  wrap.scrollTop = top;
}

function renderPluginCards() {
  const box = $("#plugin-cards");
  if (!box) return;
  box.innerHTML = "";
  for (const c of pluginUi.cards) {
    const p = pluginById(c.plugin);
    if (!p) continue;
    const sec = document.createElement("section");
    sec.className = "side plugin-card";
    sec.dataset.plugin = c.plugin;
    sec.dataset.key = `plugin.${c.plugin}.${c.id}`;
    const n = c.games.length ? `<span class="count">${c.games.length}</span>` : "";
    sec.innerHTML = `<div class="section-head"><button class="fold" aria-expanded="true"><span class="chev">▾</span><h2>${esc(pt(c.label))}</h2>${n}</button></div>
      <div class="section-body">
        ${c.text ? `<p class="meta plugin-card-text">${esc(pt(c.text))}</p>` : ""}
        ${c.games.length ? `<ul class="plugin-card-games">${c.games.map(([sha1, title, note]) =>
          `<li><a href="#" data-sha1="${esc(sha1)}" title="${esc(t("Spiel zeigen"))}">${esc(title)}</a>${note ? ` <span class="meta">${esc(note)}</span>` : ""}</li>`).join("")}</ul>` : ""}
        ${c.actions.length ? `<div class="plugin-actions">${c.actions.map(([id, label]) =>
          `<button class="small" data-action="${esc(id)}">${esc(pt(label))}</button>`).join("")}</div>` : ""}
      </div>`;
    sec.querySelectorAll("button[data-action]").forEach((b) => b.addEventListener("click", () =>
      startAction(p, p.manifest.actions.find((a) => a.id === b.dataset.action))));
    sec.querySelectorAll("a[data-sha1]").forEach((a) => a.addEventListener("click", (ev) => {
      ev.preventDefault();
      showGameFromCard(a.dataset.sha1);
    }));
    wireFold(sec);
    box.appendChild(sec);
  }
}

/** Spiel einer Karte zeigen: in der Liste markieren, falls es dort steht, und die Details öffnen. */
function showGameFromCard(sha1) {
  const row = lastRows.find((r) => r.sha1 === sha1 || r.variants.includes(sha1));
  marked.clear();
  document.querySelectorAll("#list tr.selected").forEach((r) => r.classList.remove("selected"));
  if (row) {
    markAnchor = row.sha1;
    ensureRowShown(row.sha1);
    const tr = document.querySelector(`#list tr[data-sha1="${row.sha1}"]`);
    tr?.classList.add("selected");
    tr?.scrollIntoView({ block: "center" });
    currentGroup = row.variants;
  } else {
    currentGroup = [sha1];
  }
  showDetails(row ? row.sha1 : sha1).catch(showError);
}

function gameActionButtons(cls) {
  return pluginUi.game_actions.map(([plugin, id, label]) =>
    `<button class="small ${cls}" data-plugin="${esc(plugin)}" data-action="${esc(id)}">${esc(pt(label))}</button>`).join("");
}

// ---------------------------------------------------------------- Aktionen an Geräten und Listen

/** Knöpfe der Plugin-Aktionen mit Kontext `device` bzw. `list` (für ⋯-Menü und Listen-Dialog). */
function contextActionButtons(kind, cls = "") {
  const acts = kind === "device" ? pluginUi.device_actions : pluginUi.list_actions;
  return (acts ?? []).map(([plugin, id, label]) =>
    `<button type="button" class="plugin-act ${cls}" data-plugin="${esc(plugin)}" data-action="${esc(id)}">${esc(pt(label))}</button>`).join("");
}

/** Geräte-Aktionen der Plugins ins ⋯-Menü jeder Gerätezeile (vor „Entfernen“); auch nach `loadDevices`. */
function injectDevicePluginActions() {
  document.querySelectorAll("#devices li[data-id] .menu").forEach((menu) => {
    menu.querySelectorAll(".plugin-act").forEach((b) => b.remove());
    const html = contextActionButtons("device");
    if (!html) return;
    const before = menu.querySelector("[data-act=remove]");
    const tmp = document.createElement("div");
    tmp.innerHTML = html;
    for (const b of [...tmp.children]) menu.insertBefore(b, before);
  });
}

function runContextAction(btn, extra) {
  const p = pluginById(btn.dataset.plugin);
  const action = p?.manifest.actions.find((a) => a.id === btn.dataset.action);
  if (p && action) startAction(p, action, extra);
}

$("#devices").addEventListener("click", (ev) => {
  const btn = ev.target.closest("button.plugin-act");
  if (!btn) return;
  btn.closest("details")?.removeAttribute("open");
  runContextAction(btn, { device_id: Number(btn.closest("li").dataset.id) });
});

$("#lists-body").addEventListener("click", (ev) => {
  const btn = ev.target.closest("button.plugin-act");
  if (!btn) return;
  $("#lists-dialog").close();
  runContextAction(btn, { list_id: Number(btn.closest(".list-row").dataset.id) });
});

function runGameAction(plugin, actionId, sha1s) {
  const p = pluginById(plugin);
  const action = p?.manifest.actions.find((a) => a.id === actionId);
  if (!p || !action) return;
  startAction(p, action, { sha1s, sha1: sha1s[0] });
}

/** Block in der Detailansicht: Knöpfe der Spiel-Aktionen und aufklappbare Abschnitte. */
function pluginDetailsHtml() {
  if (!pluginUi.game_actions.length && !pluginUi.sections.length) return "";
  const open = openSections();
  return `<section class="plugin-details">
    ${pluginUi.game_actions.length ? `<h4>${esc(t("Erweiterungen für dieses Spiel"))}</h4>
      <div class="meta-actions">${gameActionButtons("pgame")}</div>` : ""}
    ${pluginUi.sections.map((s, i) => `<details class="psection" data-i="${i}" ${open.includes(s.plugin + "/" + s.id) ? "open" : ""}>
      <summary>${esc(pt(s.label))}</summary><div class="psection-body meta">${esc(t("lädt …"))}</div></details>`).join("")}
  </section>`;
}

function openSections() {
  try { return JSON.parse(localStorage.getItem("pluginSections") || "[]"); } catch { return []; }
}

function wirePluginDetails(pane, sha1s) {
  pane.querySelectorAll("button.pgame").forEach((b) =>
    b.addEventListener("click", () => runGameAction(b.dataset.plugin, b.dataset.action, sha1s)));
  pane.querySelectorAll("details.psection").forEach((d) => {
    const s = pluginUi.sections[+d.dataset.i];
    const key = s.plugin + "/" + s.id;
    let loaded = false;
    const load = async () => {
      if (loaded) return;
      loaded = true;
      const body = d.querySelector(".psection-body");
      try {
        const r = await invoke("plugin_query", { id: s.plugin, action: s.action, context: { sha1: sha1s[0], sha1s } });
        if (sha1s[0] !== selectedSha1) return;
        body.classList.remove("meta");
        body.innerHTML = sectionHtml(r);
      } catch (e) {
        body.textContent = String(e);
        loaded = false;
      }
    };
    d.addEventListener("toggle", () => {
      const list = openSections().filter((x) => x !== key);
      if (d.open) list.push(key);
      try { localStorage.setItem("pluginSections", JSON.stringify(list)); } catch { /* egal */ }
      if (d.open) load();
    });
    if (d.open) load();
  });
}

/** Texte als Absätze, Tabelle als Tabelle – nur Text, kein HTML des Plugins. */
function sectionHtml(r) {
  const msgs = r.messages.map((m) => `<p>${esc(pt(m)).replace(/\n/g, "<br>")}</p>`).join("");
  const table = r.table ? `<table class="ptable"><thead><tr>${r.table.columns.map((c) => `<th>${esc(pt(c))}</th>`).join("")}</tr></thead>
    <tbody>${r.table.rows.map((row) => `<tr>${row.map((v) => `<td>${esc(v)}</td>`).join("")}</tr>`).join("")}</tbody></table>` : "";
  return msgs || table ? msgs + table : `<p class="meta">${esc(t("Nichts zu zeigen."))}</p>`;
}

/** Knöpfe in der Sammelansicht markierter Spiele. */
function pluginMarkedHtml() {
  if (!pluginUi.game_actions.length) return "";
  return `<h4>${esc(t("Erweiterungen für die markierten Spiele"))}</h4><div class="meta-actions">${gameActionButtons("pgame")}</div>`;
}

// Rechtsklick auf eine Zeile: Spiel-Aktionen der Plugins.
function closePluginMenu() {
  document.querySelector(".plugin-menu")?.remove();
}
document.addEventListener("click", closePluginMenu);
document.addEventListener("keydown", (e) => { if (e.key === "Escape") closePluginMenu(); });
window.addEventListener("blur", closePluginMenu);
$("#list tbody")?.addEventListener("contextmenu", (ev) => {
  const tr = ev.target.closest("tr[data-sha1]");
  if (!tr || !pluginUi.game_actions.length) return;
  ev.preventDefault();
  closePluginMenu();
  const multi = marked.size > 1 && marked.has(tr.dataset.sha1);
  const rows = multi ? lastRows.filter((r) => marked.has(r.sha1)) : lastRows.filter((r) => r.sha1 === tr.dataset.sha1);
  const sha1s = rows.flatMap((r) => r.variants);
  const menu = document.createElement("div");
  menu.className = "plugin-menu";
  menu.innerHTML = gameActionButtons("pmenu");
  document.body.appendChild(menu);
  const w = menu.offsetWidth, h = menu.offsetHeight;
  menu.style.left = Math.min(ev.clientX, innerWidth - w - 4) + "px";
  menu.style.top = Math.min(ev.clientY, innerHeight - h - 4) + "px";
  menu.querySelectorAll("button").forEach((b) => b.addEventListener("click", () => {
    closePluginMenu();
    runGameAction(b.dataset.plugin, b.dataset.action, sha1s);
  }));
});

// ------------------------------------------------------------- Start

$("#btn-plugin-journal")?.addEventListener("click", openJournal);
$("#btn-plugin-jobs")?.addEventListener("click", openJobs);
$("#btn-plugin-cancel")?.addEventListener("click", () => invoke("plugin_cancel"));
try {
  if ("Notification" in window && Notification.permission === "default") Notification.requestPermission();
} catch { /* egal */ }
loadPlugins();
