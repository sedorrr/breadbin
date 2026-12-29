// Oberfläche von Breadbin (Commodore Game Library). Spricht über Tauri-Befehle mit dem Rust-Teil.
"use strict";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

// Praktisch ohne Grenze: alle Treffer kommen, angezeigt wird stückweise beim Blättern (CHUNK Zeilen).
const LIMIT = 500000;
const CHUNK = 300;
let shownRows = 0;
const $ = (sel) => document.querySelector(sel);

let selectedSha1 = null;
// Eigene Listen: früh anlegen, die Trefferliste kann vor loadLists() gezeichnet werden
let gameLists = [];
let scanning = false;
// Quelle, die gerade gescannt wird, mit dem letzten Zwischenstand (für die Quellenliste).
let scanLive = null;
let scraping = false;
let lastRows = [];
// Fassungen des Spiels, dessen Details gerade zu sehen sind (beim Zusammenfassen).
let currentGroup = [];
let lastVariants = [];
// Zeile des gezeigten Eintrags (für den Hinweis „nur Ultimate“ beim Start).
let lastDetailsRow = null;
let lastDetailsMedia = [];
// Mit Cmd/Strg- oder Shift-Klick markierte Zeilen (sha1 der Zeile); ab zwei gilt die Sammelansicht.
const marked = new Set();
let markAnchor = null;
let devices = [];

// Ergebnis einer Rückfrage mit eigenen Knöpfen: Tauri liefert den Text des gedrückten Knopfs
// (ältere Fassungen „Ok“ bzw. {Custom: Text}).
function confirmed(answer, label) {
  return answer === "Ok" || answer === label || answer?.Custom === label;
}

function esc(s) {
  return String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
}

// Herkunft eines Gemeinschaftseintrags: wann und von wem aufgenommen, zuletzt geändert.
function historyHtml(m) {
  const h = m?.history ?? [];
  if (!h.length) return "";
  const day = (d) => { const [y, mo, da] = String(d).split("-"); return LANG === "de" ? `${da}.${mo}.${y}` : `${y}-${mo}-${da}`; };
  const first = h[0], last = h[h.length - 1];
  const ed = (e) => (e.edited_by?.length ? " " + t("(bearbeitet von {by})", { by: esc(e.edited_by.join(", ")) }) : "");
  let s = " " + t("Aufgenommen am {date} von {by}", { date: day(first.date), by: esc(first.by) }) + ed(first);
  if (h.length > 1) s += t(", zuletzt geändert am {date} von {by}", { date: day(last.date), by: esc(last.by) }) + ed(last);
  return s + ".";
}

function fmtDate(secs) {
  return secs ? new Date(secs * 1000).toLocaleString(LOCALE, { dateStyle: "short", timeStyle: "short" }) : t("noch nie");
}

function fmtSize(bytes) {
  const n = (v) => v.toLocaleString(LOCALE, { maximumFractionDigits: 1 });
  if (bytes >= 1024 ** 3) return `${n(bytes / 1024 ** 3)} GB`;
  if (bytes >= 10 * 1024 ** 2) return `${n(bytes / 1024 ** 2)} MB`;
  return bytes >= 1024 ? `${Math.round(bytes / 1024)} KB` : `${bytes} B`;
}

function setStatus(text) {
  $("#status-text").textContent = text;
  $("#btn-errors").hidden = true;
}

// Fehlerliste des letzten Scans/Abrufs hinter einem Knopf in der Statusleiste.
let lastErrors = { title: "", list: [] };
function showErrorsButton(title, list) {
  lastErrors = { title, list };
  $("#btn-errors").textContent = t("{n} Fehler anzeigen", { n: list.length });
  $("#btn-errors").hidden = false;
}
$("#btn-errors").addEventListener("click", () => {
  $("#info-title").textContent = lastErrors.title;
  $("#info-text").textContent = lastErrors.list.join("\n");
  $("#info-dialog").showModal();
});

async function showError(e) {
  setStatus(t("Fehler: {e}", { e }));
  try {
    await invoke("plugin:dialog|message", { message: String(e), title: t("Fehler"), kind: "error" });
  } catch {
    alert(e);
  }
}

// ---------------------------------------------------------------- Systeme (C64, C16/Plus4 …)

// Alle Rechner, die diese Fassung kennt, und die in der Bibliothek vorkommenden. Filter und Kennzeichen erscheinen
// erst, wenn die Bibliothek mehr als ein System enthält.
let platformList = [];
let platformsInUse = [];
const platformOf = (id) => platformList.find((p) => p.id === (id || "c64")) ?? { id, name: id, models: [], screenscraper: 66 };
const isC64 = (r) => (r?.platform || "c64") === "c64";
const mixedPlatforms = () => platformsInUse.length > 1;
const platformBadge = (r) => mixedPlatforms() && !isC64(r) ? ` <span class="badge platform-badge">${esc(platformOf(r.platform).name)}</span>` : "";
const platformOptions = (sel) => platformList.map((p) => `<option value="${p.id}" ${p.id === sel ? "selected" : ""}>${esc(p.name)}</option>`).join("");

async function loadPlatforms() {
  platformList = await invoke("platforms");
  for (const sel of ["#add-platform", "#folder-platform"]) $(sel).innerHTML = platformOptions("c64");
}

// Filter „System“ nach dem Bestand; fällt er weg, gilt wieder alles.
function syncPlatforms(inUse) {
  platformsInUse = inUse ?? [];
  const sel = $("#platform-filter");
  const current = sel.value;
  sel.innerHTML = `<option value="">${t("Alle Systeme")}</option>`
    + platformList.filter((p) => platformsInUse.includes(p.id)).map((p) => `<option value="${p.id}">${esc(p.name)}</option>`).join("");
  sel.value = mixedPlatforms() && platformsInUse.includes(current) ? current : "";
  sel.hidden = !mixedPlatforms();
}
$("#platform-filter").addEventListener("change", () => runSearch().catch(showError));

// Zeile „System“ in den Details: Rechner und Modell, mit Angabe von Hand. Nur, wenn es nicht bloß C64-Spiele gibt.
function platformHtml(d) {
  const r = d.row;
  if (!mixedPlatforms() && isC64(r)) return "";
  const p = platformOf(r.platform);
  const auto = d.platform_choice ? t("Automatisch") : t("Automatisch ({was})", { was: p.name });
  const model = (id) => p.models.find(([m]) => m === id)?.[1];
  // VC20: `model_auto` ist die für dieses Spiel vorgeschlagene Speicherstufe; ohne Vorschlag entscheidet erst der Start.
  const std = model(d.model_choice ? "" : r.model) ?? model(d.model_auto) ?? (r.platform === "vc20" ? null : p.models[0]?.[1]);
  const autoModel = std ? t("Automatisch ({was})", { was: std }) : t("Automatisch");
  return `<dt>${t("System")}</dt><dd class="platform-row">
    <select data-platform title="${t("Für welchen Rechner dieses Spiel ist – gilt für alle Fassungen der Zeile")}"><option value="">${esc(auto)}</option>${platformOptions(d.platform_choice)}</select>
    ${p.models.length ? `<select data-model title="${t("Modell, das VICE für dieses Spiel nimmt")}"><option value="">${esc(autoModel)}</option>${
      p.models.map(([id, name]) => `<option value="${id}" ${id === d.model_choice ? "selected" : ""}>${esc(name)}</option>`).join("")}</select>` : ""}</dd>`;
}

async function setPlatform(sha1s, change) {
  await invoke("set_platform_choice", { sha1s, platform: null, model: null, ...change });
  await loadStats();
  await runSearch();
}

// ---------------------------------------------------------------- Quellen

// Zuletzt geladene Quellen (für die Menüs der Quellen; `sources` allein wäre das Element #sources).
let sourceList = [];
async function loadSources() {
  const sources = await invoke("list_sources");
  sourceList = sources;
  const ul = $("#sources");
  if (!sources.length) {
    ul.innerHTML = `<li class="empty">${t("Noch keine Quellen. Füge einen Ordner mit Spielen hinzu – auch ein eingebundenes Netzlaufwerk.")}</li>`;
  } else {
    // Während eines Scans sind die Knöpfe gesperrt; der Hinweis sagt beim Darüberfahren, warum.
    const locked = scanning ? `disabled title="${t("Während eines Scans gesperrt – unten in der Statusleiste lässt er sich abbrechen.")}"` : "";
    ul.innerHTML = sources.map((s) => {
      const live = scanLive?.id === s.id;
      const quickTitle = s.quick
        ? t("Ausschalten: Der nächste Scan lädt übernommene Dateien doch noch herunter und prüft sie.")
        : t("Einschalten: Dateien mit gleichem Namen und gleicher Größe wie in anderen Quellen werden übernommen statt heruntergeladen.");
      return `
      <li data-id="${s.id}" class="row ${live ? "scanning" : ""}">
        <div class="row-main" title="${esc(s.location)}">
          <div class="label">${esc(s.label)}${s.kind === "ultimate" ? `<span class="kind">${t("Gerät")}</span>` : ""}${s.quick ? `<span class="kind quiet" title="${t("Schnellscan an")}">${t("Schnell")}</span>` : ""}${s.games ? "" : `<span class="kind quiet" title="${t("Liest nur SID-Musik ein, keine Spiele")}">${t("SID")}</span>`}${(s.platform || "c64") === "c64" ? "" : `<span class="kind quiet" title="${t("System der Spiele in dieser Quelle")}">${esc(platformOf(s.platform).name)}</span>`}</div>
          <div class="meta" data-live>${live ? esc(scanLive.text)
            : s.games
              ? t("{n} Dateien · Scan: {date}", { n: nf(s.files), date: fmtDate(s.last_scan) })
                + (s.sids ? " · " + t("{n} SIDs", { n: nf(s.sid_files) }) : "")
              : t("{n} SIDs · Scan: {date}", { n: nf(s.sid_files), date: fmtDate(s.last_scan) })}</div>
        </div>
        <button data-act="scan" class="small icon" ${locked || `title="${t("Scannen")}"`} aria-label="${t("Scannen")}">↻</button>
        <details class="row-menu">
          <summary title="${t("Weitere Aktionen")}" aria-label="${t("Weitere Aktionen")}">⋯</summary>
          <div class="menu">
            <div class="meta menu-info">${esc(s.location)}</div>
            ${s.games ? `<label class="menu-select" title="${t("Für welchen Rechner die Spiele im Ordner sind; bei Bedarf je Spiel änderbar")}">${t("System")} <select data-source-platform ${locked}>${platformOptions(s.platform || "c64")}</select></label>` : ""}
            ${s.kind === "ultimate" ? `<button data-act="quick" data-quick="${s.quick ? 1 : 0}"
              ${locked || `title="${quickTitle}"`}>${s.quick ? t("Schnellscan ausschalten") : t("Schnellscan einschalten")}</button>` : ""}
            <button data-act="sids" data-on="${s.sids ? 1 : 0}" ${locked || `title="${s.sids
              ? t("SIDs dieser Quelle aus der Musik-Ansicht entfernen; die Dateien bleiben.")
              : t("SID-Dateien dieser Quelle in die Ansicht „SID-Musik“ aufnehmen (eigene Datei, wird nie eingesandt). Startet gleich einen Scan.")}"`}>${s.sids ? t("SID-Musik nicht mehr einlesen") : t("SID-Musik einlesen")}</button>
            <button data-act="games" data-on="${s.games ? 1 : 0}" ${locked || `title="${s.games
              ? t("Nur noch SID-Musik einlesen; die Spiele dieser Quelle verschwinden beim nächsten Scan aus der Bibliothek.")
              : t("Spiele dieser Quelle wieder einlesen. Startet gleich einen Scan.")}"`}>${s.games ? t("Keine Spiele einlesen (nur SID-Musik)") : t("Spiele einlesen")}</button>
            <button data-act="remove" class="danger" ${locked}>${t("Entfernen")}</button>
          </div>
        </details>
      </li>`;
    }).join("");
  }
  $("#btn-scan-all").disabled = scanning || !sources.length;
  // Umschalter „Spiele / SID-Musik“ nur, wenn eine Quelle SIDs einliest.
  $("#mode-switch").hidden = !sources.some((s) => s.sids || s.sid_files);
  if ($("#mode-switch").hidden && sidMode) setMode("games");
  $("#sources-count").textContent = sources.length ? nf(sources.length) : "";
  const filter = $("#source-filter");
  const current = filter.value;
  filter.innerHTML = `<option value="">${t("Alle Quellen")}</option>` +
    sources.map((s) => `<option value="${s.id}">${esc(s.label)}</option>`).join("");
  filter.value = sources.some((s) => String(s.id) === current) ? current : "";
  await loadStats();
}

async function loadStats() {
  const s = await invoke("stats");
  syncPlatforms(s.platforms);
  $("#stats-count").textContent = nf(s.files);
  $("#stats-count").title = t("{n} Dateien in allen Quellen", { n: nf(s.files) });
  invoke("share_count").then((n) => {
    $("#share-count").textContent = n ? nf(n) : "";
    $("#share-count").title = t("{n} selbst geschriebene Einträge, die sich teilen lassen", { n: nf(n) });
  }).catch(() => {});
  // Beschreibungsstand für die Karte oben in der Seitenleiste.
  const open = Math.max(0, s.contents - s.with_meta - s.not_found);
  $("#ss-count").textContent = open ? t("{n} offen", { n: nf(open) }) : "";
  $("#ss-count").title = t("{n} Inhalte ohne Beschreibung", { n: nf(open) });
  $("#ss-bar").style.width = s.contents ? `${((s.with_meta + s.not_found) / s.contents) * 100}%` : "0";
  $("#ss-progress-text").textContent = s.contents
    ? t("{ok} mit Beschreibung · {nf} nicht gefunden · {open} offen", { ok: nf(s.with_meta), nf: nf(s.not_found), open: nf(open) })
    : "";
  $("#stats").innerHTML = `
    <table>
      <tr><td>${t("Dateien")}</td><td>${nf(s.files)}</td></tr>
      <tr><td>${t("Verschiedene Inhalte")}</td><td>${nf(s.contents)}</td></tr>
      ${s.by_format.map(([f, n]) => `<tr><td>${esc(f)}</td><td>${nf(n)}</td></tr>`).join("")}
    </table>`;
}

// „＋“ bei den Quellen: Menü mit der Art des Ordners (Spiele, nur SID-Musik oder beides).
$("#add-menu").addEventListener("click", async (ev) => {
  const btn = ev.target.closest("button[data-add]");
  if (!btn) return;
  $("#add-menu").removeAttribute("open");
  const kind = btn.dataset.add;
  const games = kind !== "sids";
  const sids = kind !== "games";
  try {
    const title = kind === "sids" ? t("Ordner mit SID-Musik wählen") : t("Ordner mit Spielen wählen");
    const path = await invoke("plugin:dialog|open", { options: { directory: true, multiple: false, title } });
    if (!path) return;
    const id = await invoke("add_folder", { path });
    if (games) await invoke("set_source_platform", { id, platform: $("#add-platform").value });
    $("#add-platform").value = "c64";
    await setSourceKinds(id, games, sids);
    await loadSources();
    await startScan([id]);
  } catch (e) {
    showError(e);
  }
});

// Was eine (neue) Quelle einliest: Spiele (Standard an) und SID-Musik (Standard aus).
async function setSourceKinds(id, games, sids) {
  if (!games) await invoke("set_source_games", { id, on: false });
  if (sids) await invoke("set_source_sids", { id, on: true });
}

$("#sources").addEventListener("change", async (ev) => {
  const sel = ev.target.closest("select[data-source-platform]");
  if (!sel) return;
  const id = Number(sel.closest("li").dataset.id);
  try {
    await invoke("set_source_platform", { id, platform: sel.value });
  } catch (e) {
    showError(e);
  }
  await loadSources();
  await runSearch().catch(showError);
});

$("#sources").addEventListener("click", async (ev) => {
  const btn = ev.target.closest("button[data-act]");
  if (!btn) return;
  const id = Number(btn.closest("li").dataset.id);
  btn.closest("details")?.removeAttribute("open");
  try {
    if (btn.dataset.act === "scan") {
      await startScan([id]);
    } else if (btn.dataset.act === "sids") {
      const on = btn.dataset.on !== "1";
      if (!on && !sourceList.find((x) => x.id === id)?.games) return showError(t("Diese Quelle liest nur SID-Musik ein – zum Abschalten die Quelle entfernen oder zuerst „Spiele einlesen“ wählen."));
      await invoke("set_source_sids", { id, on });
      if (on) await startScan([id]);
      else await loadSources();
      if (sidMode) await runSearch();
    } else if (btn.dataset.act === "games") {
      const on = btn.dataset.on !== "1";
      const src = sourceList.find((x) => x.id === id);
      if (!on && !src?.sids) return showError(t("Ohne Spiele bliebe nichts einzulesen – zuerst „SID-Musik einlesen“ einschalten."));
      if (!on) {
        const answer = await invoke("plugin:dialog|message", {
          message: t("Spiele dieser Quelle nicht mehr einlesen? Ihre Einträge verschwinden beim nächsten Scan aus der Bibliothek (eigene Angaben zu Inhalten, die auch anderswo liegen, bleiben). Die Dateien selbst bleiben unverändert."),
          title: t("Nur SID-Musik"), kind: "warning",
          buttons: { OkCancelCustom: [t("Nur SID-Musik"), t("Abbrechen")] },
        });
        if (!confirmed(answer, t("Nur SID-Musik"))) return;
      }
      await invoke("set_source_games", { id, on });
      await startScan([id]);
    } else if (btn.dataset.act === "quick") {
      await invoke("set_source_quick", { id, quick: btn.dataset.quick !== "1" });
      await loadSources();
    } else if (btn.dataset.act === "remove") {
      const label = btn.closest("li").querySelector(".label").textContent;
      const answer = await invoke("plugin:dialog|message", {
        message: t("„{label}“ aus der Datenbank entfernen? Die Dateien selbst bleiben unverändert.", { label }),
        title: t("Quelle entfernen"), kind: "warning",
        buttons: { OkCancelCustom: [t("Entfernen"), t("Abbrechen")] },
      });
      if (!confirmed(answer, t("Entfernen"))) return;
      await invoke("remove_source", { id });
      await loadSources();
      await runSearch();
    }
  } catch (e) {
    showError(e);
  }
});

$("#btn-scan-all").addEventListener("click", () => startScan([]).catch(showError));
$("#btn-cancel").addEventListener("click", () => invoke(scraping ? "cancel_scrape" : "cancel_scan"));

// ---------------------------------------------------------------- Scan

// Ergebnisse der Quellen dieses Scanlaufs, für die Meldung am Ende.
let scanResults = [];

async function startScan(ids) {
  scanResults = [];
  await invoke("start_scan", { ids });
  scanning = true;
  $("#btn-cancel").hidden = false;
  setStatus(t("Scan startet …"));
  await loadSources();
}

listen("scan-progress", async ({ payload: ev }) => {
  const p = ev.progress;
  if (ev.error) {
    showError(`${ev.source_label}: ${ev.error}`);
    return;
  }
  if (!ev.finished) {
    const quick = p.quick ? t(", {n} übernommen", { n: nf(p.quick) }) : "";
    setStatus(t("Scanne {source}: {read} neu{quick}, {unchanged} unverändert – {current}",
      { source: ev.source_label, read: nf(p.read), quick, unchanged: nf(p.unchanged), current: p.current }));
    showScanLive(ev.source_id, t("Wird gescannt … {read} neu{quick}, {unchanged} unverändert",
      { read: nf(p.read), quick, unchanged: nf(p.unchanged) }));
    return;
  }
  scanLive = null;
  scanResults.push({ label: ev.source_label, p });
  const parts = [];
  if (p.added) parts.push(t("{n} Dateien neu", { n: nf(p.added) }));
  if (p.changed) parts.push(t("{n} geändert", { n: nf(p.changed) }));
  parts.push(t("{n} unverändert", { n: nf(p.unchanged) }));
  if (p.quick) parts.push(t("{n} per Schnellscan übernommen", { n: nf(p.quick) }));
  if (p.removed) parts.push(t("{n} fehlen", { n: nf(p.removed) }));
  if (p.errors.length) parts.push(t("{n} Fehler", { n: p.errors.length }));
  setStatus(t("{source}: {end} – {parts}",
    { source: ev.source_label, end: p.cancelled ? t("abgebrochen") : t("fertig"), parts: parts.join(", ") }));
  if (p.errors.length) showErrorsButton(t("Fehler beim Scannen von {source}", { source: ev.source_label }), p.errors);
  await loadSources();
  await runSearch();
});

listen("scan-error", ({ payload }) => showError(payload));

// Zwischenstand direkt an der Quelle zeigen, ohne die Liste neu aufzubauen.
function showScanLive(id, text) {
  scanLive = { id, text };
  const li = $(`#sources li[data-id="${id}"]`);
  if (!li) return;
  li.classList.add("scanning");
  li.querySelector("[data-live]").textContent = text;
}

listen("scan-finished", async () => {
  scanning = false;
  scanLive = null;
  $("#btn-cancel").hidden = true;
  await loadSources();
  await loadScraperSettings();
  showScanSummary(scanResults);
  scanResults = [];
  autoCommunityUpdate(); // Ordner für ein neues System: dessen Gemeinschaftsdaten gleich holen
});

// Meldung nach dem Scan: was neu dazugekommen ist und was fehlt. Beim ersten Scan einer Quelle ist alles neu –
// dann nur die Zahl, ohne Liste. Ohne Änderungen keine Meldung (die Statuszeile reicht).
function showScanSummary(results) {
  const shown = results.filter(({ p }) => p.added || p.removed || p.notes?.length);
  if (!shown.length) return;
  const list = (files, total) => {
    const lines = files.map((f) => "  " + f);
    if (total > files.length) lines.push("  " + t("… und {n} weitere", { n: nf(total - files.length) }));
    return lines.join("\n");
  };
  const blocks = shown.map(({ label, p }) => {
    const out = [label];
    if (p.first_scan) {
      out.push(t("Erster Scan: {n} Dateien aufgenommen.", { n: nf(p.added) }));
    } else if (p.added) {
      out.push(t("{n} Dateien neu:", { n: nf(p.added) }), list(p.added_files, p.added));
    }
    if (p.removed) {
      out.push(t("{n} Dateien fehlen und wurden aus der Bibliothek entfernt:", { n: nf(p.removed) }),
        list(p.removed_files, p.removed));
    }
    if (p.sids) out.push(t("Davon {n} SID-Dateien (Ansicht „SID-Musik“).", { n: nf(p.sids) }));
    (p.notes ?? []).forEach((n) => out.push(n));
    return out.join("\n");
  });
  const added = shown.reduce((a, { p }) => a + p.added, 0);
  const removed = shown.reduce((a, { p }) => a + p.removed, 0);
  $("#info-title").textContent = t("Scan: {added} neu, {removed} fehlen", { added: nf(added), removed: nf(removed) });
  $("#info-text").textContent = blocks.join("\n\n");
  $("#info-dialog").showModal();
}

// ---------------------------------------------------------------- Seitenleiste: Abschnitte und Menüs

// Abschnitte ein- und ausklappen; Zustand je Abschnitt gemerkt (auch für die Karten der Plugins).
function wireFold(sec) {
  const key = `fold.${sec.dataset.key}`;
  let stored = null;
  try { stored = localStorage.getItem(key); } catch { /* egal */ }
  if (stored !== null) sec.classList.toggle("collapsed", stored === "1");
  const btn = sec.querySelector("button.fold");
  btn.setAttribute("aria-expanded", String(!sec.classList.contains("collapsed")));
  btn.addEventListener("click", () => {
    const collapsed = sec.classList.toggle("collapsed");
    btn.setAttribute("aria-expanded", String(!collapsed));
    try { localStorage.setItem(key, collapsed ? "1" : "0"); } catch { /* egal */ }
  });
}
document.querySelectorAll("#sidebar section.side").forEach(wireFold);

// Offenes ⋯-Menü schließen, sobald woanders geklickt wird; immer nur eins offen.
document.addEventListener("click", (ev) => {
  document.querySelectorAll("details.row-menu[open]").forEach((d) => {
    if (!d.contains(ev.target)) d.removeAttribute("open");
  });
});

// ---------------------------------------------------------------- Liste

let searchTimer = null;
let searchSeq = 0;

function searchOptions() {
  const sourceId = $("#source-filter").value;
  return {
    query: $("#search").value,
    format: $("#format").value || null,
    source_id: sourceId ? Number(sourceId) : null,
    only_meta: $("#only-meta").checked,
    only_duplicates: $("#only-dupes").checked,
    only_favorites: $("#view").value === "fav",
    recent: $("#view").value === "recent",
    most_launched: $("#view").value === "most",
    platform: $("#platform-filter").value,
    kind: $("#kind-filter").value,
    requires: $("#req-filter").value,
    shareable: $("#view").value === "shareable",
    list_id: $("#view").value.startsWith("list:") ? Number($("#view").value.slice(5)) : null,
    only_damaged: $("#view").value === "damaged",
    without_meta: $("#view").value === "nometa",
    sort: sortState.column,
    desc: sortState.desc,
    limit: LIMIT,
    group: $("#group").checked,
  };
}

$("#group").checked = (() => {
  try { return localStorage.getItem("group") !== "0"; } catch { return true; }
})();
$("#group").addEventListener("change", () => {
  try { localStorage.setItem("group", $("#group").checked ? "1" : "0"); } catch { /* egal */ }
  runSearch().catch(showError);
});

$("#btn-export").addEventListener("click", async () => {
  try {
    const path = await invoke("plugin:dialog|save", {
      options: { title: t("Liste exportieren"), defaultPath: "breadbin.csv", filters: [{ name: "CSV", extensions: ["csv"] }] },
    });
    if (!path) return;
    const n = await invoke("export_csv", { options: searchOptions(), path });
    setStatus(t("{n} Einträge nach {path} exportiert.", { n: nf(n), path }));
  } catch (e) {
    showError(e);
  }
});

/** Bereich „Teilen“ in der Seitenleiste aufklappen und zeigen. */
function showSharePanel() {
  const sec = document.querySelector('section.side[data-key="share"]');
  if (sec.classList.contains("collapsed")) sec.querySelector(".fold").click();
  sec.scrollIntoView({ behavior: "smooth", block: "nearest" });
  sec.classList.add("flash");
  setTimeout(() => sec.classList.remove("flash"), 1200);
}

// Teilen: eigene Angaben als Austauschdatei speichern bzw. die eines anderen einlesen.
$("#btn-share-export").addEventListener("click", async () => {
  try {
    const n = await invoke("share_count");
    if (!n) {
      await invoke("plugin:dialog|message", {
        message: t("Es gibt noch nichts zu teilen: Geteilt werden selbst geschriebene Angaben (Ansicht „Selbst geschrieben (teilbar)“). Bei Spielen von ScreenScraper geht das mit „Eigene Fassung schreiben“."),
        title: t("Teilen"), kind: "info",
      });
      return;
    }
    const day = new Date().toISOString().slice(0, 10);
    const path = await invoke("plugin:dialog|save", {
      options: { title: t("Austauschdatei speichern"), defaultPath: `breadbin-teilen-${day}.zip`, filters: [{ name: t("Breadbin-Austauschdatei"), extensions: ["zip"] }] },
    });
    if (!path) return;
    setStatus(t("Austauschdatei wird geschrieben …"));
    const count = await invoke("export_share", { path });
    setStatus(t("{n} Spiele in {path} gespeichert.", { n: nf(count), path }));
  } catch (e) {
    showError(e);
  }
});

// Ergebnis eines Einlesens als Meldung (Austauschdatei oder Gemeinschaftsdaten).
async function reportImport(r, title) {
  const lines = [
    t("{n} von {total} Spielen übernommen, davon {lib} in deiner Sammlung.", { n: nf(r.imported), total: nf(r.games), lib: nf(r.in_library) }),
  ];
  if (r.filled) lines.push(t("{n} eigene Einträge: leere Felder aus den Gemeinschaftsdaten ergänzt.", { n: nf(r.filled) }));
  if (r.kept) lines.push(t("{n} übergangen: Dafür gibt es schon eigene Angaben (oder von ScreenScraper, wenn es die bevorzugte Quelle ist).", { n: nf(r.kept) }));
  if (r.errors.length) lines.push(t("{n} fehlerhaft:", { n: nf(r.errors.length) }), ...r.errors.slice(0, 10));
  if (r.notes?.length) lines.push("", ...r.notes);
  setStatus(lines[0]);
  await invoke("plugin:dialog|message", { message: lines.join("\n"), title, kind: r.errors.length ? "warning" : "info" });
  await loadStats();
  await runSearch();
}

// Zwischenstand beim Laden der Gemeinschaftsdaten (Knopf oder selbsttätig beim Start).
let communityBusy = false;
function communityProgress(show) {
  communityBusy = show;
  const bar = $("#status-progress");
  // Erst mit dem ersten Zwischenstand zeigen (beim Start ist meist nichts zu tun).
  if (!show) {
    bar.hidden = true;
    bar.classList.remove("unknown");
  }
}
const mb = (n) => (n / 1048576).toLocaleString(LOCALE, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
listen("community-progress", ({ payload: p }) => {
  if (!communityBusy) return;
  const bar = $("#status-progress");
  bar.hidden = false;
  const known = p.total != null && p.total > 0;
  bar.classList.toggle("unknown", !known);
  bar.querySelector(".bar").style.width = known ? `${Math.min(100, (p.done / p.total) * 100)}%` : "";
  if (p.phase === "download") {
    setStatus(known
      ? t("Gemeinschaftsdaten werden geladen … {done} von {total} MB", { done: mb(p.done), total: mb(p.total) })
      : t("Gemeinschaftsdaten werden geladen … {done} MB", { done: mb(p.done) }));
  } else {
    setStatus(t("Gemeinschaftsdaten werden eingelesen … {done} von {total} Spielen", { done: nf(p.done), total: nf(p.total) }));
  }
});

$("#btn-community-update").addEventListener("click", async () => {
  const btn = $("#btn-community-update");
  btn.disabled = true;
  communityProgress(true);
  try {
    setStatus(t("Gemeinschaftsdaten werden geladen …"));
    const r = await invoke("community_update");
    communityProgress(false);
    await reportImport(r, t("Gemeinschaftsdaten aktualisiert"));
  } catch (e) {
    communityProgress(false);
    showError(e);
  } finally {
    communityProgress(false);
    btn.disabled = false;
  }
});

$("#btn-community-submit").addEventListener("click", async () => {
  try {
    const n = await invoke("share_count");
    if (!n) {
      await invoke("plugin:dialog|message", {
        message: t("Es gibt noch nichts zu teilen: Geteilt werden selbst geschriebene Angaben (Ansicht „Selbst geschrieben (teilbar)“). Bei Spielen von ScreenScraper geht das mit „Eigene Fassung schreiben“."),
        title: t("Teilen"), kind: "info",
      });
      return;
    }
    submitCounts = { all: n, pending: await invoke("submit_pending_count") };
    $("#submit-all").checked = false;
    showSubmitInfo();
    await showSubmitGaps();
    $("#submit-result").textContent = "";
    $("#submit-send").hidden = false;
    $("#submit-send").disabled = !submitCounts.pending;
    $("#submit-close").textContent = t("Abbrechen");
    $("#submit-dialog").showModal();
    invoke("submission_status", { force: false }).then(showSubmitHistory).catch((e) => console.warn("Stand der Einsendungen:", e));
  } catch (e) {
    showError(e);
  }
});
// Eingesandt wird nur, was noch nicht (oder in anderer Fassung) eingesandt wurde – außer mit dem Haken.
let submitCounts = { all: 0, pending: 0 };
function showSubmitInfo() {
  const all = $("#submit-all").checked;
  const n = all ? submitCounts.all : submitCounts.pending;
  $("#submit-info").textContent = n
    ? (all ? t("Alle {n} Spiele mit selbst geschriebenen Angaben werden eingesandt.", { n: nf(n) })
      : t("{n} neue oder geänderte Spiele werden eingesandt (von {all} mit selbst geschriebenen Angaben).", { n: nf(n), all: nf(submitCounts.all) }))
    : t("Nichts Neues: Alle {all} Spiele mit selbst geschriebenen Angaben sind schon in dieser Fassung eingesandt.", { all: nf(submitCounts.all) });
  $("#submit-send").disabled = !n;
}
// Prüfung vor dem Einsenden: nur Hinweise, Einsenden bleibt immer möglich.
let submitGapSkip = [];
async function showSubmitGaps() {
  const box = $("#submit-gaps");
  const r = await invoke("submission_gaps", { all: $("#submit-all").checked });
  const gaps = r.no_text + r.no_image + r.kind_hints;
  submitGapSkip = r.entries.filter((e) => e.no_text || e.no_image).map((e) => e.sha1);
  box.hidden = !r.total || !gaps;
  $("#submit-skip").hidden = box.hidden || !submitGapSkip.length;
  $("#submit-skip").disabled = submitGapSkip.length >= r.total;
  $("#submit-send").textContent = box.hidden ? t("Einsenden") : t("Trotzdem senden");
  if (box.hidden) { box.innerHTML = ""; return; }
  const kinds = Object.entries(r.kinds).sort((a, b) => b[1] - a[1])
    .map(([k, n]) => t("{n} als {art}", { n: nf(n), art: kindName(k) })).join(", ");
  const sums = [
    r.no_text && t("{n} ohne Beschreibung", { n: nf(r.no_text) }),
    r.no_image && t("{n} ohne Bild", { n: nf(r.no_image) }),
    r.kind_hints && t("{n} vielleicht mit falscher Art", { n: nf(r.kind_hints) }),
  ].filter(Boolean).join(" · ");
  const item = (e) => {
    const why = [
      e.no_text && t("ohne Beschreibung"),
      e.no_image && t("ohne Bild"),
      e.kind_hint && t("als Spiel eingetragen – {art}?", { art: kindName(e.kind_hint) }),
    ].filter(Boolean).join(", ");
    return `<li><a href="#" data-sha1="${esc(e.sha1)}">${esc(e.title)}</a> <span class="meta">${esc(e.file)} – ${esc(why)}</span></li>`;
  };
  const max = 200;
  box.innerHTML = `<p><strong>${t("Bitte prüfen:")}</strong> ${esc(sums)}</p>
    <p class="meta">${t("Arten: {liste}.", { liste: esc(kinds) })} ${t("Ein Klick auf einen Titel öffnet ihn zum Bearbeiten. Einsenden geht trotzdem.")}</p>
    <ul class="gap-list">${r.entries.slice(0, max).map(item).join("")}</ul>
    ${r.entries.length > max ? `<p class="meta">${t("… und {n} weitere.", { n: nf(r.entries.length - max) })}</p>` : ""}`;
}
$("#submit-gaps").addEventListener("click", (ev) => {
  const a = ev.target.closest("a[data-sha1]");
  if (!a) return;
  ev.preventDefault();
  $("#submit-dialog").close();
  ensureRowShown(a.dataset.sha1);
  showDetails(a.dataset.sha1).catch(showError);
});
$("#submit-all").addEventListener("change", () => { showSubmitInfo(); showSubmitGaps().catch(showError); });
$("#submit-close").addEventListener("click", () => $("#submit-dialog").close());
$("#submit-skip").addEventListener("click", () => sendSubmission(submitGapSkip));
$("#submit-form").addEventListener("submit", (ev) => {
  ev.preventDefault();
  sendSubmission([]);
});
async function sendSubmission(skip) {
  const out = $("#submit-result");
  $("#submit-send").disabled = true;
  $("#submit-skip").disabled = true;
  out.textContent = t("Wird eingesandt …");
  try {
    const r = await invoke("community_submit", { name: $("#submit-name").value, hinweis: $("#submit-hinweis").value, all: $("#submit-all").checked, skip });
    if (r.ok) {
      out.textContent = r.teile > 1
        ? t("Eingegangen in {k} Beiträgen (Nr. {ids}, zusammen {n} Spiele). Danke! Nach der Prüfung erscheinen sie in den Gemeinschaftsdaten.", { k: r.teile, ids: r.ids.join(", "), n: nf(r.spiele) })
        : t("Eingegangen (Nr. {id}, {n} Spiele). Danke! Nach der Prüfung erscheint er in den Gemeinschaftsdaten.", { id: r.id, n: nf(r.spiele) });
      // Fertig: nur noch bestätigen.
      $("#submit-send").hidden = true;
      $("#submit-skip").hidden = true;
      $("#submit-gaps").hidden = true;
      $("#submit-close").textContent = t("OK");
    } else {
      out.textContent = [r.fehler || t("Abgelehnt."), ...r.probleme.slice(0, 10)].join("\n");
      $("#submit-send").disabled = false;
      $("#submit-skip").disabled = false;
    }
  } catch (e) {
    out.textContent = String(e);
    $("#submit-send").disabled = false;
    $("#submit-skip").disabled = false;
  }
}

// Rückmeldung zu eingesandten Beiträgen (Stand und Nachricht der Prüfenden, status.php auf dem Annahme-Server).
function submissionLine(s) {
  const when = new Date(s.sent_at * 1000).toLocaleDateString(LOCALE);
  let st;
  switch (s.status) {
    case "angenommen":
      st = s.accepted != null && s.accepted < s.games
        ? t("angenommen: {a} von {n} Spielen übernommen", { a: nf(s.accepted), n: nf(s.games) })
        : t("angenommen");
      st += " – " + (s.in_db ? t("in den Gemeinschaftsdaten") : t("kommt mit dem nächsten Stand der Gemeinschaftsdaten"));
      break;
    case "abgelehnt": st = t("abgelehnt"); break;
    case "unbekannt": st = t("auf dem Server nicht gefunden"); break;
    default: st = t("wartet auf Prüfung");
  }
  return s.games === 1
    ? t("Nr. {id} vom {date} (1 Spiel): {stand}", { id: s.id, date: when, stand: st })
    : t("Nr. {id} vom {date} ({n} Spiele): {stand}", { id: s.id, date: when, n: nf(s.games), stand: st });
}
function showSubmitHistory(list) {
  const box = $("#submit-history");
  box.hidden = !list.length;
  if (!list.length) return;
  const offen = list.filter((s) => s.status === "neu").length;
  $("#submit-history-sum").textContent = offen ? t("({n} warten auf Prüfung)", { n: nf(offen) }) : `(${nf(list.length)})`;
  $("#submit-history-list").innerHTML = list.slice(0, 50).map((s) =>
    `<li class="${esc(s.status)}">${esc(submissionLine(s))}${s.message ? `<span class="msg">${t("Nachricht der Prüfenden:")} ${esc(s.message)}</span>` : ""}</li>`).join("");
}
$("#submit-history-check").addEventListener("click", async (ev) => {
  const btn = ev.currentTarget;
  btn.disabled = true;
  try {
    showSubmitHistory(await invoke("submission_status", { force: true }));
    await invoke("submissions_seen");
  } catch (e) {
    showError(e);
  } finally {
    btn.disabled = false;
  }
});
// Beim Start: neue Entscheidungen einmal melden.
async function checkSubmissionDecisions() {
  const list = await invoke("submission_status", { force: false });
  const neu = list.filter((s) => !s.seen && (s.status === "angenommen" || s.status === "abgelehnt"));
  if (!neu.length) return;
  const text = neu.map((s) => submissionLine(s) + (s.message ? "\n" + t("Nachricht der Prüfenden:") + " " + s.message : "")).join("\n\n");
  await invoke("plugin:dialog|message", { message: text, title: t("Rückmeldung zu deinen Einsendungen"), kind: "info" });
  await invoke("submissions_seen");
}

// Übersichtsseite (Statistik und Suche) liegt neben der Austauschdatei: Adresse ohne Dateinamen.
function communityWebUrl() {
  const u = scraperSettings?.community_url || "";
  return /^https?:\/\/.+\.zip$/i.test(u) && !/github\.com/i.test(u) ? u.replace(/[^/]+$/, "") : "";
}
$("#community-web").addEventListener("click", (ev) => {
  ev.preventDefault();
  const url = communityWebUrl();
  if (url) invoke("plugin:opener|open_url", { url }).catch(showError);
});

$("#btn-community-contribute").addEventListener("click", async () => {
  try {
    if (!(await invoke("share_count"))) {
      await invoke("plugin:dialog|message", {
        message: t("Es gibt noch nichts zu teilen: Geteilt werden selbst geschriebene Angaben (Ansicht „Selbst geschrieben (teilbar)“). Bei Spielen von ScreenScraper geht das mit „Eigene Fassung schreiben“."),
        title: t("Teilen"), kind: "info",
      });
      return;
    }
    const dir = await invoke("plugin:dialog|open", { options: { directory: true, multiple: false, title: t("Ordner für den Beitrag wählen (z. B. Arbeitskopie des Forks)") } });
    if (!dir) return;
    const n = await invoke("community_contribute", { dir });
    setStatus(t("{n} Spiele für den Beitrag nach {path} geschrieben.", { n: nf(n), path: dir }));
    await invoke("plugin:dialog|message", {
      message: t("{n} Spiele liegen jetzt in {path} (Ordner games/ und images/).\n\nNächste Schritte: Liegt der Ordner in deinem Fork der Gemeinschaftsdatenbank, die Änderungen committen und einen Pull Request stellen. Die Prüfung läuft dort automatisch.", { n: nf(n), path: dir }),
      title: t("Beitrag vorbereitet"), kind: "info",
    });
  } catch (e) {
    showError(e);
  }
});

$("#btn-share-import").addEventListener("click", async () => {
  try {
    const path = await invoke("plugin:dialog|open", {
      options: { title: t("Austauschdatei einlesen"), multiple: false, filters: [{ name: t("Breadbin-Austauschdatei"), extensions: ["zip"] }] },
    });
    if (!path) return;
    setStatus(t("Austauschdatei wird eingelesen …"));
    const r = await invoke("import_share", { path });
    await reportImport(r, t("Austauschdatei eingelesen"));
  } catch (e) {
    showError(e);
  }
});

async function runSearch() {
  if (sidMode) return runSidSearch();
  const seq = ++searchSeq;
  const options = searchOptions();
  const rows = await invoke("search", { options });
  // Eine neuere Suche läuft schon (abgebrochene liefern null).
  if (rows == null || seq !== searchSeq) return;
  lastRows = rows;
  for (const sha1 of [...marked]) if (!rows.some((r) => r.sha1 === sha1)) marked.delete(sha1);
  const multi = marked.size > 1;

  $("#count").textContent = rows.length >= LIMIT
    ? t("mehr als {n} Treffer – Suche verfeinern", { n: nf(LIMIT) })
    : t("{n} Treffer", { n: nf(rows.length) });
  $("#list tbody").innerHTML = "";
  shownRows = 0;
  renderMoreRows();

  const empty = $("#empty");
  const hasSources = $("#sources li[data-id]") !== null;
  empty.hidden = rows.length > 0;
  empty.textContent = hasSources ? t("Keine Treffer.") : t("Füge links einen Ordner hinzu, um deine Spiele zu erfassen.");
}


// Eine Zeile der Liste.
function rowHtml(r, multi) {
  return `
    <tr data-sha1="${r.sha1}" class="${(multi ? marked.has(r.sha1) : r.variants.includes(selectedSha1)) ? "selected" : ""}">
      <td class="star ${r.favorite ? "on" : ""}" data-star title="${t("Favorit")}">${r.favorite ? "★" : "☆"}</td>
      <td title="${esc(r.title)}">${esc(r.title)}${platformBadge(r)}${r.kind ? ` <span class="badge kind-badge">${esc(kindName(r.kind))}</span>` : ""}${reqBadge(r.requires)}${r.meta_status === "ok" ? `<span class="dot" title="${t("Beschreibung vorhanden")}"></span>` : ""}${r.done ? `<span class="done-mark" title="${t("Durchgespielt")}">✓</span>` : ""}${r.rating ? `<span class="rating-mark" title="${t("Eigene Bewertung: {n} von 5", { n: r.rating })}">${"★".repeat(r.rating)}</span>` : ""}${r.disks ? `<span class="disks" title="${t("Diskettenreihe: {n} Disks bzw. Seiten", { n: r.disks })}">💾${r.disks}</span>` : ""}</td>
      <td>${esc(r.year)}</td>
      <td title="${esc(r.publisher)}">${esc(r.publisher)}</td>
      <td title="${esc(tGenres(r.genres))}">${esc(tGenres(r.genres))}</td>
      <td title="${r.variants.length > 1 ? t("{n} Fassungen", { n: r.variants.length }) : ""}">${r.formats.split(", ").map((f) => `<span class="badge">${esc(f)}</span>`).join(" ")}${r.variants.length > 1 ? `<span class="variants">×${r.variants.length}</span>` : ""}</td>
      <td title="${esc(tDetail(r.detail))}">${esc(r.image_name || tDetail(r.detail))}</td>
      <td class="num">${r.locations}</td>${typeof pluginCells === "function" ? pluginCells(r) : ""}
    </tr>`;
}

// Nächste Zeilen anhängen (beim Blättern, oder bis `upto` sichtbar ist).
function renderMoreRows(upto = 0) {
  const end = Math.min(lastRows.length, Math.max(shownRows + CHUNK, upto + 1));
  if (end <= shownRows) return;
  const multi = marked.size > 1;
  $("#list tbody").insertAdjacentHTML("beforeend", lastRows.slice(shownRows, end).map((r) => rowHtml(r, multi)).join(""));
  shownRows = end;
}

// Sorgt dafür, dass die Zeile zu `sha1` (auch eine Fassung davon) schon angezeigt wird.
function ensureRowShown(sha1) {
  const i = lastRows.findIndex((r) => r.sha1 === sha1 || r.variants.includes(sha1));
  if (i >= shownRows) renderMoreRows(i);
}

$("#list-wrap").addEventListener("scroll", (ev) => {
  const el = ev.currentTarget;
  if (el.scrollTop + el.clientHeight > el.scrollHeight - 800) renderMoreRows();
});

// Suchen beim Tippen (Standard) oder erst mit Enter (Einstellung, je Rechner gespeichert).
function searchOnEnter() {
  try { return localStorage.getItem("searchMode") === "enter"; } catch { return false; }
}
$("#search").addEventListener("input", (ev) => {
  clearTimeout(searchTimer);
  // Mit Enter: nur das Leeren des Felds (z. B. über das ×) sucht gleich.
  if (searchOnEnter() && ev.target.value !== "") return;
  searchTimer = setTimeout(() => runSearch().catch(showError), 200);
});
$("#search").addEventListener("keydown", (ev) => {
  if (ev.key !== "Enter" || ev.isComposing) return;
  clearTimeout(searchTimer);
  runSearch().catch(showError);
});
$("#format").addEventListener("change", () => runSearch().catch(showError));
["#source-filter", "#only-meta", "#only-dupes"].forEach((sel) =>
  $(sel).addEventListener("change", () => runSearch().catch(showError)));
// Art: Standard „Spiele“; die Wahl bleibt beim nächsten Start erhalten.
try { const k = localStorage.getItem("kindFilter"); if (k != null) $("#kind-filter").value = k; } catch { /* egal */ }
if ($("#kind-filter").selectedIndex < 0) $("#kind-filter").value = "game";
$("#kind-filter").addEventListener("change", (ev) => {
  try { localStorage.setItem("kindFilter", ev.target.value); } catch { /* egal */ }
  runSearch().catch(showError);
});
// Zusatzhardware: Wahl bleibt ebenfalls erhalten.
try { const k = localStorage.getItem("reqFilter"); if (k != null) $("#req-filter").value = k; } catch { /* egal */ }
if ($("#req-filter").selectedIndex < 0) $("#req-filter").value = "";
$("#req-filter").addEventListener("change", (ev) => {
  try { localStorage.setItem("reqFilter", ev.target.value); } catch { /* egal */ }
  runSearch().catch(showError);
});
// Ansicht; der letzte Eintrag „Listen verwalten …“ öffnet den Dialog und lässt die Ansicht, wie sie war.
let viewBefore = "";
$("#view").addEventListener("change", (ev) => {
  if (ev.target.value === "manage-lists") {
    ev.target.value = viewBefore;
    openListsDialog().catch(showError);
    return;
  }
  viewBefore = ev.target.value;
  runSearch().catch(showError);
});

// Sortierung per Klick auf die Spaltenköpfe; zweiter Klick dreht die Richtung um.
const sortState = (() => {
  try { return JSON.parse(localStorage.getItem("sort")) ?? { column: "title", desc: false }; }
  catch { return { column: "title", desc: false }; }
})();

function showSort() {
  document.querySelectorAll("#list th[data-sort]").forEach((th) => {
    th.classList.toggle("sorted", th.dataset.sort === sortState.column);
    th.classList.toggle("desc", th.dataset.sort === sortState.column && sortState.desc);
  });
}

function sortBy(column, desc) {
  if (desc === undefined && sortState.column === column) {
    sortState.desc = !sortState.desc;
  } else {
    sortState.column = column;
    sortState.desc = desc ?? column === "locations"; // Orte: die häufigsten zuerst
  }
  try { localStorage.setItem("sort", JSON.stringify(sortState)); } catch { /* egal */ }
  showSort();
  runSearch().catch(showError);
}

document.querySelectorAll("#list th[data-sort]").forEach((th) => th.addEventListener("click", () => sortBy(th.dataset.sort)));
showSort();

async function toggleFavorite(sha1) {
  const on = await invoke("toggle_favorite", { sha1 });
  const row = lastRows.find((r) => r.sha1 === sha1);
  if (row) row.favorite = on;
  document.querySelectorAll(`tr[data-sha1="${sha1}"] td[data-star], #details .star-btn[data-sha1="${sha1}"]`).forEach((el) => {
    el.classList.toggle("on", on);
    el.textContent = on ? "★" : "☆";
  });
  if ($("#view").value === "fav") runSearch().catch(showError);
}

$("#list tbody").addEventListener("click", (ev) => {
  const tr = ev.target.closest("tr[data-sha1]");
  if (!tr) return;
  if (ev.target.closest("td[data-star]")) {
    toggleFavorite(tr.dataset.sha1).catch(showError);
    return;
  }
  const sha1 = tr.dataset.sha1;
  if (ev.metaKey || ev.ctrlKey || (ev.shiftKey && markAnchor)) {
    // Bisher einzeln gewählte Zeile zählt als erste Markierung.
    const cur = $("#list tr.selected");
    if (!marked.size && cur) marked.add(cur.dataset.sha1);
    if (ev.shiftKey && markAnchor) {
      window.getSelection()?.removeAllRanges();
      const idx = (x) => lastRows.findIndex((r) => r.sha1 === x);
      const [a, b] = [idx(markAnchor), idx(sha1)].sort((x, y) => x - y);
      if (a >= 0) lastRows.slice(a, b + 1).forEach((r) => marked.add(r.sha1));
    } else if (marked.has(sha1)) {
      marked.delete(sha1);
    } else {
      marked.add(sha1);
    }
    markAnchor = sha1;
    document.querySelectorAll("#list tbody tr").forEach((r) => r.classList.toggle("selected", marked.has(r.dataset.sha1)));
    if (marked.size > 1) {
      showMarked();
      return;
    }
    const only = [...marked][0];
    marked.clear();
    if (only) showDetails(only).catch(showError);
    return;
  }
  marked.clear();
  markAnchor = sha1;
  document.querySelectorAll("#list tr.selected").forEach((r) => r.classList.remove("selected"));
  tr.classList.add("selected");
  currentGroup = lastRows.find((r) => r.sha1 === sha1)?.variants ?? [sha1];
  showDetails(sha1).catch(showError);
});

// Zufallsspiel: eine Zeile der aktuellen Treffer wählen, markieren, in den sichtbaren Bereich holen und zeigen.
function randomGame() {
  if (!lastRows.length) return;
  const pick = lastRows.length === 1 ? lastRows[0]
    : (() => { let r; do { r = lastRows[Math.floor(Math.random() * lastRows.length)]; } while (r.variants.includes(selectedSha1)); return r; })();
  marked.clear();
  markAnchor = pick.sha1;
  document.querySelectorAll("#list tr.selected").forEach((r) => r.classList.remove("selected"));
  ensureRowShown(pick.sha1);
  const tr = document.querySelector(`#list tr[data-sha1="${pick.sha1}"]`);
  tr?.classList.add("selected");
  tr?.scrollIntoView({ block: "center" });
  currentGroup = pick.variants;
  showDetails(pick.sha1).catch(showError);
}
$("#btn-random").addEventListener("click", randomGame);
document.addEventListener("keydown", (ev) => {
  if (ev.key !== "z" && ev.key !== "Z") return;
  if (ev.metaKey || ev.ctrlKey || ev.altKey || ev.target.closest("input, textarea, select, [contenteditable]") || document.querySelector("dialog[open]")) return;
  randomGame();
});

// Sammelansicht für mehrere markierte Zeilen.
function showMarked() {
  const rows = lastRows.filter((r) => marked.has(r.sha1));
  const sha1s = rows.flatMap((r) => r.variants);
  const withMeta = rows.filter((r) => r.meta_status === "ok").flatMap((r) => r.variants);
  const open = rows.filter((r) => r.meta_status !== "ok").flatMap((r) => r.variants);
  const pane = $("#details");
  pane.hidden = false;
  pane.innerHTML = `
    <h3>${t("{n} Einträge markiert", { n: rows.length })}</h3>
    <div class="sub">${sha1s.length > rows.length ? t("{n} Fassungen insgesamt", { n: sha1s.length }) : "&nbsp;"}</div>
    <div class="meta-actions marked-actions">
      <button class="primary" data-act="pick-all">${t("Gemeinsam einem Spiel zuordnen")}</button>
      <button data-act="own-all">${t("Angaben selbst eintragen")}</button>
      ${open.length ? `<button data-act="lookup-all">${t("Bei ScreenScraper nachschlagen ({n} ohne Beschreibung)", { n: open.length })}</button>` : ""}
      ${withMeta.length ? `<button data-act="reject-all">${t("Falsches Spiel ({n})", { n: withMeta.length })}</button>` : ""}
      ${withMeta.length ? `<button data-act="clear-all" class="danger">${t("Angaben löschen ({n})", { n: withMeta.length })}</button>` : ""}
      <button class="link" data-act="unmark">${t("Markierung aufheben")}</button>
    </div>
    <div class="meta-actions marked-actions">
      <select data-act="list-pick">${gameLists.map((l) => `<option value="${l.id}">${esc(l.name)}</option>`).join("")}<option value="new">${t("Neue Liste …")}</option></select>
      <input data-act="list-new" placeholder="${t("Name der neuen Liste")}" ${gameLists.length ? "hidden" : ""}>
      <button data-act="list-add">${t("In Liste aufnehmen")}</button>
      ${$("#view").value.startsWith("list:") ? `<button data-act="list-remove">${t("Aus dieser Liste entfernen")}</button>` : ""}
      ${devices.length ? `<button data-act="copy-device">${t("Auf Gerät kopieren …")}</button>` : ""}
    </div>
    ${platformsInUse.some((p) => p !== "c64") ? `<div class="meta-actions marked-actions">
      <select data-act="platform-all" title="${t("Für welchen Rechner die markierten Spiele sind")}"><option value="-" selected>${t("System ändern …")}</option><option value="">${t("Automatisch")}</option>${platformOptions(null)}</select></div>` : ""}
    ${typeof pluginMarkedHtml === "function" ? pluginMarkedHtml() : ""}
    <p class="meta">${t("Cmd- bzw. Strg-Klick markiert einzelne Zeilen, Shift-Klick einen Bereich.")}</p>
    <ul class="marked-list">${rows.map((r) => `<li>${esc(r.title)} <span class="meta">${esc(r.formats)}${r.variants.length > 1 ? ` ×${r.variants.length}` : ""}</span></li>`).join("")}</ul>`;
  pane.querySelector("[data-act=own-all]").addEventListener("click", () =>
    openOwnEditor(sha1s, null, (rows.find((r) => r.meta_status === "ok") ?? rows[0]).title));
  pane.querySelector("[data-act=pick-all]").addEventListener("click", () =>
    openGamePicker(rows.find((r) => r.meta_status === "ok") ?? rows[0], sha1s, true));
  pane.querySelector("[data-act=lookup-all]")?.addEventListener("click", () =>
    startScrape({ sha1s: open, retryNotfound: true }).catch(showError));
  pane.querySelector("[data-act=reject-all]")?.addEventListener("click", () => rejectMeta(withMeta).catch(showError));
  pane.querySelector("[data-act=clear-all]")?.addEventListener("click", () => clearMeta(withMeta).catch(showError));
  const pickSel = pane.querySelector("[data-act=list-pick]");
  const newInput = pane.querySelector("[data-act=list-new]");
  pickSel.addEventListener("change", () => { newInput.hidden = pickSel.value !== "new"; if (!newInput.hidden) newInput.focus(); });
  pane.querySelector("[data-act=list-add]").addEventListener("click", async () => {
    try {
      const id = pickSel.value === "new" ? await invoke("create_list", { name: newInput.value }) : Number(pickSel.value);
      await invoke("set_in_list", { id, sha1s, on: true });
      await loadLists();
      setStatus(t("{n} Spiele in „{list}“ aufgenommen.", { n: rows.length, list: gameLists.find((l) => l.id === id)?.name ?? "" }));
    } catch (e) { showError(e); }
  });
  pane.querySelector("[data-act=list-remove]")?.addEventListener("click", async () => {
    try {
      await invoke("set_in_list", { id: Number($("#view").value.slice(5)), sha1s, on: false });
      marked.clear();
      await loadLists();
      await runSearch();
      pane.hidden = true;
    } catch (e) { showError(e); }
  });
  pane.querySelector("[data-act=platform-all]")?.addEventListener("change", (ev) => {
    if (ev.target.value === "-") return;
    setPlatform(sha1s, { platform: ev.target.value, model: "" }).then(() => {
      if (marked.size > 1) showMarked();
      setStatus(t("System für {n} Spiele geändert.", { n: rows.length }));
    }).catch(showError);
  });
  pane.querySelector("[data-act=copy-device]")?.addEventListener("click", () => openCopyDialog(rows).catch(showError));
  pane.querySelectorAll("button.pgame").forEach((b) =>
    b.addEventListener("click", () => runGameAction(b.dataset.plugin, b.dataset.action, sha1s)));
  pane.querySelector("[data-act=unmark]").addEventListener("click", () => {
    marked.clear();
    document.querySelectorAll("#list tr.selected").forEach((r) => r.classList.remove("selected"));
    if (selectedSha1) showDetails(selectedSha1).catch(showError);
  });
}

// Pfeiltasten wechseln die Auswahl in der Liste.
document.addEventListener("keydown", (ev) => {
  if (ev.key === "Escape" && marked.size > 1 && !document.querySelector("dialog[open]")) {
    $("#details button[data-act=unmark]")?.click();
    return;
  }
  if (ev.key !== "ArrowDown" && ev.key !== "ArrowUp") return;
  const cur = $("#list tr.selected");
  if (cur && ev.key === "ArrowDown" && !cur.nextElementSibling) renderMoreRows();
  const next = cur ? (ev.key === "ArrowDown" ? cur.nextElementSibling : cur.previousElementSibling)
                   : $("#list tbody tr");
  if (!next) return;
  ev.preventDefault();
  next.click();
  next.scrollIntoView({ block: "nearest" });
});

// ---------------------------------------------------------------- Details

// GameBase64-Spielnummer aus Sammlungsordnern bzw. -ZIPs im Stil „NAME_NNNNN_VV“ (z. B. LCP_04400_02.zip);
// sie ist die Nummer der Spielseite auf gb64.com. Nur für den Link – Daten aus GB64 werden nicht gelesen.
function gb64Id(locations) {
  for (const l of locations ?? []) {
    for (const seg of `${l.path}/${l.member ?? ""}`.split(/[\\/]/)) {
      const hit = seg.replace(/\.zip$/i, "").match(/^.+_(\d{5})_\d{2}$/);
      if (hit && +hit[1] > 0) return String(+hit[1]);
    }
  }
  return "";
}

// Suche nach dem Spiel auf anderen Seiten (nur Links, keine Daten übernommen).
function webLinks(r, m, locations) {
  // Ohne Untertitel: „USS John Young : The Naval …“ → „USS John Young“.
  const name = searchTextFor(m?.status === "ok" && m.title ? m.title : r.title).split(/\s*:\s/)[0];
  const q = encodeURIComponent(name).replace(/%20/g, "+");
  // C64-Wiki: Die Suchseite weist Aufrufe von außen ab, Artikeladressen gehen. Fehlt der Artikel,
  // bietet das Wiki dort selbst die Suche nach dem Titel an.
  const wiki = `https://www.c64-wiki.${LANG === "de" ? "de" : "com"}/wiki/${encodeURIComponent(name.replace(/ /g, "_"))}`;
  const gb = gb64Id(locations);
  // CSDb, GameBase64, Lemon64 und C64-Wiki kennen nur C64-Spiele.
  const links = [
    m?.status === "ok" && m.game_id ? ["ScreenScraper", `https://www.screenscraper.fr/gameinfos.php?gameid=${encodeURIComponent(m.game_id)}&plateforme=${platformOf(r.platform).screenscraper}`] : null,
    ...(!isC64(r) ? [] : [["CSDb", `https://csdb.dk/search/?seinsel=releases&search=${q}`],
    gb ? ["GameBase64", `https://gb64.com/game.php?id=${gb}&d=18`]
      : ["GameBase64", `https://gb64.com/search.php?f=0&t=2&s=${q}&d=24&h=0&a=0`],
    ["Lemon64", `https://www.lemon64.com/games/list.php?list_title=${q}`],
    ["C64-Wiki", wiki]]),
    isC64(r) || r.platform !== "c16" ? null : ["Plus/4 World", `https://plus4world.powweb.com/search.php?s=${q}`],
  ].filter(Boolean);
  if (!links.length) return "";
  return `<div class="web-links"><span class="meta">${t("Im Netz suchen:")}</span>
    ${links.map(([label, url]) => `<button class="pill" data-url="${esc(url)}" title="${esc(url)}">${esc(label)}</button>`).join("")}</div>`;
}

function c64Directory(d) {
  const r = d.row;
  if (!["D64", "D71", "D81", "T64"].includes(r.format)) return "";
  const head = `0 <span class="head">"${esc((r.image_name ?? "").padEnd(16))}" ${esc((r.detail ?? "").replace(/^ID /, ""))}</span>`;
  const lines = d.entries.map((e) =>
    `${String(e.blocks).padEnd(5)}${esc(`"${e.name}"`.padEnd(19))}${esc(e.kind)}`);
  return `<h4>${t("Verzeichnis")}</h4><div class="c64dir">${[head, ...lines].join("\n")}</div>`;
}

async function showDetails(sha1) {
  selectedSha1 = sha1;
  if (!currentGroup.includes(sha1)) currentGroup = lastRows.find((r) => r.variants.includes(sha1))?.variants ?? [sha1];
  const group = currentGroup;
  const [d, variants] = await Promise.all([
    invoke("details", { sha1 }),
    group.length > 1 ? invoke("game_variants", { sha1s: group }) : Promise.resolve([]),
  ]);
  if (selectedSha1 !== sha1) return; // inzwischen etwas anderes gewählt
  lastVariants = variants;
  lastDetailsRow = d.row;
  lastDetailsMedia = d.media;
  const r = d.row;
  const info = [
    [t("Format"), r.format],
    [t("Größe"), fmtSize(r.size)],
    [t("Jahr"), r.year],
    [t("Herausgeber"), r.publisher],
    [r.format === "CRT" ? t("Modulname") : t("Name im Abbild"), r.format === "D64" || r.format === "D71" || r.format === "D81" ? null : r.image_name],
    [t("Technik"), tDetail(r.detail)],
  ].filter(([, v]) => v);

  const m = d.meta;
  if (m?.status === "ok") {
    info.splice(2, 0, ...[
      [t("Art"), m.kind ? kindName(m.kind) : null],
      [t("Benötigt"), m.requires ? reqNames(m.requires) : null],
      [t("Gruppe"), m.group],
      [t("Party"), m.party ? (m.place ? t("{party}, Platz {n}", { party: m.party, n: m.place }) : m.party) : null],
      [t("Genre"), tGenres(r.genres)],
      [t("Entwickler"), m.developer],
      [t("Spieler"), m.players],
      [t("Bewertung"), m.rating != null ? t("{n} von 20", { n: m.rating }) : null],
    ].filter(([, v]) => v));
  }
  // Korrekturen gelten für alle Fassungen mit derselben Zuordnung, sonst nur für diese.
  const affected = r.game_id ? variants.filter((v) => v.game_id === r.game_id).map((v) => v.sha1) : [];
  if (!affected.includes(sha1)) affected.unshift(sha1);
  // Herkunft: selbst geschrieben (teilbar), auf Grundlage von ScreenScraper bearbeitet, Gemeinschaft, ScreenScraper.
  const written = m?.provider === "own";
  const edited = m?.provider === "own:edited";
  const own = written || edited;
  const shared = m?.provider === "shared";
  const fromSs = m?.status === "ok" && (m.provider.startsWith("screenscraper") || edited);
  const pick = `<button class="link" data-act="pick">${m?.status === "ok" ? t("Anderes Spiel wählen") : t("Spiel von Hand suchen")}</button>`
    + `<button class="link" data-act="own">${m?.status === "ok" ? t("Angaben bearbeiten") : t("Angaben selbst eintragen")}</button>`
    + (fromSs ? `<button class="link" data-act="own-fresh" title="${t("Mit leerem Formular beginnen – selbst Geschriebenes kann geteilt werden, von ScreenScraper Übernommenes nicht")}">${t("Eigene Fassung schreiben")}</button>` : "")
    + (written ? `<button class="link" data-act="share">${t("Mit anderen teilen")}</button>` : "")
    + (m?.status === "ok" && m.game_id && ssReady()
      ? `<button class="link" data-act="propose">${t("Bei ScreenScraper vorschlagen")}</button>` : "");
  let metaHtml;
  if (!m) {
    metaHtml = `<div class="meta-actions"><button data-act="lookup">${t("Bei ScreenScraper nachschlagen")}</button>${pick}</div>`;
  } else if (m.status === "notfound") {
    metaHtml = `<div class="meta-actions"><span class="meta">${t("Bei ScreenScraper nicht gefunden ({date}).", { date: fmtDate(m.fetched_at) })}</span>
      <button class="link" data-act="lookup">${t("Erneut versuchen")}</button>${pick}</div>`;
  } else if (m.status === "rejected") {
    metaHtml = `<div class="meta-actions"><span class="meta">${t("Zuordnung als falsch markiert ({date}).", { date: fmtDate(m.fetched_at) })}</span>
      ${pick}<button class="link" data-act="unreject">${t("Zurücknehmen")}</button>
      ${m.game_id ? `<button class="link" data-act="report">${t("Fehler bei ScreenScraper melden")}</button>` : ""}</div>`;
  } else {
    metaHtml = `
      ${d.media.length ? `<div class="shots">${d.media.map(([kind]) =>
        `<img data-kind="${esc(kind)}" class="${kind === "box-2D" ? "box" : ""}" alt="${esc(kind)}">`).join("")}</div>` : ""}
      ${synopsisHtml(m)}
      ${m.provider === "screenscraper:name" ? `<p class="warn">${t("Über den Namen zugeordnet – bitte prüfen, ob es das richtige Spiel ist.")}</p>` : ""}
      ${m.provider === "screenscraper:manual" ? `<p class="meta">${t("Von Hand zugeordnet.")}</p>` : ""}
      ${written ? `<p class="meta">${t("Selbst geschrieben – wird beim Teilen mitgegeben.")}</p>` : ""}
      ${edited ? `<p class="meta">${t("Auf Grundlage von ScreenScraper bearbeitet – wird nicht geteilt. Teilbar wird es mit „Eigene Fassung schreiben“.")}</p>` : ""}
      ${shared ? `<p class="meta">${t("Aus der Gemeinschaft (Austauschdatei) übernommen.")}${historyHtml(m)}</p>` : ""}
      <div class="meta-actions">${shared ? `<button class="link" data-act="lookup">${t("Bei ScreenScraper nachschlagen")}</button>` : ""}${own || shared ? "" : `<button class="link" data-act="reject">${t("Falsches Spiel")}</button>`}${pick}
        <button class="link danger" data-act="clear">${t("Angaben löschen")}</button></div>`;
  }

  const pane = $("#details");
  pane.hidden = false;
  pane.innerHTML = `
    <h3><button class="star-btn ${r.favorite ? "on" : ""}" data-sha1="${r.sha1}" title="${t("Favorit")}">${r.favorite ? "★" : "☆"}</button>${esc(r.title)}</h3>
    ${r.last_launched ? `<div class="meta">${t("Zuletzt gestartet: {date}", { date: fmtDate(r.last_launched) })}${r.launch_count > 1 ? " · " + t("{n}-mal gestartet", { n: nf(r.launch_count) }) : ""}</div>` : ""}
    <div class="sub">${[r.year, r.publisher].filter(Boolean).map(esc).join(" · ") || "&nbsp;"}</div>
    ${metaHtml}
    ${launchHtml(r)}
    <section class="mine" id="mine"></section>
    ${webLinks(r, m, d.locations)}
    ${typeof pluginDetailsHtml === "function" ? pluginDetailsHtml() : ""}
    <dl>${platformHtml(d)}${info.map(([k, v]) => `<dt>${esc(k)}</dt><dd>${esc(v)}</dd>`).join("")}</dl>
    ${r.ungrouped ? `<div class="meta-actions"><span class="meta">${t("Aus der Gruppe gelöst.")}</span>
      <button class="link" data-act="regroup">${t("Wieder zusammenfassen")}</button></div>` : ""}
    ${disksHtml(variants)}
    ${variants.length > 1 ? `<h4>${t("{n} Fassungen", { n: variants.length })}</h4>
      <p class="meta">${t("Gehört eine Fassung nicht dazu, mit „Lösen“ abtrennen – sie steht dann allein in der Liste.")}</p>
      <ul class="variants-list">${variants.map((v) => `
        <li><button class="${v.sha1 === sha1 ? "current" : ""}" data-variant="${v.sha1}">
          <span class="badge">${esc(v.format)}</span>
          <span class="v-title">${esc(v.title)}${v.image_name && v.image_name !== v.title ? ` <span class="meta">${t("„{name}“", { name: esc(v.image_name) })}</span>` : ""}</span>
          <span class="meta">${fmtSize(v.size)} · ${v.locations === 1 ? t("1 Ort") : t("{n} Orte", { n: v.locations })}</span>
        </button>${canInsertRow(v) && DISK_FORMATS.includes(v.format)
          ? `<button class="small insert" data-insert="${v.sha1}" title="${t("In Laufwerk A einlegen, ohne Neustart – für den Diskwechsel im laufenden Spiel")}">${t("Einlegen")}</button>` : ""}<button class="small ungroup" data-ungroup="${v.sha1}" title="${t("Diese Fassung ist ein anderes Spiel: aus der Gruppe lösen und allein anzeigen")}">${t("Lösen")}</button></li>`).join("")}</ul>` : ""}
    ${c64Directory(d)}
    <h4>${d.locations.length === 1 ? t("Gespeichert an 1 Ort") : t("Gespeichert an {n} Orten", { n: d.locations.length })}</h4>
    <ul class="locations">
      ${d.locations.map((l, i) => `
        <li>
          <div class="src">${esc(l.source_label)}</div>
          <div>${esc(l.path)}${l.member ? ` → ${esc(l.member)}` : ""}</div>
          ${l.quick ? `<div class="meta" title="${t("Gleicher Name und gleiche Größe wie in einer anderen Quelle; der Inhalt wurde nicht heruntergeladen und geprüft.")}">${t("Per Schnellscan übernommen, nicht geprüft")}</div>` : ""}
          ${l.source_kind === "local" ? `<button class="link" data-loc="${i}">${t("Im Ordner zeigen")}</button>` : ""}
        </li>`).join("")}
    </ul>
    <h4>${t("Prüfsummen")}</h4>
    <dl><dt>CRC32</dt><dd>${esc(d.crc32)}</dd><dt>MD5</dt><dd>${esc(d.md5)}</dd><dt>SHA-1</dt><dd>${esc(r.sha1)}</dd></dl>
    ${m?.status === "ok" && !own && !shared ? `<div class="meta-actions"><button class="link" data-act="lookup">${t("Angaben neu laden")}</button></div>
      <p class="credit">${t("Beschreibung und Bilder: ScreenScraper.fr (Stand {date})", { date: fmtDate(m.fetched_at) })}</p>`
      : (own || shared) && d.media.some(([, f]) => f.startsWith("ss_"))
        ? `<p class="credit">${t("Bilder teilweise: ScreenScraper.fr – sie werden nicht geteilt.")}</p>` : ""}`;

  wireLaunch(pane, r);
  const line = [sha1, ...group.filter((x) => x !== sha1)];
  pane.querySelector("[data-platform]")?.addEventListener("change", (ev) =>
    setPlatform(line, { platform: ev.target.value, model: "" }).then(() => showDetails(sha1)).catch(showError));
  pane.querySelector("[data-model]")?.addEventListener("change", (ev) =>
    setPlatform(line, { model: ev.target.value }).then(() => showDetails(sha1)).catch(showError));
  if (typeof wirePluginDetails === "function") wirePluginDetails(pane, [sha1, ...group.filter((x) => x !== sha1)]);
  renderMine(pane.querySelector("#mine"), [sha1, ...group.filter((x) => x !== sha1)]).catch(showError);
  pane.querySelectorAll(".web-links button[data-url]").forEach((btn) =>
    btn.addEventListener("click", () => invoke("plugin:opener|open_url", { url: btn.dataset.url }).catch(showError)));
  pane.querySelectorAll("button[data-variant]").forEach((btn) =>
    btn.addEventListener("click", () => showDetails(btn.dataset.variant).catch(showError)));
  pane.querySelector(".star-btn").addEventListener("click", () => toggleFavorite(r.sha1).catch(showError));
  pane.querySelectorAll("button[data-act=lookup]").forEach((btn) =>
    btn.addEventListener("click", () => {
      // Von Hand zugeordnet: dasselbe Spiel neu laden statt neu suchen.
      const run = m?.provider === "screenscraper:manual" && m.game_id
        ? assignGame(affected, m.game_id)
        : startScrape({ sha1s: [sha1], force: true });
      run.catch(showError);
    }));
  pane.querySelectorAll("button[data-act=pick]").forEach((btn) =>
    btn.addEventListener("click", () => openGamePicker(r, affected)));
  // Eigene Angaben und Bilder: auf Wunsch für alle Fassungen der Zeile (auch ohne gemeinsame Spielnummer).
  const ownTargets = async () => {
    const all = [...new Set([sha1, ...affected, ...group])];
    return all.length > 1 ? await askOwnScope(sha1, all) : [sha1];
  };
  pane.querySelectorAll("button[data-act=own]").forEach((btn) =>
    btn.addEventListener("click", async () => {
      const targets = await ownTargets();
      if (targets) openOwnEditor(targets, d);
    }));
  pane.querySelectorAll("button[data-act=propose]").forEach((btn) =>
    btn.addEventListener("click", () => openPropose(d).catch(showError)));
  pane.querySelector("button[data-act=own-fresh]")?.addEventListener("click", async () => {
    const targets = await ownTargets();
    if (targets) openOwnEditor(targets, d, "", true);
  });
  pane.querySelector("button[data-act=share]")?.addEventListener("click", showSharePanel);
  pane.querySelector("button[data-act=reject]")?.addEventListener("click", () => rejectMeta(affected, sha1).catch(showError));
  pane.querySelector("button[data-act=clear]")?.addEventListener("click", () => clearMeta(affected, sha1).catch(showError));
  pane.querySelector("button[data-act=unreject]")?.addEventListener("click", async () => {
    try {
      await invoke("reject_metadata", { sha1s: [sha1], on: false });
      await refreshAfterChange();
    } catch (e) { showError(e); }
  });
  pane.querySelector("button[data-act=report]")?.addEventListener("click", () =>
    invoke("plugin:opener|open_url", { url: `https://www.screenscraper.fr/gameinfos.php?gameid=${encodeURIComponent(m.game_id)}&plateforme=66` }).catch(showError));
  pane.querySelector("button[data-act=regroup]")?.addEventListener("click", async () => {
    try {
      await invoke("set_ungrouped", { sha1, on: false });
      currentGroup = [];
      await refreshAfterChange();
    } catch (e) { showError(e); }
  });
  // „Lösen“ an einer Fassung: Sie steht danach allein; gezeigt bleibt die Gruppe ohne sie
  // (bzw. die gelöste Fassung, wenn sie gerade angezeigt war).
  pane.querySelectorAll("button[data-ungroup]").forEach((btn) => btn.addEventListener("click", async () => {
    const v = btn.dataset.ungroup;
    try {
      await invoke("set_ungrouped", { sha1: v, on: true });
      if (v === sha1) {
        currentGroup = [v];
      } else {
        currentGroup = currentGroup.filter((x) => x !== v);
      }
      await refreshAfterChange();
      setStatus(t("Fassung aus der Gruppe gelöst."));
    } catch (e) { showError(e); }
  }));
  d.media.forEach(([kind, file]) => {
    const img = pane.querySelector(`img[data-kind="${CSS.escape(kind)}"]`);
    invoke("media_data", { file }).then((url) => {
      if (selectedSha1 === sha1 && img) img.src = url;
    }).catch(() => img?.remove());
    img?.addEventListener("click", () => {
      $("#zoom img").src = img.src;
      $("#zoom img").style.imageRendering = kind === "box-2D" ? "auto" : "pixelated";
      $("#zoom").showModal();
    });
  });

  pane.querySelectorAll("button[data-loc]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const l = d.locations[Number(btn.dataset.loc)];
      try {
        const path = await invoke("local_path", { sourceId: l.source_id, path: l.path });
        await invoke("plugin:opener|reveal_item_in_dir", { paths: [path] });
      } catch (e) {
        showError(e);
      }
    });
  });
}

$("#zoom").addEventListener("click", () => $("#zoom").close());

// ---------------------------------------------------------------- Zuordnung korrigieren

async function refreshAfterChange() {
  await runSearch();
  if (marked.size > 1) showMarked();
  else if (selectedSha1) await showDetails(selectedSha1);
}

// Aus den Details einer Gruppe (current gesetzt): fragen, ob nur diese Fassung oder alle mit derselben
// Zuordnung gemeint sind. Gibt die gewählten Prüfsummen zurück, null bei Abbruch.
async function askScope(sha1s, current, message, title, action) {
  if (!current || sha1s.length < 2) {
    const answer = await invoke("plugin:dialog|message", {
      message, title, kind: "warning", buttons: { OkCancelCustom: [action, t("Abbrechen")] },
    });
    return confirmed(answer, action) ? sha1s : null;
  }
  const one = t("Nur diese Fassung");
  const all = t("Alle {n} Fassungen", { n: sha1s.length });
  const answer = await invoke("plugin:dialog|message", {
    message: message + "\n\n" + t("{n} Fassungen in dieser Gruppe haben dieselbe Zuordnung.", { n: sha1s.length }),
    title, kind: "warning", buttons: { YesNoCancelCustom: [one, all, t("Abbrechen")] },
  });
  if (answer === "Yes" || answer === one || answer?.Custom === one) return [current];
  if (answer === "No" || answer === all || answer?.Custom === all) return sha1s;
  return null;
}

// Eigene Angaben bearbeiten: für alle Fassungen der Zeile (Vorschlag) oder nur die gezeigte.
async function askOwnScope(current, sha1s) {
  const all = t("Alle {n} Fassungen", { n: sha1s.length });
  const one = t("Nur diese Fassung");
  const answer = await invoke("plugin:dialog|message", {
    message: t("Diese Zeile fasst {n} Fassungen zusammen. Angaben und Bilder für alle übernehmen oder nur für die gezeigte?", { n: sha1s.length }),
    title: t("Angaben bearbeiten"), kind: "info", buttons: { YesNoCancelCustom: [all, one, t("Abbrechen")] },
  });
  if (answer === "Yes" || answer === all || answer?.Custom === all) return sha1s;
  if (answer === "No" || answer === one || answer?.Custom === one) return [current];
  return null;
}

async function rejectMeta(sha1s, current = null) {
  const chosen = await askScope(sha1s, current,
    sha1s.length > 1 && !current
      ? t("Beschreibung und Bilder von {n} Fassungen verwerfen? Spätere Abrufe holen sie nicht zurück.", { n: sha1s.length })
      : t("Beschreibung und Bilder verwerfen? Spätere Abrufe holen sie nicht zurück."),
    t("Falsches Spiel"), t("Verwerfen"));
  if (!chosen) return;
  await invoke("reject_metadata", { sha1s: chosen, on: true });
  await refreshAfterChange();
}

// Angaben und Bilder löschen; der Eintrag gilt dann als nicht nachgeschlagen (anders als „Falsches Spiel“).
async function clearMeta(sha1s, current = null) {
  const chosen = await askScope(sha1s, current,
    (sha1s.length > 1 && !current
      ? t("Beschreibung und Bilder von {n} Fassungen löschen?", { n: sha1s.length })
      : t("Beschreibung und Bilder löschen?"))
      + "\n\n" + t("Die Einträge gelten danach als nicht nachgeschlagen; ein späterer Abruf kann sie neu holen. Damit das nicht passiert: „Falsches Spiel“."),
    t("Angaben löschen"), t("Löschen"));
  if (!chosen) return;
  await invoke("clear_meta", { sha1s: chosen });
  await refreshAfterChange();
}

async function assignGame(sha1s, gameId) {
  setStatus(t("Lade Angaben zu Spiel {id} …", { id: gameId }));
  const warning = await invoke("assign_game", { sha1s, gameId: String(gameId) });
  setStatus(t("Zugeordnet."));
  if (warning) showError(warning);
  // Die Fassung kann dabei in eine andere Gruppe wechseln: Gruppe neu bestimmen.
  currentGroup = [];
  // Nach dem gemeinsamen Zuordnen: das Spiel mit all seinen Fassungen zeigen.
  if (marked.size > 1) {
    marked.clear();
    selectedSha1 = sha1s[0];
    currentGroup = [];
  }
  await refreshAfterChange();
}

// Suchtext ohne Szene-Kennungen (wie clean_title im Rust-Teil, vereinfacht).
function searchTextFor(title) {
  return title.replace(/\s\+\d\w*/g, "").split(/\s+/)
    .filter((w) => !/^v\d[\w]*$/i.test(w) && !/^\d{6}(\d\d)?([-_].*)?$/.test(w)).join(" ").trim();
}

let pickTarget = null;

// Aus den Details: standardmäßig nur die gezeigte Fassung; die übrigen mit derselben Zuordnung
// nur auf Wunsch (sonst landet ein einzelner Fehltreffer mit der ganzen Gruppe beim neuen Spiel).
function openGamePicker(row, sha1s, fromMarks = false) {
  const others = fromMarks ? [] : sha1s.filter((s) => s !== row.sha1);
  pickTarget = () => fromMarks ? sha1s : $("#pick-all")?.checked ? [row.sha1, ...others] : [row.sha1];
  $("#pick-query").value = searchTextFor(row.title);
  const count = $("#pick-count");
  if (fromMarks && sha1s.length > 1) count.textContent = t("Gilt für alle {n} markierten Fassungen.", { n: sha1s.length });
  else if (others.length) {
    count.innerHTML = `<label class="inline"><input type="checkbox" id="pick-all"> ${esc(others.length === 1
      ? t("Auch für die andere Fassung mit derselben Zuordnung")
      : t("Auch für die anderen {n} Fassungen mit derselben Zuordnung", { n: others.length }))}</label>`;
  } else count.textContent = "";
  $("#pick-list").innerHTML = "";
  $("#pick-dialog").showModal();
  runGameSearch().catch(showError);
}

// Herkunft eines Treffers aus der eigenen Bibliothek, für die Anzeige.
function providerLabel(p) {
  if (p === "own") return t("selbst geschrieben");
  if (p === "own:edited") return t("selbst bearbeitet");
  if (p === "shared") return t("Gemeinschaft");
  return "ScreenScraper";
}

// Suche im Zuordnen-Dialog: erst die eigene Bibliothek (eigene Angaben, Gemeinschaft, schon
// zugeordnete Spiele), dann ScreenScraper. Eine reine Zahl ist die Spielnummer bei ScreenScraper.
async function runGameSearch() {
  const query = $("#pick-query").value.trim();
  const list = $("#pick-list");
  if (!query) return;
  const target = pickTarget();
  let local = [];
  if (!/^\d+$/.test(query)) {
    // Die markierten Fassungen selbst gehören dazu: Hat die D64 Angaben und die PRG nicht, ist die
    // D64 genau der Eintrag, dessen Angaben alle übernehmen sollen.
    try { local = await invoke("search_library", { query, exclude: [] }); } catch { local = []; }
  }
  const localHtml = local.length ? `<li class="pick-head">${t("In deiner Bibliothek")}</li>` + local.map((h, i) => `
    <li><button type="button" data-local="${i}">
      <strong>${esc(h.title)}</strong>
      <span class="meta">${[mixedPlatforms() ? platformOf(h.platform).name : "", h.year, h.publisher, tGenres(h.genres), providerLabel(h.provider),
        h.versions > 1 ? t("{n} Fassungen", { n: h.versions }) : ""].filter(Boolean).map(esc).join(" · ")}</span>
      ${h.synopsis ? `<span class="hit-text">${esc(h.synopsis)}</span>` : ""}
    </button></li>`).join("") : "";
  const wire = () => list.querySelectorAll("button[data-local]").forEach((btn) => btn.addEventListener("click", async () => {
    const hit = local[Number(btn.dataset.local)];
    $("#pick-dialog").close();
    try { await copyMeta(hit, target); } catch (e) { showError(e); }
  }));
  list.innerHTML = localHtml + `<li class="pick-head">ScreenScraper</li><li class="meta">${t("Suche bei ScreenScraper …")}</li>`;
  wire();
  let hits;
  try {
    hits = await invoke("search_games", { query, platform: lastDetailsRow?.platform ?? null });
  } catch (e) {
    list.innerHTML = localHtml + `<li class="pick-head">ScreenScraper</li><li class="meta">${esc(String(e))}</li>`;
    wire();
    return;
  }
  if (!hits.length) {
    list.innerHTML = localHtml + `<li class="pick-head">ScreenScraper</li><li class="meta">${t("Keine Treffer. Anders schreiben oder die Spielnummer von screenscraper.fr eingeben.")}</li>`;
    wire();
    return;
  }
  list.innerHTML = localHtml + `<li class="pick-head">ScreenScraper</li>` + hits.map((h, i) => `
    <li><button type="button" data-hit="${i}">
      <strong>${esc(h.title ?? "?")}</strong>
      <span class="meta">${[h.year, h.publisher, tGenres(h.genres), `#${h.id}`].filter(Boolean).map(esc).join(" · ")}</span>
      ${h.synopsis ? `<span class="hit-text">${esc(h.synopsis)}</span>` : ""}
    </button></li>`).join("");
  wire();
  list.querySelectorAll("button[data-hit]").forEach((btn) => btn.addEventListener("click", async () => {
    const hit = hits[Number(btn.dataset.hit)];
    $("#pick-dialog").close();
    try { await assignGame(target, hit.id); } catch (e) { showError(e); }
  }));
}

// Angaben eines Eintrags der Bibliothek übernehmen – die Fassungen stehen danach in einer Zeile.
async function copyMeta(hit, sha1s) {
  await invoke("copy_meta", { from: hit.sha1, to: sha1s });
  setStatus(t("Angaben von „{title}“ übernommen.", { title: hit.title }));
  currentGroup = [];
  if (marked.size > 1) {
    marked.clear();
    selectedSha1 = sha1s[0];
  }
  await refreshAfterChange();
}

$("#pick-form").addEventListener("submit", (ev) => {
  ev.preventDefault();
  runGameSearch().catch(showError);
});
$("#pick-close").addEventListener("click", () => $("#pick-dialog").close());

// ---------------------------------------------------------------- Vorschläge an ScreenScraper

// Felder, die vorgeschlagen werden können: [Typ bei ScreenScraper, Beschriftung, mehrzeilig, braucht Region/Sprache].
// [Typ bei ScreenScraper, Bezeichnung, Eingabe (text, area, players, genres), braucht Region/Sprache]
const PROPOSE_FIELDS = [
  ["name", "Name", "text", "region"],
  ["editeur", "Herausgeber", "text", ""],
  ["developpeur", "Entwickler", "text", ""],
  ["datessortie", "Erscheinungsdatum", "text", "region"],
  ["players", "Spieler", "players", ""],
  ["genres", "Genre", "genres", ""],
  ["description", "Beschreibung", "area", "lang"],
];

// Name eines Listeneintrags (Genre, Spieleranzahl) in der Sprache der Beschreibungen.
function choiceLabel(c) {
  const n = c.names;
  return n[scraperSettings?.language] || n.en || n.fr || n[""] || c.id;
}

const splitList = (v) => String(v ?? "").split(",").map((x) => x.trim()).filter(Boolean);
const sameSet = (a, b) => a.length === b.length && a.every((x) => b.some((y) => y.toLowerCase() === x.toLowerCase()));

// Genres als Liste zum Anhaken: Hauptgenres, darunter eingerückt ihre Untergenres. Wert = französischer
// Name, so verlangt ihn ScreenScraper.
function fillGenres(row, genres, mine) {
  const wanted = mine.map((g) => g.toLowerCase());
  const byId = new Map(genres.map((g) => [g.id, g]));
  const full = (g) => {
    const p = byId.get(g.parent);
    const l = choiceLabel(g);
    return p && !l.startsWith(choiceLabel(p)) ? `${choiceLabel(p)} / ${l}` : l;
  };
  const sorted = (list) => list.sort((a, b) => choiceLabel(a).localeCompare(choiceLabel(b)));
  const mains = sorted(genres.filter((g) => !g.parent || !byId.has(g.parent)));
  const item = (g, sub) => `<label class="inline${sub ? " sub" : ""}" data-search="${esc(full(g).toLowerCase())}">
    <input type="checkbox" value="${esc(g.names.fr || choiceLabel(g))}"${wanted.includes(full(g).toLowerCase()) || wanted.includes(choiceLabel(g).toLowerCase()) ? " checked" : ""}> ${esc(choiceLabel(g))}</label>`;
  row.querySelector(".genre-pick").innerHTML = mains.map((m) =>
    item(m, false) + sorted(genres.filter((g) => g.parent === m.id)).map((g) => item(g, true)).join("")).join("");
  const known = genres.flatMap((g) => [full(g).toLowerCase(), choiceLabel(g).toLowerCase()]);
  const unknown = mine.filter((g) => !known.includes(g.toLowerCase()));
  row.querySelector("[data-hint]").textContent = unknown.length
    ? t("Nicht in der Liste von ScreenScraper: {list}", { list: unknown.join(", ") }) : "";
}

function fillPlayers(row, players, mine) {
  const sel = row.querySelector("select");
  const names = players.map((p) => p.names[""] || choiceLabel(p));
  sel.innerHTML = `<option value="">–</option>` + names.map((n) => `<option${n === mine ? " selected" : ""}>${esc(n)}</option>`).join("");
  row.querySelector("[data-hint]").textContent = mine && !names.includes(mine)
    ? t("Nicht in der Liste von ScreenScraper: {list}", { list: mine }) : "";
}

// Gewählter Wert einer Zeile: Text, Spieleranzahl oder Liste der angehakten Genres.
function propValue(row) {
  if (row.dataset.typ === "genres") return [...row.querySelectorAll(".genre-pick input:checked")].map((i) => i.value);
  return row.querySelector("[data-value]").value.trim();
}
let proposeGame = null;

function propLabel(typ) {
  const f = PROPOSE_FIELDS.find(([t2]) => t2 === typ);
  return f ? t(f[1]) : t(KIND_LABEL[typ] ?? typ);
}

async function openPropose(d) {
  const r = d.row;
  const m = d.meta;
  proposeGame = m.game_id;
  $("#propose-title").textContent = t("Vorschlag an ScreenScraper – Spiel #{id}", { id: m.game_id });
  $("#propose-lang").value = LANG === "de" ? "de" : "en";
  $("#propose-source").value = "";
  $("#propose-result").innerHTML = "";
  const mine = { name: m.title ?? r.title, editeur: r.publisher, developpeur: m.developer, datessortie: r.year, description: m.synopsis, players: m.players ?? "" };
  const mineGenres = splitList(r.genres);
  const input = (typ, kind) => ({
    area: `<textarea rows="5" data-value>${esc(mine[typ] ?? "")}</textarea>`,
    players: `<select data-value><option value="">${t("lade …")}</option></select><div class="meta" data-hint></div>`,
    genres: `<input class="genre-filter" placeholder="${t("Genres filtern …")}"><div class="genre-pick">${t("lade …")}</div>
      <div class="meta">${t("Jedes angehakte Genre wird einzeln vorgeschlagen.")}</div><div class="meta" data-hint></div>`,
  })[kind] ?? `<input data-value value="${esc(mine[typ] ?? "")}">`;
  $("#propose-fields").innerHTML = PROPOSE_FIELDS.map(([typ, label, kind]) => `
    <div class="prop-row" data-typ="${typ}">
      <label class="inline"><input type="checkbox" data-check> <strong>${t(label)}</strong></label>
      ${input(typ, kind)}
      <div class="meta now" data-now>${t("Bei ScreenScraper: lade …")}</div>
    </div>`).join("")
    + d.media.filter(([kind, file]) => file.startsWith("own_") && !/^ss\d$/.test(kind)).map(([kind, file]) => `
    <div class="prop-row" data-media="${esc(kind)}" data-file="${esc(file)}">
      <label class="inline"><input type="checkbox" data-check checked>
        <strong>${t(KIND_LABEL[kind] ?? kind)}</strong> – ${t("eigenes Bild")}</label>
      <div class="meta now" data-now></div>
    </div>`).join("");
  showProposalLog().catch(() => {});
  $("#propose-dialog").showModal();
  const genreRow = $("#propose-fields .prop-row[data-typ=genres]");
  const playerRow = $("#propose-fields .prop-row[data-typ=players]");
  genreRow.querySelector(".genre-filter").addEventListener("input", (ev) => {
    const q = ev.target.value.trim().toLowerCase();
    genreRow.querySelectorAll(".genre-pick label").forEach((l) => { l.hidden = !!q && !l.dataset.search.includes(q); });
  });
  genreRow.querySelector(".genre-pick").addEventListener("change", () => { genreRow.querySelector("[data-check]").checked = true; });
  playerRow.querySelector("select").addEventListener("change", () => { playerRow.querySelector("[data-check]").checked = true; });
  const choices = invoke("proposal_choices").then((c) => {
    fillGenres(genreRow, c.genres, mineGenres);
    fillPlayers(playerRow, c.players, mine.players);
  }).catch((e) => {
    genreRow.querySelector(".genre-pick").textContent = String(e);
    playerRow.querySelector("[data-hint]").textContent = String(e);
  });
  try {
    const [now] = await Promise.all([invoke("game_now", { gameId: m.game_id, platform: lastDetailsRow?.platform ?? null }), choices]);
    const theirs = { name: now.title, editeur: now.publisher, developpeur: now.developer, datessortie: now.year, description: now.synopsis, players: now.players, genres: (now.genres ?? []).join(", ") };
    document.querySelectorAll("#propose-fields .prop-row[data-typ]").forEach((row) => {
      const v = theirs[row.dataset.typ];
      row.querySelector("[data-now]").textContent = v ? t("Bei ScreenScraper: {v}", { v: v.length > 160 ? `${v.slice(0, 160)}…` : v }) : t("Bei ScreenScraper: (leer)");
      // Vorschlagen, was fehlt oder abweicht.
      if (row.dataset.typ === "genres") {
        const picked = [...row.querySelectorAll(".genre-pick input:checked")].map((i) => i.parentElement.textContent.trim());
        row.querySelector("[data-check]").checked = picked.length > 0 && !sameSet(mineGenres, splitList(v));
        return;
      }
      const mineV = propValue(row);
      row.querySelector("[data-check]").checked = !!mineV && mineV !== (v ?? "").trim();
    });
    document.querySelectorAll("#propose-fields .prop-row[data-media]").forEach((row) => {
      row.querySelector("[data-now]").textContent = now.media.includes(row.dataset.media)
        ? t("ScreenScraper hat schon ein Bild dieser Art.") : t("ScreenScraper hat noch kein Bild dieser Art.");
    });
  } catch (e) {
    document.querySelectorAll("#propose-fields [data-now]").forEach((el) => { el.textContent = String(e); });
  }
}

async function showProposalLog() {
  const log = await invoke("proposals", { gameId: proposeGame });
  $("#propose-log").innerHTML = log.length ? `<h4>${t("Bisher vorgeschlagen")}</h4><ul>${log.map((p) =>
    `<li><span class="${p.ok ? "" : "bad"}">${esc(propLabel(p.typ))}</span> · ${esc(fmtDate(p.sent_at))} · <span class="meta">${esc(p.response.slice(0, 160))}</span></li>`).join("")}</ul>` : "";
}

$("#propose-form").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  const region = $("#propose-region").value;
  const langue = $("#propose-lang").value;
  const source = $("#propose-source").value.trim();
  const items = [];
  document.querySelectorAll("#propose-fields .prop-row").forEach((row) => {
    if (!row.querySelector("[data-check]").checked) return;
    if (row.dataset.media) {
      items.push({ kind: "media", game_id: proposeGame, typ: row.dataset.media, region, file_name: row.dataset.file, source });
      return;
    }
    const typ = row.dataset.typ;
    if (typ === "genres") {
      // Mehrfachauswahl: jedes Genre als eigener Vorschlag.
      propValue(row).forEach((text) => items.push({ kind: "info", game_id: proposeGame, typ, region: "", langue: "", text, source }));
      return;
    }
    let text = propValue(row);
    if (!text) return;
    // ScreenScraper erwartet jjjj-mm-tt; nur ein Jahr → 1. Januar.
    if (typ === "datessortie" && /^\d{4}$/.test(text)) text = `${text}-01-01`;
    const needs = PROPOSE_FIELDS.find(([t2]) => t2 === typ)[3];
    items.push({ kind: "info", game_id: proposeGame, typ, region: needs === "region" ? region : "", langue: needs === "lang" ? langue : "", text, source });
  });
  if (!items.length) {
    $("#propose-result").textContent = t("Nichts angehakt.");
    return;
  }
  const answer = await invoke("plugin:dialog|message", {
    message: t("{n} Vorschläge mit deinem ScreenScraper-Konto senden? Die Moderatoren prüfen sie, bevor sie erscheinen.", { n: items.length }),
    title: t("Bei ScreenScraper vorschlagen"), kind: "info",
    buttons: { OkCancelCustom: [t("Senden"), t("Abbrechen")] },
  });
  if (!confirmed(answer, t("Senden"))) return;
  const btn = $("#propose-send");
  btn.disabled = true;
  $("#propose-result").textContent = t("Sende …");
  try {
    const res = await invoke("propose", { items });
    $("#propose-result").innerHTML = `<ul>${res.map((r) =>
      `<li class="${r.ok ? "ok" : "bad"}"><strong>${esc(propLabel(r.typ))}</strong>: ${esc(r.text || (r.ok ? t("gesendet") : t("Fehler")))}</li>`).join("")}</ul>`;
    await showProposalLog();
  } catch (e) {
    $("#propose-result").textContent = String(e);
  } finally {
    btn.disabled = false;
  }
});
$("#propose-close").addEventListener("click", () => $("#propose-dialog").close());

// ---------------------------------------------------------------- Eigene Angaben

// Vorschläge im Genre-Feld der eigenen Angaben: die feste Genre-Liste (Schlüssel von GENRE_EN), jeweils für
// das zuletzt getippte Genre nach dem letzten Komma. Fremde Namen wie „Puzzler“ bildet der Kern beim Speichern ab.
function updateOwnGenreList() {
  const combos = ["Action / Abenteuer", "Action / Labyrinth", "Action / Breakout Spiele", "Abenteuer / Grafik",
    "Abenteuer / Text", "Plattform / Jump 'n' Run", "Shoot'em Up / Horizontal", "Shoot'em Up / Vertikal"];
  const input = $("#own-genres"), list = $("#own-genre-list");
  if (!input || !list) return;
  const v = input.value, cut = v.lastIndexOf(",");
  const prefix = cut < 0 ? "" : v.slice(0, cut + 1).replace(/\s*$/, " ");
  const done = new Set(v.slice(0, cut < 0 ? 0 : cut).split(",").map((g) => g.trim().toLowerCase()));
  const all = [...Object.keys(GENRE_EN), ...combos].filter((g) => !done.has(g.toLowerCase()));
  list.innerHTML = all.map((g) => `<option value="${esc(prefix + g)}" label="${esc(tGenres(g))}"></option>`).join("");
}
document.addEventListener("input", (ev) => { if (ev.target?.id === "own-genres") updateOwnGenreList(); });
document.addEventListener("focusin", (ev) => { if (ev.target?.id === "own-genres") updateOwnGenreList(); });

const OWN_FIELDS = ["title", "year", "publisher", "developer", "genres", "players", "synopsis", "synopsis_en",
  "kind", "group", "party", "place"];
// Arten von Einträgen; ohne Angabe gilt ein Eintrag als Spiel.
const KIND_NAMES = { game: "Spiel", demo: "Demo", intro: "Intro", music: "Musik", diskmag: "Diskmag", tool: "Werkzeug", graphics: "Grafik" };
const kindName = (k) => t(KIND_NAMES[k] ?? k ?? "Spiel");
// Zusatzhardware (Spalte `requires`, z. B. „upic,reu16m“). Ultimate-Merkmale erfüllt nur der Ultimate.
const REQ_NAMES = { ultimate: "Ultimate", ultimate_audio: "Ultimate Audio", upic: "UPIC", reu: "REU", reu16m: "REU 16 MB" };
const ULTIMATE_REQS = ["ultimate", "ultimate_audio", "upic"];
const reqList = (s) => (s ?? "").split(",").map((x) => x.trim()).filter(Boolean);
const reqNames = (s) => reqList(s).map((x) => t(REQ_NAMES[x] ?? x)).join(", ");
const needsUltimate = (s) => reqList(s).some((x) => ULTIMATE_REQS.includes(x));
// Schild in der Liste: „Ultimate“ (falls nötig) und die REU; Einzelheiten im Tooltip.
function reqBadge(s) {
  const l = reqList(s);
  if (!l.length) return "";
  const parts = [...(needsUltimate(s) ? ["Ultimate"] : []), ...l.filter((x) => x.startsWith("reu")).map((x) => t(REQ_NAMES[x] ?? x))];
  return ` <span class="badge req-badge" title="${esc(t("Benötigt: {liste}", { liste: reqNames(s) }))}">${esc(parts.join(" · "))}</span>`;
}
// Im Dialog: Spieler und Genre nur bei Spielen, Gruppe/Party/Platz nur bei anderen Arten.
function syncOwnKind() {
  const game = $("#own-kind").value === "game";
  document.querySelectorAll("#own-dialog .own-game").forEach((el) => { el.hidden = !game; });
  document.querySelectorAll("#own-dialog .own-demo").forEach((el) => { el.hidden = game; });
  $("#own-developer").placeholder = game ? "" : t("Code: …, Grafik: …, Musik: …");
}
$("#own-kind").addEventListener("change", syncOwnKind);

// Beschreibung in der Sprache der Oberfläche; fehlt sie, die andere mit Hinweis. ScreenScraper-Texte kommen in der dort
// eingestellten Sprache und stehen immer in `synopsis` (ohne Hinweis).
function synopsisHtml(m) {
  const own = (m.provider ?? "").startsWith("own") || m.provider === "shared";
  const de = m.synopsis ?? "", en = m.synopsis_en ?? "";
  const wanted = LANG === "en" ? en : de, other = LANG === "en" ? de : en;
  if (!own && !en) return de ? `<p class="synopsis">${esc(de)}</p>` : "";
  const text = wanted || other;
  if (!text) return "";
  const note = wanted ? "" : `<p class="meta">${LANG === "en" ? t("Beschreibung nur auf Deutsch vorhanden.") : t("Beschreibung nur auf Englisch vorhanden.")}</p>`;
  return `<p class="synopsis" lang="${wanted ? LANG : (LANG === "en" ? "de" : "en")}">${esc(text)}</p>${note}`;
}
const OWN_KINDS = [["sstitle", "Titelbild"], ["ss", "Spielszene"], ["ss2", "Spielszene 2"], ["ss3", "Spielszene 3"],
  ["ss4", "Spielszene 4"], ["box-2D", "Verpackung"]];
const KIND_LABEL = Object.fromEntries(OWN_KINDS);
// Weitere Szenen (ab 0.9.4): Platz n erscheint, sobald Platz n-1 belegt ist.
const SCENES = ["ss", "ss2", "ss3", "ss4"];
const freeScene = (media) => SCENES.find((k) => !media.some(([kind]) => kind === k));
let ownTarget = null;
let ownSaved = false;
// „Eigene Fassung schreiben“: leerer Dialog, gespeichert als selbst geschrieben (teilbar).
let ownFresh = false;
// Mehrere markierte Spiele: leere Felder nicht speichern (siehe OwnMeta::keep_empty).
let ownKeepEmpty = false;

// d: Details des gezeigten Eintrags (Vorbelegung, Bilder); bei mehreren markierten null.
function openOwnEditor(sha1s, d, title = "", fresh = false) {
  ownTarget = sha1s;
  ownSaved = false;
  ownFresh = fresh;
  const r = d?.row ?? {};
  const m = d?.meta?.status === "ok" && !fresh ? d.meta : {};
  // Mehrere markierte Spiele (d = null): leer beginnen, leere Felder lassen die Angaben jedes Spiels stehen.
  ownKeepEmpty = !d && sha1s.length > 1;
  const values = ownKeepEmpty ? {} : fresh ? { title: r.title, kind: d?.meta?.kind } : {
    title: m.title ?? r.title ?? searchTextFor(title), year: r.year, publisher: r.publisher, developer: m.developer,
    genres: r.genres, players: m.players, synopsis: m.synopsis, synopsis_en: m.synopsis_en,
    kind: m.kind, group: m.group, party: m.party, place: m.place,
  };
  for (const f of OWN_FIELDS) $(`#own-${f}`).value = values[f] ?? "";
  const req = ownKeepEmpty || fresh ? [] : reqList(m.requires);
  document.querySelectorAll("#own-dialog [data-req]").forEach((el) => { el.checked = req.includes(el.dataset.req); });
  if (!$("#own-kind").value) $("#own-kind").value = "game";
  syncOwnKind();
  $("#own-count").textContent = ownKeepEmpty ? t("Gilt für alle {n} markierten Fassungen. Leere Felder bleiben, wie sie sind.", { n: sha1s.length })
    : sha1s.length > 1 ? t("Gilt für alle {n} Fassungen.", { n: sha1s.length }) : "";
  $("#own-clear").hidden = !d?.meta?.provider?.startsWith("own");
  $("#own-heading").textContent = fresh ? t("Eigene Fassung schreiben")
    : d?.meta?.status === "ok" ? t("Angaben bearbeiten") : t("Angaben selbst eintragen");
  // Eigene Fassung: ohne Bilder von ScreenScraper (sie fallen beim Speichern weg).
  renderOwnImages((d?.media ?? []).filter(([, f]) => !(fresh && f.startsWith("ss_"))));
  $("#own-dialog").showModal();
}

// Titelbild und Spielszene lassen sich gegeneinander umordnen (z. B. versehentlich falsch gespeichert).
const OWN_MOVE = { sstitle: ["ss", "Als Spielszene"], ss: ["sstitle", "Als Titelbild"] };

// Bildbereich des Dialogs; media: Liste [Bildart, Datei].
function renderOwnImages(mediaList) {
  const media = Object.fromEntries(mediaList);
  // Titelbild und Spielszene lassen sich auch vom Bildschirm einer Ultimate holen.
  const shooters = devices.filter(canShoot);
  const prev = Number($("#own-shot-device")?.value);
  const sel = [prev, storedDeviceId()].find((id) => shooters.some((x) => x.id === id)) ?? shooters[0]?.id;
  const shotBtn = (kind) => shooters.length && kind !== "box-2D"
    ? `<button type="button" class="small" data-img="shot" title="${t("Was gerade auf dem Gerät zu sehen ist, als dieses Bild speichern (320 × 200) – nur über Ethernet")}">${t("Bildschirmfoto")}</button>` : "";
  const visible = OWN_KINDS.filter(([kind]) => !/^ss\d$/.test(kind) || media[SCENES[SCENES.indexOf(kind) - 1]] || media[kind]);
  $("#own-images").innerHTML = visible.map(([kind, label]) => `
    <div class="own-image" data-kind="${kind}">
      <div class="thumb">${media[kind] ? `<img alt="">` : `<span class="meta">${t("kein Bild")}</span>`}</div>
      <div class="meta">${t(label)}</div>
      ${media[kind]?.startsWith("ss_") ? `<div class="meta ss-note">${t("von ScreenScraper – wird nicht geteilt")}</div>` : ""}
      <button type="button" class="small" data-img="pick">${t("Wählen …")}</button>
      ${shotBtn(kind)}
      ${media[kind] && OWN_MOVE[kind] ? `<button type="button" class="small" data-img="move" data-to="${OWN_MOVE[kind][0]}"
        title="${t("Liegt dort schon ein Bild, tauschen beide den Platz.")}">${t(OWN_MOVE[kind][1])}</button>` : ""}
      ${media[kind] ? `<button type="button" class="small link danger" data-img="remove">${t("Entfernen")}</button>` : ""}
    </div>`).join("") + (shooters.length > 1 ? `
    <label class="own-shot meta">${t("Bildschirmfoto von")}
      <select id="own-shot-device">${shooters.map((x) =>
        `<option value="${x.id}" ${x.id === sel ? "selected" : ""}>${esc(x.name)}</option>`).join("")}</select>
    </label>` : "");
  for (const [kind] of OWN_KINDS) {
    if (!media[kind]) continue;
    invoke("media_data", { file: media[kind] }).then((url) => {
      const img = $(`#own-images [data-kind="${kind}"] img`);
      if (img) img.src = url;
    }).catch(() => {});
  }
}

// Bilder nach einer Änderung neu aus der Datenbank zeigen (bei mehreren Fassungen die erste).
async function reloadOwnImages() {
  renderOwnImages((await invoke("details", { sha1: ownTarget[0] })).media);
}

function ownValues() {
  const v = Object.fromEntries(OWN_FIELDS.map((f) => [f, $(`#own-${f}`).value]));
  // Ausgeblendete Felder nicht mitspeichern (Genres/Spieler nur bei Spielen, Gruppe/Party/Platz bei anderen Arten).
  if (v.kind === "game") Object.assign(v, { group: "", party: "", place: "" });
  else Object.assign(v, { genres: "", players: "" });
  v.requires = [...document.querySelectorAll("#own-dialog [data-req]:checked")].map((el) => el.dataset.req).join(",");
  return v;
}

async function saveOwn() {
  await invoke("save_own_meta", { sha1s: ownTarget, meta: { ...ownValues(), keep_empty: ownKeepEmpty }, fresh: ownFresh });
  ownSaved = true;
}

$("#own-images").addEventListener("click", async (ev) => {
  const btn = ev.target.closest("button[data-img]");
  if (!btn) return;
  const kind = btn.closest("[data-kind]").dataset.kind;
  if (btn.dataset.img === "shot") {
    await ownShot(btn, kind).catch(showError);
    return;
  }
  if (btn.dataset.img === "move") {
    try {
      if (!ownSaved) await saveOwn();
      await invoke("move_image", { sha1s: ownTarget, from: kind, to: btn.dataset.to });
      await reloadOwnImages();
    } catch (e) {
      showError(e);
    }
    return;
  }
  try {
    let path = null;
    if (btn.dataset.img === "pick") {
      path = await invoke("plugin:dialog|open", { options: {
        multiple: false, title: t("Bild wählen"),
        filters: [{ name: t("Bilder"), extensions: ["png", "jpg", "jpeg", "gif", "webp"] }],
      } });
      if (!path) return;
    }
    // Bilder hängen an den Angaben: Felder vorher speichern.
    if (!ownSaved) await saveOwn();
    await invoke("set_own_image", { sha1s: ownTarget, kind, path });
    await reloadOwnImages();
  } catch (e) {
    showError(e);
  }
});

// Bildschirmfoto direkt im Dialog: Vorschau statt „gespeichert“.
async function ownShot(btn, kind) {
  const deviceId = Number($("#own-shot-device")?.value) || devices.find(canShoot)?.id;
  const dev = devices.find((x) => x.id === deviceId);
  if (!ownSaved) await saveOwn();
  btn.disabled = true;
  setStatus(t("Nehme das Bild von {name} auf …", { name: dev?.name ?? "?" }));
  try {
    await invoke("capture_screen", { deviceId, sha1s: ownTarget, kind, crop: true });
    await reloadOwnImages();
    setStatus(t("Bildschirmfoto gespeichert."));
  } finally {
    btn.disabled = false;
  }
}

$("#own-form").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  try {
    await saveOwn();
    $("#own-dialog").close();
    if (marked.size > 1) {
      marked.clear();
      selectedSha1 = ownTarget[0];
      currentGroup = [];
    }
    await refreshAfterChange();
  } catch (e) {
    showError(e);
  }
});
$("#own-close").addEventListener("click", async () => {
  $("#own-dialog").close();
  if (ownSaved) await refreshAfterChange().catch(showError);
});
$("#own-clear").addEventListener("click", async () => {
  const answer = await invoke("plugin:dialog|message", {
    message: t("Eigene Angaben und Bilder löschen?"), title: t("Eigene Angaben"), kind: "warning",
    buttons: { OkCancelCustom: [t("Löschen"), t("Abbrechen")] },
  });
  if (!confirmed(answer, t("Löschen"))) return;
  try {
    await invoke("clear_meta", { sha1s: ownTarget });
    $("#own-dialog").close();
    await refreshAfterChange();
  } catch (e) {
    showError(e);
  }
});

// ---------------------------------------------------------------- ScreenScraper

let scraperSettings = null;

/** Ist ein ScreenScraper-Zugang eingerichtet? */
function ssReady() {
  const s = scraperSettings;
  return !!s && !!(s.dev_builtin || (s.dev_id && s.has_dev_password)) && !!s.user && s.has_password;
}

async function loadScraperSettings() {
  scraperSettings = await invoke("get_scraper_settings");
  const s = scraperSettings;
  const devOk = s.dev_builtin || (s.dev_id && s.has_dev_password);
  const ready = devOk && s.user && s.has_password;
  $("#scraper-state").textContent = ready
    ? t("Angemeldet als {user}", { user: s.user })
    : !devOk ? t("Entwickler-Kennung fehlt – siehe Einstellungen.") : t("Kein Zugang eingerichtet (freiwillig).");
  $("#btn-scrape-list").disabled = !ready || scraping || scanning;
  // Ohne Zugang (ScreenScraper ist freiwillig) nur der Hinweis; eingeklappt, solange man es nicht selbst aufgeklappt hat.
  $("#ss-buttons").hidden = !ready;
  let folded = null;
  try { folded = localStorage.getItem("fold.scrape"); } catch { /* egal */ }
  if (folded === null) {
    const sec = $("#ss-card");
    sec.classList.toggle("collapsed", !ready);
    sec.querySelector("button.fold").setAttribute("aria-expanded", String(!!ready));
  }
  $("#btn-community-submit").hidden = !s.submit_url;
  $("#community-web").hidden = !communityWebUrl();
  $("#btn-scrape-all").disabled = !ready || scraping || scanning;
}

// Tabs der Einstellungen; der zuletzt benutzte bleibt, bis Breadbin beendet wird.
let settingsTab = "general";
function showSettingsTab(name) {
  settingsTab = name;
  for (const b of $("#settings").querySelectorAll("[data-tab]")) {
    const on = b.dataset.tab === name;
    b.setAttribute("aria-selected", String(on));
    b.tabIndex = on ? 0 : -1;
  }
  for (const p of $("#settings").querySelectorAll("[data-panel]")) p.hidden = p.dataset.panel !== name;
  $("#settings .tab-panels").scrollTop = 0;
}
$("#settings .tabs").addEventListener("click", (ev) => {
  const b = ev.target.closest("[data-tab]");
  if (b) showSettingsTab(b.dataset.tab);
});
$("#settings .tabs").addEventListener("keydown", (ev) => {
  const all = [...$("#settings").querySelectorAll("[data-tab]")];
  const i = all.findIndex((b) => b.dataset.tab === settingsTab);
  const to = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: all.length - 1 }[ev.key];
  if (to === undefined) return;
  ev.preventDefault();
  const b = all[(to + all.length) % all.length];
  showSettingsTab(b.dataset.tab);
  b.focus();
});

function openSettings(tab = settingsTab) {
  const s = scraperSettings;
  $("#ss-user").value = s.user;
  $("#ss-password").value = "";
  $("#ss-password").type = "password";
  $("#ss-show-password").checked = false;
  $("#ss-password").placeholder = s.has_password ? t("gespeichert – nur zum Ändern ausfüllen") : "";
  $("#ui-language").value = storedUiLang();
  $("#search-mode").value = searchOnEnter() ? "enter" : "type";
  $("#ss-language").value = s.language;
  $("#ss-name-fallback").checked = s.name_fallback;
  $("#ss-threads").value = String(s.threads ?? 0);
  $("#keep-awake").checked = s.keep_awake;
  $("#preferred-source").value = s.preferred_source;
  const ownData = s.community_url !== s.default_community_url;
  $("#community-src").value = ownData ? "own" : "std";
  $("#community-url").value = ownData ? s.community_url : "";
  $("#submit-src").value = !s.submit_url ? "off" : s.submit_url === s.default_submit_url ? "std" : "own";
  $("#submit-url").value = $("#submit-src").value === "own" ? s.submit_url : "";
  showServerRows();
  $("#community-systems").querySelectorAll("label").forEach((el) => el.remove());
  $("#community-systems").insertAdjacentHTML("beforeend", platformList.map((p) =>
    `<label class="check"><input type="checkbox" value="${p.id}" ${(s.community_systems ?? ["c64"]).includes(p.id) ? "checked" : ""}> ${esc(p.name)}</label>`).join(""));
  $("#community-auto").checked = s.community_auto;
  $("#update-check").checked = s.update_check;
  $("#auto-title").checked = s.auto_title;
  $("#auto-title-delay").value = String(s.auto_title_delay ?? 25);
  $("#emu-list").innerHTML = "";
  (s.emulators ?? []).forEach((e) => addEmuRow(e.path, e.args));
  $("#kickstart-dir").value = s.kickstart_dir ?? "";
  $("#ss-dev").hidden = s.dev_builtin;
  $("#ss-devid").value = s.dev_id;
  $("#ss-devpassword").value = "";
  $("#ss-devpassword").placeholder = s.has_dev_password ? t("gespeichert – nur zum Ändern ausfüllen") : "";
  $("#ss-softname").textContent = s.softname;
  setResult("", "");
  loadSidDocs().catch(() => { /* nur Anzeige */ });
  showSettingsTab(tab);
  $("#settings").showModal();
}

function setResult(text, cls) {
  const el = $("#ss-result");
  el.textContent = text;
  el.className = `meta ${cls}`;
}

async function saveSettings() {
  await invoke("save_scraper_settings", {
    input: {
      user: $("#ss-user").value,
      password: $("#ss-password").value || null,
      dev_id: scraperSettings.dev_builtin ? null : $("#ss-devid").value,
      dev_password: $("#ss-devpassword").value || null,
      language: $("#ss-language").value,
      name_fallback: $("#ss-name-fallback").checked,
      threads: Number($("#ss-threads").value),
      keep_awake: $("#keep-awake").checked,
      preferred_source: $("#preferred-source").value,
      // Standard bzw. leeres eigenes Feld → eingebaute Adresse (wird nicht gespeichert); „aus“ → leer.
      community_url: ($("#community-src").value === "own" && $("#community-url").value.trim()) || scraperSettings.default_community_url,
      submit_url: { off: "", own: $("#submit-url").value.trim() || scraperSettings.default_submit_url }[$("#submit-src").value]
        ?? scraperSettings.default_submit_url,
      community_auto: $("#community-auto").checked,
      community_systems: [...$("#community-systems").querySelectorAll("input:checked")].map((el) => el.value),
      update_check: $("#update-check").checked,
      auto_title: $("#auto-title").checked,
      auto_title_delay: Number($("#auto-title-delay").value) || 25,
      emulators: emuRows().map((row) => ({
        path: row.querySelector(".emu-path").value.trim(),
        args: row.querySelector(".emu-args").value.trim(),
      })).filter((e) => e.path),
      kickstart_dir: $("#kickstart-dir").value,
    },
  });
  await loadScraperSettings();
  autoCommunityUpdate(); // System neu angehakt: gleich laden
  // Emulator ein- oder ausgeschaltet: Startleiste der offenen Details neu aufbauen.
  if (selectedSha1) await showDetails(selectedSha1);
}

// Adressfeld nur zeigen, wenn „Eigener Server“ gewählt ist
function showServerRows() {
  $("#community-url-row").hidden = $("#community-src").value !== "own";
  $("#submit-url-row").hidden = $("#submit-src").value !== "own";
}
$("#community-src").addEventListener("change", showServerRows);
$("#submit-src").addEventListener("change", showServerRows);

$("#btn-settings").addEventListener("click", () => openSettings());

// Emulatoren: eine Zeile je Programm (Programm, Aufruf, Entfernen); jeder erscheint in den Details als eigenes Ziel.
const MAX_EMULATORS = 8;
const emuRows = () => [...$("#emu-list").querySelectorAll(".emu-row")];
// Gleiche Regel wie emulator::default_args in Rust: Denise bekommt nur die Datei.
const isAmigaEmu = (path) => /(amiberry|winuae|fs-uae|vamiga)[^\\/]*[\\/]?$/i.test(path.trim());
const emuDefaultArgs = (path) => isAmigaEmu(path) ? t("Setzt Breadbin je Spiel selbst; hier nur zusätzliche Optionen") : /(^|[\\/])denise(\.app|\.exe)?[\\/]?$/i.test(path.trim())
  ? "{file}" : (scraperSettings?.default_emulator_args ?? "-autostart {file}");

function addEmuRow(path = "", args = "") {
  if (emuRows().length >= MAX_EMULATORS) {
    showError(t("Höchstens {n} Emulatoren.", { n: MAX_EMULATORS }));
    return null;
  }
  const row = document.createElement("div");
  row.className = "emu-row";
  row.innerHTML = `<div class="emu-line">
      <input class="emu-path" autocomplete="off" spellcheck="false" placeholder="${esc(t("z. B. …/x64sc, …/Denise oder …/C64EMUL8R"))}" aria-label="${esc(t("Programm"))}">
      <button type="button" class="emu-pick">${t("Auswählen …")}</button>
      <button type="button" class="emu-del" title="${esc(t("Diesen Emulator entfernen"))}">✕</button>
    </div>
    <label>${t("Aufruf")} <input class="emu-args" autocomplete="off" spellcheck="false"></label>`;
  const pathIn = row.querySelector(".emu-path"), argsIn = row.querySelector(".emu-args");
  pathIn.value = path;
  argsIn.value = args;
  const syncPlaceholder = () => { argsIn.placeholder = emuDefaultArgs(pathIn.value); };
  syncPlaceholder();
  pathIn.addEventListener("input", syncPlaceholder);
  row.querySelector(".emu-pick").addEventListener("click", async () => {
    const p = await invoke("plugin:dialog|open", { options: { directory: false, multiple: false, title: t("Emulator auswählen (z. B. x64sc, Denise oder C64EMUL8R)") } });
    if (p) { pathIn.value = p; syncPlaceholder(); }
  });
  row.querySelector(".emu-del").addEventListener("click", () => row.remove());
  $("#emu-list").append(row);
  return row;
}

$("#btn-emu-add").addEventListener("click", () => addEmuRow()?.querySelector(".emu-path").focus());
$("#btn-kickstart").addEventListener("click", async () => {
  const dir = await invoke("plugin:dialog|open", { options: { directory: true, multiple: false, title: t("Ordner mit Kickstart-ROMs wählen") } });
  if (dir) $("#kickstart-dir").value = dir;
});
// Übliche Orte absuchen; Neues kommt als weitere Zeile dazu.
$("#btn-emu-find").addEventListener("click", async () => {
  const found = await invoke("find_emulators").catch(() => []);
  if (!found.length) {
    showError(t("Kein Emulator gefunden – bitte VICE (x64sc, vice-emu.sourceforge.io), Denise (deniseemu.sourceforge.io) oder C64EMUL8R (polytricity.itch.io/c64emul8r) selbst auswählen."));
    return;
  }
  const have = new Set(emuRows().map((r) => r.querySelector(".emu-path").value.trim()));
  const fresh = found.filter((f) => !have.has(f));
  const total = fresh.length;
  // Leere Zeilen zuerst füllen
  for (const row of emuRows()) {
    const inp = row.querySelector(".emu-path");
    if (!inp.value.trim() && fresh.length) { inp.value = fresh.shift(); inp.dispatchEvent(new Event("input")); }
  }
  for (const f of [...fresh]) { if (!addEmuRow(f)) break; fresh.shift(); }
  setStatus(t("{n} Emulator(en) gefunden, {m} neu eingetragen – zum Übernehmen speichern.", { n: found.length, m: total - fresh.length }));
});

// ---------------------------------------------------------------- Anleitung und Über

async function openHelp(anchor = "") {
  const body = $("#help-body");
  if (!body.dataset.loaded) {
    try {
      body.innerHTML = await (await fetch(LANG === "de" ? "help.de.html" : "help.en.html")).text();
      body.dataset.loaded = "1";
    } catch (e) {
      body.textContent = String(e);
    }
  }
  $("#help-dialog").showModal();
  if (anchor) body.querySelector(anchor)?.scrollIntoView();
  else body.scrollTop = 0;
}

// Sprungmarken im Inhaltsverzeichnis: im Dialog scrollen statt die Seite zu wechseln.
$("#help-body").addEventListener("click", (ev) => {
  const a = ev.target.closest("a[href^='#']");
  if (!a) return;
  ev.preventDefault();
  $("#help-body").querySelector(a.getAttribute("href"))?.scrollIntoView({ behavior: "smooth" });
});

$("#btn-help").addEventListener("click", () => openHelp().catch(showError));
document.addEventListener("keydown", (ev) => {
  if (ev.key === "F1" || ((ev.metaKey || ev.ctrlKey) && ev.key === "?")) {
    ev.preventDefault();
    openHelp().catch(showError);
  }
});

$("#btn-about").addEventListener("click", async () => {
  try { $("#about-version").textContent = await invoke("plugin:app|version"); } catch { /* bleibt leer */ }
  $("#about-update-msg").textContent = "";
  $("#about-versions").innerHTML = VERSIONS.map((r) =>
    `<h5>${esc(r.v)} <span>${esc(new Date(r.date).toLocaleDateString(LOCALE))}</span></h5>`
    + `<ul>${(LANG === "en" ? r.en : r.de).map((x) => `<li>${esc(x)}</li>`).join("")}</ul>`).join("");
  $("#about-dialog").showModal();
});
// Sofort nachsehen, ohne die Sperre der Prüfung beim Start.
$("#about-update").addEventListener("click", async (ev) => {
  const btn = ev.currentTarget, msg = $("#about-update-msg");
  btn.disabled = true;
  msg.textContent = t("Sehe nach …");
  try {
    const info = await invoke("check_update", { force: true });
    showUpdate(info);
    msg.textContent = info
      ? t("Breadbin {v} ist da – unten in der Statuszeile auf den Hinweis klicken.", { v: info.version })
      : t("Du hast die neueste Fassung.");
  } catch (e) {
    msg.textContent = t("Nachsehen fehlgeschlagen: {e}", { e: String(e) });
  } finally {
    btn.disabled = false;
  }
});
$("#about-dialog").addEventListener("click", (ev) => {
  const a = ev.target.closest("a[data-url]");
  if (!a) return;
  ev.preventDefault();
  invoke("plugin:opener|open_url", { url: a.dataset.url }).catch(showError);
});
$("#about-backup").addEventListener("click", async () => {
  try {
    const day = new Date().toISOString().slice(0, 10);
    const path = await invoke("plugin:dialog|save", { options: { defaultPath: `Breadbin-Sicherung-${day}.zip`, filters: [{ name: "ZIP", extensions: ["zip"] }] } });
    if (!path) return;
    setStatus(t("Sichere die Bibliothek …"));
    const r = await invoke("backup_library", { path });
    setStatus(t("Bibliothek gesichert: {n} Bilder, {size}.", { n: nf(r.images), size: fmtSize(r.bytes) }));
  } catch (e) { showError(e); }
});

// Fragt vor dem Zurückspielen nach. Ergebnis: null = abgebrochen, sonst ob die Geräte dieses Rechners bleiben.
function askRestore() {
  const dlg = $("#restore-dialog");
  // Ohne eigene Geräte gibt es nichts zu behalten, dann kommen sie aus der Sicherung.
  $("#restore-devices").hidden = !devices.length;
  $("#restore-keep").checked = devices.length > 0;
  $("#restore-names").textContent = devices.map((d) => d.name).join(", ");
  dlg.returnValue = "";
  dlg.showModal();
  return new Promise((resolve) => {
    dlg.onclose = () => resolve(dlg.returnValue === "ok" ? devices.length > 0 && $("#restore-keep").checked : null);
  });
}

// Gemerkte Ziele (Starten, SID) sind Gerätenummern. Die können sich beim Zurückspielen ändern, also auf dasselbe
// Gerät umschreiben oder vergessen, wenn es nicht mehr da ist.
function remapTargets(before, after) {
  for (const key of ["launchDevice", "sidTarget"]) {
    try {
      const old = before.find((d) => String(d.id) === localStorage.getItem(key));
      if (!old) continue;
      const now = after.find((d) => d.host === old.host && d.kind === old.kind);
      if (now) localStorage.setItem(key, String(now.id));
      else localStorage.removeItem(key);
    } catch { /* egal */ }
  }
}

$("#about-restore").addEventListener("click", async () => {
  try {
    const path = await invoke("plugin:dialog|open", { options: { filters: [{ name: "ZIP", extensions: ["zip"] }] } });
    if (!path) return;
    const keepDevices = await askRestore();
    if (keepDevices === null) return;
    setStatus(t("Spiele die Sicherung zurück …"));
    const before = devices;
    const n = await invoke("restore_library", { path, keepDevices });
    remapTargets(before, await invoke("list_devices"));
    await invoke("plugin:dialog|message", { message: t("Sicherung zurückgespielt ({n} Bilder). Breadbin lädt die Ansicht neu.", { n: nf(n) }), title: t("Sicherung zurückspielen"), kind: "info" });
    location.reload();
  } catch (e) { showError(e); }
});

$("#about-data").addEventListener("click", async () => {
  try {
    await invoke("plugin:opener|reveal_item_in_dir", { paths: [await invoke("data_path")] });
  } catch (e) {
    showError(e);
  }
});
$("#about-help").addEventListener("click", () => {
  $("#about-dialog").close();
  openHelp().catch(showError);
});
document.querySelectorAll(".open-settings").forEach((b) => b.addEventListener("click", () => openSettings(b.dataset.settingsTab)));
$("#ss-show-password").addEventListener("change", (ev) => {
  $("#ss-password").type = ev.target.checked ? "text" : "password";
});
$("#ss-close").addEventListener("click", () => $("#settings").close());
$("#ss-save").addEventListener("click", async () => {
  try {
    await saveSettings();
    try { localStorage.setItem("searchMode", $("#search-mode").value); } catch { /* egal */ }
    $("#settings").close();
    // Neue Sprache: Seite neu laden, damit alle Texte wechseln.
    if (setUiLang($("#ui-language").value)) location.reload();
  } catch (e) {
    setResult(String(e), "bad");
  }
});
$("#ss-test").addEventListener("click", async () => {
  setResult(t("Prüfe …"), "");
  try {
    await saveSettings();
    const u = await invoke("test_scraper");
    setResult(t("Zugang in Ordnung. Heute {today} von {max} Abfragen genutzt, {threads} gleichzeitig erlaubt.",
      { today: nf(u.requests_today), max: nf(u.max_requests_per_day), threads: u.max_threads }), "ok");
  } catch (e) {
    setResult(String(e), "bad");
  }
});
$("#settings").addEventListener("click", (ev) => {
  const a = ev.target.closest("a[data-url]");
  if (!a) return;
  ev.preventDefault();
  invoke("plugin:opener|open_url", { url: a.dataset.url }).catch(showError);
});

async function startScrape({ sha1s = null, force = false, retryNotfound = false } = {}) {
  await invoke("start_scrape", { sha1s, force, retryNotfound });
  scraping = true;
  $("#btn-cancel").hidden = false;
  setStatus(t("Abruf startet …"));
  await loadScraperSettings();
}

$("#btn-scrape-list").addEventListener("click", () => {
  if (!lastRows.length) return;
  startScrape({ sha1s: lastRows.flatMap((r) => r.variants) }).catch(showError);
});
$("#btn-scrape-all").addEventListener("click", () => startScrape({}).catch(showError));

listen("scrape-progress", async ({ payload: ev }) => {
  const p = ev.progress;
  if (!ev.finished) {
    setStatus(t("ScreenScraper: {done} von {total} – {found} gefunden, {notfound} nicht gefunden – {current}",
      { done: nf(p.done), total: nf(p.total), found: nf(p.found), notfound: nf(p.not_found), current: p.current })
      + (p.threads > 1 ? t(" · {n} gleichzeitig", { n: p.threads }) : ""));
    $("#ss-progress-text").textContent = t("Läuft: {done} von {total} – {found} gefunden", { done: nf(p.done), total: nf(p.total), found: nf(p.found) });
    if (p.total) $("#ss-bar").style.width = `${(p.done / p.total) * 100}%`;
    // Fehler schon während des Abrufs einsehbar (setStatus blendet den Knopf sonst jedes Mal aus).
    if (p.errors.length) showErrorsButton(t("Fehler beim Abruf von ScreenScraper"), p.errors);
    return;
  }
  loadStats().catch(() => {});
  scraping = false;
  $("#btn-cancel").hidden = true;
  await loadScraperSettings();
  if (ev.error) {
    showError(ev.error);
    return;
  }
  const parts = [t("{n} gefunden", { n: nf(p.found) }), t("{n} nicht gefunden", { n: nf(p.not_found) })];
  if (p.errors.length) parts.push(t("{n} Fehler", { n: p.errors.length }));
  const end = p.cancelled ? t("abgebrochen") : p.stopped ? t("angehalten") : t("fertig");
  setStatus(t("ScreenScraper {end}: {parts}{rest}", { end, parts: parts.join(", "), rest: p.total === 0 ? t(" (nichts offen)") : "" }));
  // Erst die Meldung (sie setzt die Statuszeile), dann den Knopf, sonst blendet die Meldung ihn aus.
  if (p.stopped) showError(p.stopped);
  if (p.errors.length) showErrorsButton(t("Fehler beim Abruf von ScreenScraper"), p.errors);
  await refreshAfterChange();
});

// ---------------------------------------------------------------- Ultimate-Geräte

function storedDeviceId() {
  try { return Number(localStorage.getItem("launchDevice")) || null; } catch { return null; }
}

async function loadDevices() {
  devices = await invoke("list_devices");
  const ul = $("#devices");
  ul.innerHTML = devices.length ? devices.map((d) => `
    <li data-id="${d.id}" class="row">
      <div class="row-main" title="${esc(t("Startordner: {dir}", { dir: d.upload_dir }))}">
        <div class="label dev-label"><button class="dev-dot" data-status title="${t("prüfe …")}" aria-label="${t("Status neu prüfen")}"></button><span class="dev-name">${esc(d.name)}</span><button class="hint-mark" data-hints hidden aria-label="${t("Hinweise zum Gerät")}">⚠</button><span class="target-mark" data-target hidden title="${t("Startziel: „Starten“ startet Spiele hier")}">▶</span></div>
        <div class="meta">${esc(d.host)} · ${esc(d.product)}<span data-fw></span></div>
      </div>
      <button data-act="wake" class="small icon" hidden title="${t("Einschalten")}" aria-label="${t("Einschalten")}">⏻</button>
      <button data-act="stop" class="small icon" hidden title="${t("Spiel beenden (Reset)")}" aria-label="${t("Spiel beenden (Reset)")}">■</button>
      ${isTr(d) ? "" : `<button data-act="relocate" data-quick class="small" hidden title="${t("Das Gerät im Netz suchen – etwa wenn der Router ihm eine neue IP-Adresse gegeben hat")}">${t("Neu suchen")}</button>`}
      <details class="row-menu">
        <summary title="${t("Weitere Aktionen")}" aria-label="${t("Weitere Aktionen")}">⋯</summary>
        <div class="menu">
          <div class="meta menu-info">${esc(t("Startordner: {dir}", { dir: d.upload_dir }))}</div>
          ${isTr(d) ? "" : `<button data-act="saves" class="strong" title="${t("Disketten, die ein Spiel im Startordner verändert hat (Spielstände), auf den Rechner holen")}">${t("Spielstände holen …")}</button>`}
          <button data-act="target" title="${t("„Starten“ in den Details startet Spiele auf diesem Gerät")}">${t("Als Startziel verwenden")}</button>
          <button data-act="off" hidden>${t("Ausschalten")}</button>
          ${isTr(d) ? "" : `<button data-act="relocate" title="${t("Das Gerät im Netz suchen – etwa wenn der Router ihm eine neue IP-Adresse gegeben hat")}">${t("Neu suchen")}</button>`}
          <button data-act="folder">${t("Ordner als Quelle")}</button>
          <button data-act="edit">${t("Bearbeiten")}</button>
          <button data-act="clean" title="${t("Dateien löschen, die Breadbin zum Starten in den Startordner kopiert hat")}">${t("Startordner leeren")}</button>
          <button data-act="remove" class="danger">${t("Entfernen")}</button>
        </div>
      </details>
    </li>`).join("")
    : `<li class="empty">${t("Noch kein Gerät. Mit „+ Gerät“ einen Ultimate, BMC64, BMX oder TeensyROM im Netzwerk hinzufügen, um Spiele dort zu starten.")}</li>`;
  updateDevicesCount();
  markLaunchTarget();
  if (typeof injectDevicePluginActions === "function") injectDevicePluginActions();
  devices.forEach((d) => refreshDeviceStatus(d.id));
  lastDeviceRefresh = Date.now();
}

const deviceStatus = {};
let lastDeviceRefresh = 0;

// Zähler am Abschnitt: „2/6 an“; solange noch geprüft wird, nur die Anzahl.
function updateDevicesCount() {
  const el = $("#devices-count");
  if (!devices.length) { el.textContent = ""; el.title = ""; return; }
  const known = devices.filter((d) => deviceStatus[d.id]);
  const on = known.filter((d) => deviceStatus[d.id].online).length;
  el.textContent = known.length === devices.length ? t("{on}/{n} an", { on: nf(on), n: nf(devices.length) }) : nf(devices.length);
  el.title = t("{n} Geräte, davon {on} eingeschaltet", { n: nf(devices.length), on: nf(on) });
}

// Startziel (gemerkt beim Starten oder über „Als Startziel verwenden“) in der Gerätezeile zeigen.
function markLaunchTarget() {
  let v = null;
  try { v = localStorage.getItem("launchDevice"); } catch { /* egal */ }
  // Ohne gemerktes Ziel nimmt die Auswahl in den Details das erste Gerät.
  const id = v === null ? devices[0]?.id : Number(v) || null;
  document.querySelectorAll("#devices li.row").forEach((li) => {
    const on = Number(li.dataset.id) === id;
    li.classList.toggle("target", on);
    li.querySelector("[data-target]").hidden = !on;
  });
}

function setLaunchTarget(value) {
  try { localStorage.setItem("launchDevice", String(value)); } catch { /* egal */ }
  markLaunchTarget();
  const sel = document.querySelector("#details #launch-device");
  if (sel && [...sel.options].some((o) => o.value === String(value))) {
    sel.value = String(value);
    sel.dispatchEvent(new Event("change"));
  }
}

// Status nachladen, ohne die Liste neu aufzubauen (Knöpfe passend ein-/ausblenden).
async function refreshDeviceStatus(id) {
  const li = $(`#devices li[data-id="${id}"]`);
  if (!li) return null;
  const el = li.querySelector("[data-status]");
  el.className = "dev-dot";
  el.title = t("prüfe …");
  try {
    const st = await invoke("device_status", { id });
    deviceStatus[id] = st;
    el.className = `dev-dot ${st.online ? "on" : "off"}`;
    // Nicht erreichbar: vielleicht hat der Router eine neue Adresse vergeben – „Neu suchen“ findet es wieder.
    el.title = (st.online ? t("an") : `${t("aus")} – ${t("Nicht erreichbar. Neue IP-Adresse? „Neu suchen“ findet das Gerät wieder und übernimmt die Adresse.")}`)
      + "\n" + t("Klicken: Status neu prüfen");
    // In der Zeile nur der wichtigste Knopf: an = Spiel beenden, aus = Einschalten (sonst Neu suchen).
    li.querySelector("[data-act=wake]").hidden = st.online || !st.can_wake;
    li.querySelector("[data-act=off]").hidden = !st.online || !st.can_power_off;
    li.querySelector("[data-act=stop]").hidden = !st.online;
    const relocate = li.querySelector("[data-act=relocate][data-quick]");
    if (relocate) relocate.hidden = st.online || st.can_wake;
    li.querySelector("[data-fw]").textContent = st.firmware ? ` · ${t("Firmware {v}", { v: st.firmware })}` : "";
    const hints = li.querySelector("[data-hints]");
    hints.hidden = !st.hints?.length;
    hints.title = [...(st.hints ?? []), t("Klicken: Hinweis anzeigen")].join("\n\n");
    return st;
  } catch {
    el.title = t("unbekannt");
    return null;
  } finally {
    updateDevicesCount();
  }
}

// Gerätestatus auffrischen, wenn das Fenster wieder nach vorn kommt (höchstens alle 30 s).
function refreshAllDevices(force) {
  if (!force && Date.now() - lastDeviceRefresh < 30000) return;
  lastDeviceRefresh = Date.now();
  devices.forEach((d) => refreshDeviceStatus(d.id));
}
window.addEventListener("focus", () => refreshAllDevices(false));
document.addEventListener("visibilitychange", () => { if (!document.hidden) refreshAllDevices(false); });

async function wakeDevice(dev) {
  setStatus(t("Schalte {name} ein …", { name: dev.name }));
  const secs = await invoke("wake_device", { id: dev.id });
  setStatus(t("{name} ist nach {secs} s eingeschaltet.", { name: dev.name, secs: secs.toFixed(0) }));
  await refreshDeviceStatus(dev.id);
}

let editingDevice = null;

function setDevResult(text, cls) {
  $("#dev-result").textContent = text;
  $("#dev-result").className = `meta ${cls}`;
}

function fillDrives(listSel, drives) {
  $(listSel).innerHTML = drives.map((d) => `<option value="/${esc(d)}/">`).join("");
}

function openDeviceDialog(dev) {
  editingDevice = dev ? { ...dev } : { id: 0, name: "", host: "", product: "", upload_dir: "", wifi_mac: "", kind: "ultimate" };
  $("#dev-found").innerHTML = "";
  $("#dev-title").textContent = dev ? t("Gerät bearbeiten") : t("Gerät hinzufügen");
  $("#dev-host").value = editingDevice.host;
  $("#dev-password").value = "";
  $("#dev-name").value = editingDevice.name;
  $("#dev-upload").value = editingDevice.upload_dir;
  $("#dev-kind").value = editingDevice.kind || "ultimate";
  setDevResult("", "");
  $("#device-dialog").showModal();
}

$("#btn-add-device").addEventListener("click", () => openDeviceDialog(null));
$("#dev-close").addEventListener("click", () => $("#device-dialog").close());
$("#dev-discover").addEventListener("click", async () => {
  const ul = $("#dev-found");
  ul.innerHTML = `<li class="meta">${t("Suche im Netz … (einige Sekunden)")}</li>`;
  try {
    const before = new Map(devices.map((d) => [d.id, d.host]));
    const found = await invoke("discover_devices");
    // Die Suche zieht eingetragene Geräte unter neuer Adresse selbst um: Liste neu laden und melden.
    await loadDevices();
    const moved = devices.filter((d) => before.has(d.id) && before.get(d.id) !== d.host);
    if (moved.length) {
      await loadSources();
      setStatus(moved.map((d) => t("„{name}“ hat eine neue Adresse: {host} – übernommen.", { name: d.name, host: d.host })).join(" "));
    }
    const known = new Set(devices.map((d) => d.host));
    // Ein Gerät mit LAN und WLAN kann unter der anderen Adresse eingetragen sein.
    const knownAs = (f) => [f.host, ...(f.other_hosts ?? [])].find((h) => known.has(h));
    ul.innerHTML = found.length ? found.map((f, i) => `
      <li data-i="${i}"><strong>${esc(f.product)}</strong> – ${esc(f.host)}${f.firmware ? t(", Firmware {fw}", { fw: esc(f.firmware) }) : ""}
        ${f.other_hosts?.length ? `<span class="meta">${t("(auch {hosts})", { hosts: esc(f.other_hosts.join(", ")) })}</span>` : ""}
        ${knownAs(f) === f.host ? `<span class="meta">${t("(schon eingetragen)")}</span>`
          : knownAs(f) ? `<span class="meta">${t("(schon eingetragen als {host})", { host: esc(knownAs(f)) })}</span>` : ""}</li>`).join("")
      : `<li class="meta">${t("Kein eingeschaltetes Gerät gefunden. Geräte mit Netzwerk-Passwort antworten der Suche nicht.")}</li>`;
    ul.querySelectorAll("li[data-i]").forEach((li) => li.addEventListener("click", () => {
      const f = found[Number(li.dataset.i)];
      $("#dev-host").value = f.host;
      if (!$("#dev-name").value) $("#dev-name").value = f.product;
      editingDevice.wifi_mac = f.wifi_mac;
      editingDevice.kind = f.kind ?? "ultimate";
      $("#dev-kind").value = editingDevice.kind;
      $("#dev-probe").click();
    }));
  } catch (e) {
    ul.innerHTML = `<li class="meta">${esc(e)}</li>`;
  }
});
$("#dev-probe").addEventListener("click", async () => {
  const host = $("#dev-host").value.trim();
  if (!host) return setDevResult(t("Bitte die Adresse eintragen."), "bad");
  setDevResult(t("Verbinde …"), "");
  try {
    const info = await invoke("probe_device", { host, password: $("#dev-password").value || null });
    editingDevice.product = info.product;
    editingDevice.kind = info.kind ?? "ultimate";
    $("#dev-kind").value = editingDevice.kind;
    if (info.wifi_mac) editingDevice.wifi_mac = info.wifi_mac;
    if (!$("#dev-name").value) $("#dev-name").value = info.product;
    fillDrives("#dev-drives", info.drives);
    if (!$("#dev-upload").value) {
      // TeensyROM: SD zuerst – große Module (über 850 KB) startet er nur von dort.
      // BMX: nur Ordner unter disks/, tapes/, carts/ eines Laufwerks; USER, wenn eingebunden, sonst SYS.
      const usb = isTr(info) ? (info.drives.find((d) => d === "SD") ?? info.drives[0] ?? "SD")
        : isBmx(info) ? (info.drives.includes("USER") ? "USER" : "SYS")
        : info.drives.find((d) => d.toUpperCase().startsWith("USB")) ?? info.drives.find((d) => d === "SD") ?? "USB0";
      $("#dev-upload").value = isBmx(info) ? `/${usb}/disks/Breadbin` : `/${usb}/Breadbin`;
    }
    setDevResult(t("Gefunden: {product}{fw}. Laufwerke: {drives}.", {
      product: info.product, fw: info.firmware ? t(", Firmware {fw}", { fw: info.firmware }) : "",
      drives: info.drives.join(", ") || t("keine"),
    }) + (isTr(info) ? " " + t("TeensyROM: bitte Firmware ab 0.9 verwenden.") : ""), "ok");
  } catch (e) {
    setDevResult(String(e), "bad");
  }
});
$("#dev-save").addEventListener("click", async () => {
  try {
    editingDevice.kind = $("#dev-kind").value || "ultimate";
    const sd = isBmc(editingDevice) || isTr(editingDevice);
    const device = { ...editingDevice, host: $("#dev-host").value.trim(), name: $("#dev-name").value.trim(),
      upload_dir: $("#dev-upload").value.trim() || (isBmx(editingDevice) ? "/SYS/disks/Breadbin" : sd ? "/SD/Breadbin" : "/USB0/Breadbin"),
      product: editingDevice.product || (isBmc(editingDevice) ? "BMC64" : isBmx(editingDevice) ? "BMX" : isTr(editingDevice) ? "TeensyROM" : "Ultimate") };
    await invoke("save_device", { device, password: $("#dev-password").value || null });
    $("#device-dialog").close();
    await loadDevices();
    if (selectedSha1) await showDetails(selectedSha1);
  } catch (e) {
    setDevResult(String(e), "bad");
  }
});

let folderDevice = null;

$("#devices").addEventListener("click", async (ev) => {
  const mark = ev.target.closest("button[data-hints]");
  if (mark) {
    const dev = devices.find((d) => d.id === Number(mark.closest("li").dataset.id));
    const hints = deviceStatus[dev?.id]?.hints ?? [];
    if (hints.length) {
      invoke("plugin:dialog|message", { message: hints.join("\n\n"), title: t("Hinweise zu {name}", { name: dev.name }), kind: "warning" })
        .catch(showError);
    }
    return;
  }
  const dot = ev.target.closest("button[data-status]");
  if (dot) {
    refreshDeviceStatus(Number(dot.closest("li").dataset.id));
    return;
  }
  const btn = ev.target.closest("button[data-act]");
  if (!btn) return;
  const dev = devices.find((d) => d.id === Number(btn.closest("li").dataset.id));
  btn.closest("details")?.removeAttribute("open");
  try {
    if (btn.dataset.act === "wake") {
      btn.disabled = true;
      await wakeDevice(dev).finally(() => { btn.disabled = false; });
    } else if (btn.dataset.act === "relocate") {
      btn.disabled = true;
      setStatus(t("Suche {name} im Netz …", { name: dev.name }));
      const host = await invoke("relocate_device", { id: dev.id }).finally(() => { btn.disabled = false; });
      if (host === null) {
        setStatus(t("{name} nicht gefunden – ist es eingeschaltet und im selben Netz?", { name: dev.name }));
      } else if (host === dev.host) {
        setStatus(t("{name} ist unter {host} wieder erreichbar.", { name: dev.name, host }));
        await refreshDeviceStatus(dev.id);
      } else {
        setStatus(t("„{name}“ hat eine neue Adresse: {host} – übernommen.", { name: dev.name, host }));
        await loadDevices();
        await loadSources();
      }
    } else if (btn.dataset.act === "stop") {
      btn.disabled = true;
      setStatus(t("Beende das Spiel auf {name} …", { name: dev.name }));
      await invoke("stop_game", { id: dev.id }).finally(() => { btn.disabled = false; });
      setStatus(t("{name}: zurückgesetzt.", { name: dev.name }));
    } else if (btn.dataset.act === "off") {
      btn.disabled = true;
      setStatus(t("Schalte {name} aus …", { name: dev.name }));
      const r = await invoke("power_off_device", { id: dev.id }).finally(() => { btn.disabled = false; });
      setStatus(r === "Off" ? t("{name} ist ausgeschaltet.", { name: dev.name })
        : t("{name}: Befehl angenommen, Gerät antwortet aber noch.", { name: dev.name }));
      await refreshDeviceStatus(dev.id);
    } else if (btn.dataset.act === "clean") {
      const answer = await invoke("plugin:dialog|message", {
        message: t("Im Startordner {dir} auf „{name}“ die Dateien löschen, die Breadbin dort zum Starten abgelegt hat? Andere Dateien bleiben erhalten, ebenso Disketten mit Spielstand, bis du sie zurückholst.",
          { dir: dev.upload_dir, name: dev.name }),
        title: t("Startordner leeren"), kind: "warning", buttons: { OkCancelCustom: [t("Löschen"), t("Abbrechen")] },
      });
      if (!confirmed(answer, t("Löschen"))) return;
      const [deleted, kept] = await invoke("clean_upload_dir", { id: dev.id });
      setStatus(t("{name}: {n} Dateien gelöscht{kept}.",
        { name: dev.name, n: deleted, kept: kept ? t(", {n} Dateien behalten (fremde oder mit Spielstand)", { n: kept }) : "" }));
    } else if (btn.dataset.act === "saves") {
      await fetchSaves(dev);
    } else if (btn.dataset.act === "target") {
      setLaunchTarget(dev.id);
      setStatus(t("Startziel: {name}", { name: dev.name }));
    } else if (btn.dataset.act === "edit") {
      openDeviceDialog(dev);
    } else if (btn.dataset.act === "folder") {
      folderDevice = dev;
      $("#folder-device").textContent = `${dev.name} (${dev.host})`;
      $("#folder-path").value = "/";
      $("#folder-games").checked = true;
      $("#folder-sids").checked = false;
      $("#folder-dialog").showModal();
      browseFolder("/");
    } else if (btn.dataset.act === "remove") {
      const answer = await invoke("plugin:dialog|message", {
        message: t("Gerät „{name}“ entfernen? Ordner-Quellen auf dem Gerät bleiben erhalten.", { name: dev.name }),
        title: t("Gerät entfernen"), kind: "warning", buttons: { OkCancelCustom: [t("Entfernen"), t("Abbrechen")] },
      });
      if (!confirmed(answer, t("Entfernen"))) return;
      await invoke("remove_device", { id: dev.id });
      await loadDevices();
      if (selectedSha1) await showDetails(selectedSha1);
    }
  } catch (e) {
    showError(e);
  }
});

$("#folder-close").addEventListener("click", () => $("#folder-dialog").close());

// Ordner auf dem Gerät durchklicken; der gewählte Pfad landet im Eingabefeld.
async function browseFolder(path) {
  $("#folder-path").value = path;
  const parts = path.split("/").filter(Boolean);
  $("#folder-crumbs").innerHTML = [`<button data-path="/">${t("Gerät")}</button>`,
    ...parts.map((p, i) => `/ <button data-path="/${esc(parts.slice(0, i + 1).join("/"))}">${esc(p)}</button>`)].join(" ");
  const ul = $("#folder-list");
  ul.innerHTML = `<li class="meta">${t("Lese Ordner …")}</li>`;
  try {
    const dirs = await invoke("list_device_dirs", { deviceId: folderDevice.id, path });
    if ($("#folder-path").value !== path) return; // inzwischen weitergeklickt
    ul.innerHTML = dirs.length
      ? dirs.map((d) => `<li data-name="${esc(d)}">📁 ${esc(d)}</li>`).join("")
      : `<li class="meta">${t("Keine Unterordner.")}</li>`;
  } catch (e) {
    ul.innerHTML = `<li class="meta">${esc(e)}</li>`;
  }
}

$("#folder-list").addEventListener("click", (ev) => {
  const li = ev.target.closest("li[data-name]");
  if (!li) return;
  const base = $("#folder-path").value.replace(/\/+$/, "");
  browseFolder(`${base}/${li.dataset.name}`);
});
$("#folder-crumbs").addEventListener("click", (ev) => {
  const b = ev.target.closest("button[data-path]");
  if (b) browseFolder(b.dataset.path);
});
$("#folder-add").addEventListener("click", async () => {
  const path = $("#folder-path").value.trim();
  if (!path || path === "/") return showError(t("Bitte einen Ordner auf einem Laufwerk wählen, z. B. /USB0/Spiele."));
  try {
    const games = $("#folder-games").checked;
    const sids = $("#folder-sids").checked;
    if (!games && !sids) return showError(t("Bitte „Spiele“, „SID-Musik“ oder beides wählen."));
    const id = await invoke("add_device_folder", { deviceId: folderDevice.id, path, quick: $("#folder-quick").checked });
    if (games) await invoke("set_source_platform", { id, platform: $("#folder-platform").value });
    await setSourceKinds(id, games, sids);
    $("#folder-dialog").close();
    await loadSources();
    await startScan([id]);
  } catch (e) {
    showError(e);
  }
});

const DISK_FORMATS = ["D64", "D71", "D81", "G64"];

// Diskettenreihen eines zusammengefassten Spiels: gleiche Reihe, verschiedene Seiten, sortiert.
function diskSets(variants) {
  const sets = new Map();
  for (const v of variants) {
    if (!v.disk_set || !v.disk) continue;
    if (!sets.has(v.disk_set)) sets.set(v.disk_set, []);
    sets.get(v.disk_set).push(v);
  }
  return [...sets.values()].filter((l) => l.length > 1)
    .map((l) => l.sort((a, b) => a.disk.localeCompare(b.disk, undefined, { numeric: true })));
}

function disksHtml(variants) {
  const sets = diskSets(variants);
  if (!sets.length) return "";
  const canRun = devicesFor(variants[0]).length > 0 || emusFor(variants[0]).length > 0;
  return `<h4>${t("Disketten")}</h4>${sets.map((set) => `
    <ol class="disk-set">${set.map((v, i) => `
      <li>
        <span class="disk-no">${esc(/^[A-Z]$/.test(v.disk) && !v.disk_set.startsWith("dir:") ? t("Seite {s}", { s: v.disk }) : t("Disk {s}", { s: v.disk }))}</span>
        <span class="v-title" title="${esc(v.title)}">${esc(v.title)} <span class="badge">${esc(v.format)}</span></span>
        ${canRun && i === 0 ? `<button class="small primary" data-start="${v.sha1}" title="${t("Ab dieser Disk starten – beendet, was gerade auf dem C64 läuft")}">${t("Starten")}</button>` : ""}
        ${canInsertRow(v) ? `<button class="small" data-insert="${v.sha1}" title="${t("In Laufwerk A einlegen, ohne Neustart – für den Diskwechsel im laufenden Spiel")}">${t("Einlegen")}</button>` : ""}
      </li>`).join("")}</ol>`).join("")}`;
}

// Bildschirmfotos können Ultimate 64 und C64 Ultimate (Videostrom) und BMX (Remote API), nicht das
// 1541 Ultimate II+, BMC64 und TeensyROM.
const isBmc = (d) => d?.kind === "bmc64";
const isTr = (d) => d?.kind === "teensyrom";
const isBmx = (d) => d?.kind === "bmx";
// Steck-Ultimates melden „Ultimate II“, „Ultimate II+“, „Ultimate II+L“; die Ultimate 64 „Ultimate 64(-II)“.
const isCartUltimate = (d) => { const p = (d?.product || "").replace(/-/g, " "); return /1541/i.test(p) || (/ultimate ii/i.test(p) && !/64/.test(p)); };
// BMC64 liefert Bildschirmfotos ab 5.6.1. Bekannte ältere Fassung → kein Knopf; unbekannte Fassung → Knopf
// (meldet beim Klick, falls zu alt), aber kein automatisches Titelbild.
const bmcVersion = (d) => (deviceStatus[d.id]?.firmware ?? "").split(/\D+/).filter(Boolean).map(Number);
const bmcShoots = (d) => {
  const [a = 0, b = 0, c = 0] = bmcVersion(d);
  return a * 1e6 + b * 1e3 + c >= 5006001;
};
const canShoot = (d) => !!d && !isTr(d) && !isCartUltimate(d)
  && (!isBmc(d) || !bmcVersion(d).length || bmcShoots(d));

// Emulatoren auf dem Rechner (Einstellungen) – jeder erscheint als eigener Eintrag in der Geräteauswahl
// („emu:0“, „emu:1“ …; ältere Fassungen merkten sich nur „emu“ = der erste).
const emulators = () => scraperSettings?.emulators ?? [];
const hasEmu = () => emulators().length > 0;
const isEmuTarget = (v) => typeof v === "string" && /^emu(:\d+)?$/.test(v);
const emuIndex = (v) => Number(String(v).split(":")[1] ?? 0);
const emuAt = (v) => emulators()[emuIndex(v)];
// Bildschirmfotos nur aus VICE (über den Monitor).
const isViceTarget = (v) => isEmuTarget(v) && emuAt(v)?.family === "vice";
const hasViceEmu = () => emulators().some((e) => e.family === "vice");
// Einlegen geht außer in VICE auch in C64EMUL8R (ein zweiter Aufruf gibt die Diskette ans offene Fenster).
const canInsertEmu = (e) => e?.family === "vice" || e?.family === "c64emul8r";
const hasInsertEmu = () => emulators().some(canInsertEmu);
// Andere Systeme als der C64 starten nur in einem Emulator, der sie kennt (VICE). `i` bleibt die Nummer in der Liste.
const emusFor = (r) => emulators().map((e, i) => [e, i]).filter(([e]) => (e.platforms ?? ["c64"]).includes(r?.platform || "c64"));
// C16/Plus4- und VC20-Spiele startet auch ein BMC64, er schaltet dafür um (Plus/4-Module nur in VICE).
const devicesFor = (r) => (isC64(r) ? devices
  : (r?.platform === "vc20" || (r?.platform === "c16" && r.format !== "CRT")) ? devices.filter((d) => d.kind === "bmc64") : []);
const canInsertRow = (r) => devicesFor(r).length > 0 || emusFor(r).some(([e]) => canInsertEmu(e));
const emuLabel = (e, i) => {
  const same = emulators().filter((x) => x.name === e.name).length > 1;
  return t("{name} (Emulator)", { name: same ? `${e.name} ${i + 1}` : e.name });
};

function storedTarget() {
  let v = null;
  try { v = localStorage.getItem("launchDevice"); } catch { /* egal */ }
  if (isEmuTarget(v) && emuAt(v)) return `emu:${emuIndex(v)}`;
  return storedDeviceId();
}

// Knöpfe, die nur mit einem Gerät gehen, beim Wechsel auf den Emulator ausblenden (und umgekehrt).
// BMC64 kann ab 5.5.4 einlegen (ältere melden das beim Klick), Bildschirmfotos ab 5.6.1; TAP starten BMC64 und BMX.
// TeensyROM lädt nur einzelne Dateien: kein Einlegen, keine Spielstände, kein Bildschirmfoto.
// BMX kann einlegen, Bildschirmfotos und TAP.
function syncLaunchTarget(pane) {
  const value = pane.querySelector("#launch-device")?.value;
  const emu = isEmuTarget(value);
  const dev = devices.find((d) => String(d.id) === value);
  pane.querySelectorAll(".dev-only").forEach((el) => { el.hidden = emu; });
  pane.querySelectorAll(".emu-only").forEach((el) => { el.hidden = !emu; });
  const vice = isViceTarget(value);
  pane.querySelectorAll("[data-insert], #btn-insert").forEach((el) => { el.hidden = emu ? !canInsertEmu(emuAt(value)) : isTr(dev); });
  pane.querySelectorAll("#btn-saves").forEach((el) => { el.hidden = emu || isTr(dev); });
  const shot = pane.querySelector("#btn-shot");
  if (shot) shot.hidden = emu ? !vice : !canShoot(dev);
  pane.querySelectorAll(".ult-only").forEach((el) => { el.hidden = emu || isBmc(dev) || isTr(dev) || isBmx(dev); });
  pane.querySelectorAll(".bmx-only").forEach((el) => { el.hidden = emu || !isBmx(dev); });
  pane.querySelectorAll(".tr-only").forEach((el) => { el.hidden = emu || !isTr(dev); });
  pane.querySelectorAll(".bmc-only").forEach((el) => { el.hidden = emu || !isBmc(dev); });
}

function launchHtml(r) {
  const emus = emusFor(r);
  const devs = devicesFor(r);
  const emu = emus.length > 0;
  if (!devs.length && !emu) {
    return isC64(r) ? "" : `<div class="launch"><span class="meta hint">${r.platform === "amiga" ? t("Amiga-Spiele starten in Amiberry, WinUAE, FS-UAE oder vAmiga: in den Einstellungen als Emulator eintragen.") : t("Spiele für {system} starten mit VICE: in den Einstellungen als Emulator eintragen.", { system: esc(platformOf(r.platform).name) })}</span></div>`;
  }
  const stored = storedTarget();
  const sel = isEmuTarget(stored) ? (emus.some(([, i]) => i === emuIndex(stored)) ? stored : devs[0]?.id ?? `emu:${emus[0][1]}`)
    : devs.length ? stored : `emu:${emus[0][1]}`;
  const disk = DISK_FORMATS.includes(r.format);
  const tap = r.format === "TAP";
  const shot = devs.some(canShoot) || emus.some(([e]) => e.family === "vice")
    ? `<button id="btn-shot" title="${t("Bild vom Bildschirm des Geräts oder von VICE als eigenes Titelbild oder eigene Spielszene speichern")}">${t("Bildschirmfoto")}</button>` : "";
  return `<div class="launch">
    <select id="launch-device">${devs.map((d) =>
      `<option value="${d.id}" ${d.id === sel ? "selected" : ""}>${esc(d.name)}</option>`).join("")}${emus.map(([e, i]) =>
      `<option value="emu:${i}" ${sel === `emu:${i}` ? "selected" : ""}>${esc(emuLabel(e, i))}</option>`).join("")}</select>
    ${tap && !emu && !devs.some((d) => isBmc(d) || isBmx(d)) ? "" : `<button class="primary" id="btn-launch">${t("Starten")}</button>`}
    ${disk ? `<button id="btn-insert" title="${t("In Laufwerk A einlegen, ohne Neustart – für den Diskwechsel im laufenden Spiel")}">${t("Einlegen")}</button>` : ""}
    ${disk ? `<button class="dev-only" id="btn-saves" title="${t("Hat das Spiel auf seine Diskette im Startordner gespeichert, diese Diskette mit Spielstand auf den Rechner holen")}">${t("Spielstände holen …")}</button>` : ""}
    ${shot}
    <span class="meta hint ult-only">${tap ? t("Bandabbilder (TAP) starten nur BMC64 und BMX; auf dem Ultimate geht das noch nicht.")
      : disk ? t("Starten beendet, was gerade auf dem C64 läuft, und startet dieses Spiel; Einlegen wechselt nur die Diskette in Laufwerk A.")
      : t("Starten beendet, was gerade auf dem C64 läuft, und startet dieses Spiel.")}</span>
    <span class="meta hint bmc-only">${disk ? t("Starten beendet, was gerade in BMC64 läuft, und startet dieses Spiel (Autostart); Einlegen wechselt nur die Diskette in Laufwerk 8 (ab BMC64 5.5.4).")
      : t("Starten beendet, was gerade in BMC64 läuft, und startet dieses Spiel (Autostart).")}</span>
    <span class="meta hint bmx-only">${disk ? t("Starten beendet, was gerade in BMX läuft, und startet dieses Spiel (Autostart); Einlegen wechselt nur die Diskette in Laufwerk 8.")
      : t("Starten beendet, was gerade in BMX läuft, und startet dieses Spiel (Autostart).")}</span>
    <span class="meta hint tr-only">${tap || r.format === "G64" ? t("TeensyROM kann {format} nicht starten.", { format: r.format })
      : disk ? t("TeensyROM startet nur Disketten mit einer einzigen Programmdatei; mehrteilige Disk-Spiele gehen nicht.")
      : t("Starten setzt den C64 zurück und startet dieses Spiel über den TeensyROM.")}</span>
    ${emu ? `<span class="meta hint emu-only">${disk && hasInsertEmu()
      ? t("Startet das Spiel im Emulator auf diesem Rechner. Bei VICE und C64EMUL8R wechselt Einlegen die Diskette im laufenden Spiel.")
      : t("Startet das Spiel im Emulator auf diesem Rechner.")}</span>` : ""}
    ${emu ? `<label class="emu-only emu-game-args" title="${t("Zusätzliche Optionen nur für dieses Spiel (alle Fassungen) und diese Art Emulator (VICE, Denise …). Sie stehen vor den allgemeinen Optionen aus den Einstellungen.")}">${t("Optionen für dieses Spiel")}
      <input id="emu-game-args" autocomplete="off" spellcheck="false"></label>` : ""}
  </div>`;
}

async function captureScreen(pane, r, btn) {
  const target = pane.querySelector("#launch-device").value;
  if (isViceTarget(target)) return captureEmu(r, btn);
  const deviceId = Number(target);
  const dev = devices.find((d) => d.id === deviceId);
  if (!canShoot(dev)) {
    showError(t("{name} liefert kein Bild – Bildschirmfotos gehen mit Ultimate 64, C64 Ultimate, BMX und BMC64 ab 5.6.1.", { name: dev?.name ?? "?" }));
    return;
  }
  const title = t("Titelbild"), scene = t("Spielszene");
  const answer = await invoke("plugin:dialog|message", {
    message: t("Was gerade auf {name} zu sehen ist, als eigenes Bild speichern – als was?", { name: dev.name })
      + (isBmx(dev) ? "" : "\n\n" + t("Der Ultimate schickt sein Bild dafür kurz als Videostrom – nur über Ethernet, WLAN reicht dafür nicht. Andere Empfänger (etwa eine Jukebox) verlieren den Strom dabei.")),
    title: t("Bildschirmfoto"), kind: "info",
    buttons: { YesNoCancelCustom: [title, scene, t("Abbrechen")] },
  });
  let kind = answer === "Yes" || answer === title || answer?.Custom === title ? "sstitle"
    : answer === "No" || answer === scene || answer?.Custom === scene ? "ss" : null;
  if (!kind) return;
  // Spielszene: nächster freier Platz (Szene 1–4); sind alle belegt, wird Szene 4 ersetzt.
  if (kind === "ss") kind = freeScene(lastDetailsMedia) ?? "ss4";
  btn.disabled = true;
  setStatus(t("Nehme das Bild von {name} auf …", { name: dev.name }));
  try {
    await invoke("capture_screen", { deviceId, sha1s: [r.sha1], kind, crop: true });
    setStatus(t("Bildschirmfoto gespeichert als {kind}.", { kind: t(KIND_LABEL[kind] ?? kind) }));
    await showDetails(r.sha1);
  } catch (e) {
    showError(e);
  } finally {
    btn.disabled = false;
  }
}

// Bildschirmfoto aus dem zuletzt gestarteten VICE (über dessen Monitor).
async function captureEmu(r, btn) {
  const title = t("Titelbild"), scene = t("Spielszene");
  const answer = await invoke("plugin:dialog|message", {
    message: t("Was gerade im zuletzt gestarteten VICE zu sehen ist, als eigenes Bild speichern – als was?"),
    title: t("Bildschirmfoto"), kind: "info",
    buttons: { YesNoCancelCustom: [title, scene, t("Abbrechen")] },
  });
  let kind = answer === "Yes" || answer === title || answer?.Custom === title ? "sstitle"
    : answer === "No" || answer === scene || answer?.Custom === scene ? "ss" : null;
  if (!kind) return;
  if (kind === "ss") kind = freeScene(lastDetailsMedia) ?? "ss4";
  btn.disabled = true;
  setStatus(t("Nehme das Bild von VICE auf …"));
  try {
    await invoke("emu_capture", { sha1s: [r.sha1], kind, crop: true });
    setStatus(t("Bildschirmfoto gespeichert als {kind}.", { kind: t(KIND_LABEL[kind] ?? kind) }));
    await showDetails(r.sha1);
  } catch (e) {
    showError(e);
  } finally {
    btn.disabled = false;
  }
}

function wireLaunch(pane, r) {
  // Optionen je Spiel gelten je Emulatorfamilie (VICE und Denise kennen verschiedene Optionen).
  const gameArgs = pane.querySelector("#emu-game-args");
  const target = pane.querySelector("#launch-device");
  const sha1s = [...new Set([r.sha1, ...currentGroup])];
  const family = () => emuAt(target?.value)?.family ?? "";
  const loadGameArgs = () => {
    if (!gameArgs || !isEmuTarget(target?.value)) return;
    const f = family();
    gameArgs.placeholder = { vice: t("z. B. -ntsc -reu"), denise: t("z. B. -vic-6567R8 -reu 512"), c64emul8r: t("z. B. -reu 512 -ultimateaudio") }[f] ?? "";
    gameArgs.value = "";
    invoke("emu_options", { sha1s, family: f }).then((v) => { if (family() === f) gameArgs.value = v; })
      .catch(() => { /* nur ein Zusatz */ });
  };
  if (gameArgs) {
    gameArgs.addEventListener("change", () => invoke("save_emu_options", { sha1s, family: family(), args: gameArgs.value })
      .then(() => setStatus(gameArgs.value.trim()
        ? t("Emulator-Optionen für dieses Spiel gespeichert.") : t("Emulator-Optionen für dieses Spiel entfernt.")))
      .catch(showError));
  }
  if (target) {
    syncLaunchTarget(pane);
    loadGameArgs();
    target.addEventListener("change", () => { syncLaunchTarget(pane); loadGameArgs(); });
  }
  pane.querySelector("#btn-shot")?.addEventListener("click", (ev) => captureScreen(pane, r, ev.currentTarget).catch(showError));
  pane.querySelector("#btn-saves")?.addEventListener("click", () => {
    const dev = devices.find((d) => d.id === Number(pane.querySelector("#launch-device").value));
    const sha1s = [...new Set([r.sha1, ...lastVariants.map((v) => v.sha1), ...currentGroup])];
    if (dev) fetchSaves(dev, sha1s).catch(showError);
  });
  const btn = pane.querySelector("#btn-launch");
  if (!btn) return;
  btn.addEventListener("click", () => launchOn(pane, r.sha1, r.title, false, btn));
  pane.querySelector("#btn-insert")?.addEventListener("click", (ev) => launchOn(pane, r.sha1, r.title, true, ev.currentTarget));
  // Andere Disk/Seite desselben Spiels einlegen oder starten, ohne die Details zu wechseln.
  pane.querySelectorAll("button[data-insert], button[data-start]").forEach((b) => b.addEventListener("click", () => {
    const target = b.dataset.insert ?? b.dataset.start;
    const v = lastVariants.find((x) => x.sha1 === target);
    launchOn(pane, target, v?.title ?? "", !!b.dataset.insert, b);
  }));
}

// Automatisches Titelbild: nach dem Start warten und fotografieren, wenn das Spiel noch keines hat.
// Ein weiterer Start auf demselben Gerät ersetzt die wartende Aufnahme (Einlegen nicht).
const autoTitleTimers = new Map();

async function autoTitle(dev, sha1) {
  clearTimeout(autoTitleTimers.get(dev.id));
  autoTitleTimers.delete(dev.id);
  if (!scraperSettings.auto_title || !canShoot(dev) || (isBmc(dev) && !bmcShoots(dev))) return;
  const d = await invoke("details", { sha1 });
  if (d.media.some(([kind]) => kind === "sstitle")) return;
  const secs = scraperSettings.auto_title_delay ?? 25;
  autoTitleTimers.set(dev.id, setTimeout(async () => {
    autoTitleTimers.delete(dev.id);
    try {
      // Inzwischen von Hand ein Titelbild gesetzt? Dann nichts überschreiben.
      const now = await invoke("details", { sha1 });
      if (now.media.some(([kind]) => kind === "sstitle")) return;
      await invoke("capture_screen", { deviceId: dev.id, sha1s: [sha1], kind: "sstitle", crop: true });
      setStatus(t("Titelbild von {name} aufgenommen – in den Details lässt es sich ersetzen.", { name: dev.name }));
      if (selectedSha1 === sha1) await showDetails(sha1);
    } catch (e) {
      setStatus(t("Kein automatisches Titelbild: {e}", { e: String(e) }));
    }
  }, secs * 1000));
}

// Automatisches Titelbild auch aus VICE (gleiche Einstellung wie bei den Geräten).
async function autoTitleEmu(sha1) {
  clearTimeout(autoTitleTimers.get("emu"));
  autoTitleTimers.delete("emu");
  if (!scraperSettings.auto_title) return;
  const d = await invoke("details", { sha1 });
  if (d.media.some(([kind]) => kind === "sstitle")) return;
  const secs = scraperSettings.auto_title_delay ?? 25;
  autoTitleTimers.set("emu", setTimeout(async () => {
    autoTitleTimers.delete("emu");
    try {
      const now = await invoke("details", { sha1 });
      if (now.media.some(([kind]) => kind === "sstitle")) return;
      await invoke("emu_capture", { sha1s: [sha1], kind: "sstitle", crop: true });
      setStatus(t("Titelbild aus VICE aufgenommen – in den Details lässt es sich ersetzen."));
      if (selectedSha1 === sha1) await showDetails(sha1);
    } catch (e) {
      setStatus(t("Kein automatisches Titelbild: {e}", { e: String(e) }));
    }
  }, secs * 1000));
}

// Im Emulator starten; bei mehreren Disketten bekommt er alle Seiten dieser Reihe für den Wechsel.
async function launchEmu(sha1, title, btn, index = 0) {
  const set = diskSets(lastVariants).find((l) => l.some((v) => v.sha1 === sha1));
  btn.disabled = true;
  setStatus(t("Starte „{title}“ im Emulator …", { title }));
  try {
    const res = await invoke("launch_emulator", { sha1, disks: set ? set.map((v) => v.sha1) : null, index });
    setStatus(res.message);
    if (emulators()[index]?.family === "vice") autoTitleEmu(sha1).catch(() => { /* nur ein Zusatz */ });
    if (["recent", "most"].includes($("#view").value)) runSearch().catch(showError);
  } catch (e) {
    showError(e);
  } finally {
    btn.disabled = false;
  }
}

// Spiele nur für den Ultimate: vor dem Start auf einem Emulator oder anderen Gerät nachfragen (starten geht trotzdem).
async function okForTarget(sha1, title, target) {
  const row = lastVariants.find((v) => v.sha1 === sha1) ?? (lastDetailsRow?.sha1 === sha1 ? lastDetailsRow : null);
  const req = row?.requires;
  if (!needsUltimate(req)) return true;
  const dev = isEmuTarget(target) ? null : devices.find((d) => d.id === Number(target));
  if (dev && (dev.kind || "ultimate") === "ultimate") return true;
  const answer = await invoke("plugin:dialog|message", {
    message: t("„{title}“ braucht einen Ultimate ({liste}) und läuft auf {ziel} vermutlich nicht. Trotzdem starten?",
      { title, liste: reqNames(req), ziel: dev ? dev.name : t("dem Emulator") }),
    title: t("Nur für den Ultimate"), kind: "warning",
    buttons: { OkCancelCustom: [t("Trotzdem starten"), t("Abbrechen")] },
  });
  return confirmed(answer, t("Trotzdem starten"));
}

async function launchOn(pane, sha1, title, insertOnly, btn) {
  const target = pane.querySelector("#launch-device").value;
  // Bei anderen Systemen ist die Auswahl eingeschränkt – das gemerkte Ziel für C64-Spiele bleibt.
  if (isC64(lastDetailsRow)) {
    try { localStorage.setItem("launchDevice", target); } catch { /* egal */ }
    markLaunchTarget();
  }
  if (!insertOnly && !(await okForTarget(sha1, title, target))) return;
  if (isEmuTarget(target)) {
    if (insertOnly && canInsertEmu(emuAt(target))) {
      btn.disabled = true;
      setStatus(t("Lege „{title}“ im Emulator ein …", { title }));
      try {
        setStatus(await invoke("emu_insert", { sha1, index: emuIndex(target) }));
      } catch (e) {
        showError(e);
      } finally {
        btn.disabled = false;
      }
    } else if (insertOnly) setStatus(t("Im Emulator die nächste Diskette einlegen: über das Laufwerksmenü des Emulators."));
    else await launchEmu(sha1, title, btn, emuIndex(target));
    return;
  }
  const deviceId = Number(target);
  const dev = devices.find((d) => d.id === deviceId);
  btn.disabled = true;
  try {
    // Gerät aus? Dann erst einschalten, sofern das geht.
    const st = deviceStatus[deviceId] ?? await refreshDeviceStatus(deviceId);
    if (st && !st.online) {
      const now = await refreshDeviceStatus(deviceId);
      if (now && !now.online) {
        if (!now.can_wake) throw t("{name} ist aus und lässt sich nicht aus der App einschalten.", { name: dev.name });
        await wakeDevice(dev);
      }
    }
    setStatus(insertOnly
      ? t("Lege „{title}“ in {name} ein …", { title, name: dev.name })
      : t("Starte „{title}“ auf {name} …", { title, name: dev.name }));
    const res = await invoke("launch_game", { sha1, deviceId, insertOnly });
    setStatus(`${dev.name}: ${res.message}${res.copied ? t(" (vorher hinkopiert)") : ""}`);
    if (!insertOnly) autoTitle(dev, sha1).catch(() => { /* nur ein Zusatz */ });
    if (["recent", "most"].includes($("#view").value)) runSearch().catch(showError);
  } catch (e) {
    showError(e);
  } finally {
    btn.disabled = false;
  }
}

// ---------------------------------------------------------------- Breiten

// Seitenleiste und Details lassen sich per Ziehgriff verbreitern; die Breiten bleiben gemerkt.
// Fenstergröße und -lage merkt sich die App selbst (Tauri-Plugin window-state).
const PANES = {
  sidebar: { handle: "#split-sidebar", prop: "--sidebar-w", min: 200, max: 560, fromLeft: true },
  details: { handle: "#split-details", prop: "--details-w", min: 300, max: 900, fromLeft: false },
};

function setPaneWidth(pane, px) {
  const p = PANES[pane];
  const w = Math.round(Math.min(p.max, Math.max(p.min, px)));
  document.documentElement.style.setProperty(p.prop, `${w}px`);
  return w;
}

for (const [pane, p] of Object.entries(PANES)) {
  try {
    const saved = Number(localStorage.getItem(`width.${pane}`));
    if (saved) setPaneWidth(pane, saved);
  } catch { /* egal */ }
  const handle = $(p.handle);
  handle.addEventListener("pointerdown", (ev) => {
    ev.preventDefault();
    handle.setPointerCapture(ev.pointerId);
    handle.classList.add("dragging");
    document.body.classList.add("resizing");
    let width = null;
    const move = (e) => { width = setPaneWidth(pane, p.fromLeft ? e.clientX : window.innerWidth - e.clientX); };
    const up = () => {
      handle.removeEventListener("pointermove", move);
      handle.classList.remove("dragging");
      document.body.classList.remove("resizing");
      if (width) try { localStorage.setItem(`width.${pane}`, String(width)); } catch { /* egal */ }
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", up, { once: true });
    handle.addEventListener("pointercancel", up, { once: true });
  });
  handle.addEventListener("dblclick", () => {
    document.documentElement.style.removeProperty(p.prop);
    try { localStorage.removeItem(`width.${pane}`); } catch { /* egal */ }
  });
}

// Der Griff vor den Details erscheint nur, wenn die Details zu sehen sind.
new MutationObserver(() => { $("#split-details").hidden = $("#details").hidden; })
  .observe($("#details"), { attributes: true, attributeFilter: ["hidden"] });

// ---------------------------------------------------------------- Aufräumen

async function openCleanup() {
  const c = await invoke("cleanup");
  const block = (title, text, buttons) => `
    <div class="cleanup-block">
      <h4>${title}</h4>
      <p>${text}</p>
      <div class="meta-actions">${buttons}</div>
    </div>`;
  $("#cleanup-body").innerHTML = [
    block(t("Doppelte Dateien"),
      c.dup_contents
        ? t("{n} Inhalte liegen an mehreren Orten ({files} Dateien); die zusätzlichen Kopien belegen {size}.", { n: nf(c.dup_contents), files: nf(c.dup_files), size: fmtSize(c.dup_bytes) })
          + (c.same_source_contents ? " " + t("Davon {n} mehrfach in derselben Quelle ({size}) – Kopien auf anderen Datenträgern wie einem Gerätestick sind oft gewollt.", { n: nf(c.same_source_contents), size: fmtSize(c.same_source_bytes) }) : "")
        : t("Keine doppelten Dateien."),
      c.dup_contents ? `<button type="button" data-clean="dupes">${t("Zeigen")}</button><button type="button" data-clean="dupes-csv">${t("Liste mit allen Orten speichern …")}</button>` : ""),
    block(t("Beschädigt oder unbekannt aufgebaut"),
      c.damaged ? t("{n} Abbilder ließen sich beim Scan nicht lesen – oft unvollständige Downloads oder seltene Sonderformate.", { n: nf(c.damaged) }) : t("Keine."),
      c.damaged ? `<button type="button" data-clean="damaged">${t("Zeigen")}</button>` : ""),
    block(t("Ohne Angaben"),
      c.without_meta ? t("{n} Einträge haben keine Beschreibung: nicht erkannt oder noch nicht nachgeschlagen. Hier helfen Gemeinschaftsdaten, ScreenScraper oder eigene Angaben.", { n: nf(c.without_meta) }) : t("Alle Einträge haben Angaben."),
      c.without_meta ? `<button type="button" data-clean="nometa">${t("Zeigen")}</button>` : ""),
  ].join("");
  $("#cleanup-body").querySelectorAll("[data-clean]").forEach((b) => b.addEventListener("click", async () => {
    const act = b.dataset.clean;
    if (act === "dupes-csv") {
      try {
        const path = await invoke("plugin:dialog|save", { options: { title: t("Doppelte Dateien speichern"), defaultPath: "breadbin-doppelt.csv", filters: [{ name: "CSV", extensions: ["csv"] }] } });
        if (!path) return;
        const n = await invoke("export_csv", { options: { only_duplicates: true, limit: 0, group: false }, path });
        setStatus(t("{n} Einträge nach {path} exportiert.", { n: nf(n), path }));
      } catch (e) { showError(e); }
      return;
    }
    $("#cleanup-dialog").close();
    $("#search").value = "";
    $("#only-dupes").checked = act === "dupes";
    $("#only-meta").checked = false;
    $("#view").value = act === "dupes" ? "" : act;
    $("#kind-filter").value = "";
    $("#platform-filter").value = "";
    runSearch().catch(showError);
  }));
  $("#cleanup-dialog").showModal();
}

$("#btn-cleanup").addEventListener("click", () => openCleanup().catch(showError));

// ---------------------------------------------------------------- Statistik

async function openStatistics() {
  const s = await invoke("collection_stats");
  const pct = (n) => (s.contents ? ` (${Math.round((n / s.contents) * 100)} %)` : "");
  const table = (rows) => `<table>${rows.map(([k, v]) => `<tr><td>${k}</td><td class="n">${v}</td></tr>`).join("")}</table>`;
  // Liste mit Balken im Verhältnis zum größten Wert.
  const bars = (list, label = (k) => esc(k)) => {
    const max = Math.max(1, ...list.map(([, n]) => n));
    return list.length
      ? `<table>${list.map(([k, n]) => `<tr><td>${label(k)}<span class="bar" style="width:${(n / max) * 100}%"></span></td><td class="n">${nf(n)}</td></tr>`).join("")}</table>`
      : `<p class="meta">${t("Keine Angaben.")}</p>`;
  };
  const block = (title, html) => `<div><h4>${title}</h4>${html}</div>`;
  $("#statistics-body").innerHTML = [
    block(t("Sammlung"), table([
      [t("Dateien"), nf(s.files)],
      [t("Verschiedene Inhalte"), nf(s.contents)],
      [t("Größe der Inhalte"), fmtSize(s.bytes)],
      [t("Quellen"), nf(s.sources)],
      [t("Mit Beschreibung"), nf(s.with_meta) + pct(s.with_meta)],
      [t("Davon selbst geschrieben"), nf(s.own)],
    ])),
    block(t("Deine Nutzung"), table([
      [t("Favoriten"), nf(s.favorites)],
      [t("Bewertet"), nf(s.rated)],
      [t("Durchgespielt"), nf(s.done)],
      [t("Starts"), nf(s.launches)],
      [t("Verschiedene gestartet"), nf(s.launched)],
    ])),
    ...(s.by_platform?.length ? [block(t("Systeme"), bars(s.by_platform))] : []),
    block(t("Jahrzehnte"), bars(s.by_decade.concat(s.without_year ? [["", s.without_year]] : []),
      (k) => (k ? t("{d}er", { d: k }) : t("ohne Jahr")))),
    block(t("Häufigste Genres"), bars(s.top_genres, (k) => esc(tGenres(k)))),
    block(t("Häufigste Herausgeber"), bars(s.top_publishers)),
  ].join("");
  $("#statistics-dialog").showModal();
}

$("#btn-statistics").addEventListener("click", () => openStatistics().catch(showError));

// ---------------------------------------------------------------- Auf Gerät kopieren, Spielstände

async function openCopyDialog(rows) {
  const sel = $("#copy-device");
  const stored = storedDeviceId();
  sel.innerHTML = devices.map((d) => `<option value="${d.id}" ${d.id === stored ? "selected" : ""}>${esc(d.name)}</option>`).join("");
  const listName = $("#view").value.startsWith("list:")
    ? gameLists.find((l) => `list:${l.id}` === $("#view").value)?.name : null;
  const suggest = () => {
    const dev = devices.find((d) => d.id === Number(sel.value));
    const sub = (listName ?? t("Auswahl")).replace(/[\\/:*?"<>|]/g, "_");
    $("#copy-target").value = `/${(dev?.upload_dir ?? "/USB0/Breadbin").replace(/^\/+|\/+$/g, "")}/${sub}`;
  };
  sel.onchange = suggest;
  suggest();
  $("#copy-info").textContent = t("{n} Spiele kopieren. Was schon auf dem Gerät liegt, wird nicht noch einmal kopiert.", { n: rows.length });
  $("#copy-dialog").returnValue = "";
  $("#copy-dialog").showModal();
  $("#copy-dialog").onclose = async () => {
    if ($("#copy-dialog").returnValue !== "ok") return;
    const dev = devices.find((d) => d.id === Number(sel.value));
    setStatus(t("Kopiere {n} Spiele auf {name} …", { n: rows.length, name: dev.name }));
    try {
      const r = await invoke("copy_to_device", { deviceId: dev.id, sha1s: rows.map((x) => x.sha1), target: $("#copy-target").value });
      const lines = [t("{n} kopiert, {m} lagen schon auf dem Gerät.", { n: r.copied.length, m: r.present.length })];
      if (r.present.length) lines.push("", t("Schon vorhanden:"), ...r.present.slice(0, 15), ...(r.present.length > 15 ? ["…"] : []));
      if (r.failed.length) lines.push("", t("Nicht kopiert:"), ...r.failed.slice(0, 15));
      setStatus(lines[0]);
      await invoke("plugin:dialog|message", { message: lines.join("\n"), title: t("Auf Gerät kopieren"), kind: r.failed.length ? "warning" : "info" });
    } catch (e) { showError(e); }
  };
}

// sha1s: nur die Disketten eines Spiels (Knopf in den Details); ohne: alle geänderten im Startordner.
async function fetchSaves(dev, sha1s = null) {
  let start = null;
  try { start = localStorage.getItem("savesDir"); } catch { /* egal */ }
  const dir = await invoke("plugin:dialog|open", { options: { directory: true, title: t("Ordner für Spielstände wählen"), defaultPath: start ?? undefined } });
  if (!dir) return;
  try { localStorage.setItem("savesDir", dir); } catch { /* egal */ }
  setStatus(t("Suche geänderte Disketten auf {name} …", { name: dev.name }));
  const files = await invoke("fetch_saves", { deviceId: dev.id, target: dir, sha1s });
  const msg = files.length
    ? t("{n} Disketten mit Spielstand geholt:", { n: files.length }) + "\n\n" + files.map((f) => f.split(/[\\/]/).pop()).join("\n")
      + "\n\n" + t("Ist der Ordner eine Quelle, erscheinen sie nach dem nächsten Scan als eigene Fassung.")
    : sha1s ? t("Kein neuer Spielstand zu diesem Spiel im Startordner von {name} (oder schon geholt).", { name: dev.name })
      + "\n\n" + t("Alle Spielstände eines Geräts: Knopf ⤓ in der Gerätezeile.")
    : t("Keine geänderten Disketten im Startordner (oder schon geholt).");
  setStatus(files.length ? t("{n} Spielstände geholt.", { n: files.length }) : t("Keine neuen Spielstände."));
  await invoke("plugin:dialog|message", { message: msg, title: t("Spielstände holen"), kind: "info" });
}

// ---------------------------------------------------------------- Eigene Listen und Notizen

async function loadLists() {
  gameLists = await invoke("lists");
  const sel = $("#view");
  const cur = sel.value;
  sel.querySelector("optgroup[data-lists]")?.remove();
  const g = document.createElement("optgroup");
  g.label = t("Eigene Listen");
  g.dataset.lists = "1";
  g.innerHTML = gameLists.map((l) => `<option value="list:${l.id}">${esc(l.name)} (${nf(l.count)})</option>`).join("")
    + `<option value="manage-lists">${t(gameLists.length ? "Listen verwalten …" : "Liste anlegen …")}</option>`;
  sel.appendChild(g);
  sel.value = [...sel.options].some((o) => o.value === cur && cur !== "manage-lists") ? cur : "";
  viewBefore = sel.value;
  if (sel.value !== cur) runSearch().catch(showError);
}

// „Für mich“ in den Details: Bewertung, durchgespielt, Notiz und Listen – für alle Fassungen der Zeile.
async function renderMine(box, sha1s) {
  if (!box) return;
  const { note, lists } = await invoke("game_note", { sha1s });
  if (selectedSha1 !== sha1s[0]) return;
  const cur = { ...note };
  box.innerHTML = `
    <h4>${t("Für mich")} <span class="meta">${t("– nur auf diesem Rechner, wird nie eingesandt")}</span></h4>
    <div class="mine-row">
      <span class="stars" role="group" aria-label="${t("Eigene Bewertung")}">${[1, 2, 3, 4, 5].map((n) =>
        `<button type="button" class="star-rate ${n <= cur.rating ? "on" : ""}" data-rate="${n}" title="${t("{n} von 5", { n })}">★</button>`).join("")}</span>
      <label class="check"><input type="checkbox" data-done ${cur.done ? "checked" : ""}> ${t("Durchgespielt")}</label>
      <span class="meta" data-saved></span>
    </div>
    <textarea data-note rows="3" placeholder="${t("Notizen, Codes, Tipps …")}">${esc(cur.note)}</textarea>
    <div class="mine-lists">
      ${gameLists.map((l) => `<label class="chip"><input type="checkbox" data-list="${l.id}" ${lists.includes(l.id) ? "checked" : ""}> ${esc(l.name)}</label>`).join("")}
      <span class="new-list"><input data-newlist placeholder="${t("Neue Liste …")}"><button type="button" class="small" data-addlist>${t("Anlegen")}</button></span>
      ${gameLists.length ? `<button type="button" class="link" data-manage>${t("Listen verwalten …")}</button>` : ""}
    </div>`;
  const saved = box.querySelector("[data-saved]");
  let timer = null;
  const save = async (refresh) => {
    clearTimeout(timer);
    await invoke("save_note", { sha1s, note: cur });
    saved.textContent = t("gespeichert");
    if (refresh) runSearch().catch(showError);
  };
  box.querySelectorAll("[data-rate]").forEach((b) => b.addEventListener("click", () => {
    const n = Number(b.dataset.rate);
    cur.rating = n === cur.rating ? 0 : n;
    box.querySelectorAll("[data-rate]").forEach((x) => x.classList.toggle("on", Number(x.dataset.rate) <= cur.rating));
    save(true).catch(showError);
  }));
  box.querySelector("[data-done]").addEventListener("change", (ev) => {
    cur.done = ev.target.checked;
    save(true).catch(showError);
  });
  const ta = box.querySelector("[data-note]");
  ta.addEventListener("input", () => {
    cur.note = ta.value;
    saved.textContent = "";
    clearTimeout(timer);
    timer = setTimeout(() => save(false).catch(showError), 700);
  });
  ta.addEventListener("blur", () => { if (timer) save(false).catch(showError); });
  box.querySelectorAll("[data-list]").forEach((c) => c.addEventListener("change", async () => {
    try {
      await invoke("set_in_list", { id: Number(c.dataset.list), sha1s, on: c.checked });
      await loadLists();
      if ($("#view").value === `list:${c.dataset.list}`) runSearch().catch(showError);
    } catch (e) { showError(e); }
  }));
  const addList = async () => {
    const input = box.querySelector("[data-newlist]");
    const id = await invoke("create_list", { name: input.value });
    await invoke("set_in_list", { id, sha1s, on: true });
    await loadLists();
    await renderMine(box, sha1s);
  };
  box.querySelector("[data-addlist]").addEventListener("click", () => addList().catch(showError));
  box.querySelector("[data-newlist]").addEventListener("keydown", (ev) => {
    if (ev.key === "Enter") { ev.preventDefault(); addList().catch(showError); }
  });
  box.querySelector("[data-manage]")?.addEventListener("click", () => openListsDialog().catch(showError));
}

async function openListsDialog() {
  await loadLists();
  const body = $("#lists-body");
  const render = () => {
    body.innerHTML = gameLists.length ? gameLists.map((l) => `
      <div class="list-row" data-id="${l.id}">
        <input value="${esc(l.name)}" data-name aria-label="${t("Name")}">
        <span class="meta">${t("{n} Fassungen", { n: nf(l.count) })}</span>
        ${typeof contextActionButtons === "function" ? contextActionButtons("list", "small") : ""}
        <button type="button" class="small danger" data-del>${t("Löschen")}</button>
      </div>`).join("") : `<p class="meta">${t("Noch keine Listen.")}</p>`;
    body.querySelectorAll(".list-row").forEach((row) => {
      const id = Number(row.dataset.id);
      row.querySelector("[data-name]").addEventListener("change", async (ev) => {
        try { await invoke("rename_list", { id, name: ev.target.value }); await loadLists(); } catch (e) { showError(e); }
      });
      row.querySelector("[data-del]").addEventListener("click", async () => {
        const l = gameLists.find((x) => x.id === id);
        const answer = await invoke("plugin:dialog|message", {
          message: t("Liste „{name}“ löschen? Die {n} Fassungen darin bleiben in der Bibliothek.", { name: l?.name ?? "", n: nf(l?.count ?? 0) }),
          title: t("Eigene Listen"), kind: "warning",
          buttons: { OkCancelCustom: [t("Löschen"), t("Abbrechen")] },
        }).catch(() => null);
        if (!confirmed(answer, t("Löschen"))) return;
        try { await invoke("delete_list", { id }); await loadLists(); render(); } catch (e) { showError(e); }
      });
    });
  };
  const add = async () => {
    const input = $("#lists-new");
    if (!input.value.trim()) return;
    await invoke("create_list", { name: input.value });
    input.value = "";
    await loadLists();
    render();
  };
  $("#lists-add").onclick = () => add().catch(showError);
  $("#lists-new").onkeydown = (ev) => { if (ev.key === "Enter") { ev.preventDefault(); add().catch(showError); } };
  render();
  $("#lists-dialog").showModal();
}

$("#lists-close").addEventListener("click", async () => {
  $("#lists-dialog").close();
  if (selectedSha1 && !$("#details").hidden && marked.size < 2) await showDetails(selectedSha1).catch(showError);
});

// ---------------------------------------------------------------- Neue Fassung, Gemeinschaftsdaten

let updateInfo = null;

function showUpdate(info) {
  updateInfo = info;
  const btn = $("#btn-update");
  btn.hidden = !info;
  if (info) {
    btn.textContent = t("Breadbin {v} ist da", { v: info.version });
    btn.title = (LANG === "de" ? info.notes_de : info.notes_en || info.notes_de) || t("Zum Herunterladen");
  }
}

$("#btn-update").addEventListener("click", () => {
  if (updateInfo?.url) invoke("plugin:opener|open_url", { url: updateInfo.url }).catch(showError);
});

// Beides im Hintergrund nach dem Start; Fehler (etwa ohne Netz) nur in der Konsole, nicht als Meldung.
async function backgroundChecks() {
  try {
    showUpdate(await invoke("check_update", { force: false }));
  } catch (e) {
    console.warn("Versionsprüfung:", e);
  }
  await autoCommunityUpdate();
  try {
    await checkSubmissionDecisions();
  } catch (e) {
    console.warn("Stand der Einsendungen:", e);
  }
}

// Gemeinschaftsdaten selbst aktualisieren: beim Start (höchstens wöchentlich) und sobald ein System dazugekommen ist.
async function autoCommunityUpdate() {
  const btnCommunity = $("#btn-community-update");
  if (btnCommunity.disabled) return; // läuft schon
  try {
    btnCommunity.disabled = true;
    communityProgress(true);
    const r = await invoke("community_auto_update");
    communityProgress(false);
    if (r && r.imported) {
      setStatus(t("Gemeinschaftsdaten selbst aktualisiert: {n} übernommen.", { n: nf(r.imported) }));
      await loadStats();
      await runSearch();
    } else if (r) {
      setStatus(t("Gemeinschaftsdaten selbst aktualisiert: nichts Neues."));
    }
  } catch (e) {
    communityProgress(false);
    setStatus(t("Gemeinschaftsdaten nicht aktualisiert: {e}", { e: String(e) }));
    console.warn("Gemeinschaftsdaten:", e);
  } finally {
    btnCommunity.disabled = false;
  }
}

// ---------------------------------------------------------------- Start

// ---------------------------------------------------------------- SID-Musik

// Eigene Ansicht für SIDs (eigene Datei, nur lokal, nie eingesandt). `var`, weil runSearch schon beim Start fragt.
var sidMode = false;
var sidRows = [];
var sidSelected = null;
var sidSort = { column: "title", desc: false };
const SID_LIMIT = 2000;

function setMode(m) {
  sidMode = m === "sids";
  document.querySelectorAll("#mode-switch button").forEach((b) => b.classList.toggle("on", b.dataset.mode === m));
  $("#list").hidden = sidMode;
  $("#sid-list").hidden = !sidMode;
  $("#toolbar .filters").hidden = sidMode;
  $("#sid-filters").hidden = !sidMode;
  $("#group").closest("label").hidden = sidMode;
  $("#search").placeholder = sidMode ? t("Suchen: Titel, Autor, Jahr, STIL-Kommentar …")
    : t("Suchen: Titel, Diskname, Datei im Verzeichnis …");
  $("#details").hidden = true;
  $("#details").innerHTML = "";
  sidSelected = null;
  try { localStorage.setItem("viewMode", m); } catch { /* egal */ }
  runSearch().catch(showError);
  if (sidMode) updateSidDocsNote().catch(() => { /* nur Anzeige */ });
}
$("#mode-switch").addEventListener("click", (ev) => {
  const b = ev.target.closest("button[data-mode]");
  if (b) setMode(b.dataset.mode);
});
$("#sid-only-fav").addEventListener("change", () => runSearch().catch(showError));

const fmtLen = (s) => s == null ? "" : `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
const sidChips = (r) => [r.chips > 1 ? `${r.chips}SID` : "", r.models.split(",").filter(Boolean).join("/")].filter(Boolean).join(" · ");

async function runSidSearch() {
  const seq = ++searchSeq;
  const res = await invoke("sid_search", { options: {
    query: $("#search").value, only_favorites: $("#sid-only-fav").checked,
    sort: sidSort.column, desc: sidSort.desc, limit: SID_LIMIT,
  } });
  if (!res || seq !== searchSeq || !sidMode) return;
  sidRows = res.rows;
  $("#count").textContent = res.total > res.rows.length
    ? t("{n} von {total} SIDs – Suche verfeinern", { n: nf(res.rows.length), total: nf(res.total) })
    : t("{n} SIDs", { n: nf(res.total) });
  $("#sid-list tbody").innerHTML = sidRows.map((r) => `
    <tr data-md5="${r.md5}" class="${r.md5 === sidSelected ? "selected" : ""}">
      <td class="star ${r.favorite ? "on" : ""}" data-sstar title="${t("Favorit")}">${r.favorite ? "★" : "☆"}</td>
      <td title="${esc(r.title)}">${esc(r.title)}</td>
      <td title="${esc(r.author)}">${esc(r.author)}</td>
      <td>${esc(r.year ?? "")}</td>
      <td class="num">${r.songs}</td>
      <td class="num">${fmtLen(r.lengths[r.start_song - 1])}</td>
      <td>${esc(sidChips(r))}</td>
    </tr>`).join("");
  const empty = $("#empty");
  empty.hidden = sidRows.length > 0;
  empty.textContent = res.total || $("#search").value || $("#sid-only-fav").checked ? t("Keine Treffer.")
    : t("Noch keine SIDs: Bei einer Quelle im Menü ⋯ „SID-Musik einlesen“ einschalten.");
}

$("#sid-list thead").addEventListener("click", (ev) => {
  const th = ev.target.closest("th[data-ssort]");
  if (!th) return;
  sidSort = { column: th.dataset.ssort, desc: sidSort.column === th.dataset.ssort ? !sidSort.desc : false };
  runSearch().catch(showError);
});

$("#sid-list tbody").addEventListener("click", async (ev) => {
  const tr = ev.target.closest("tr[data-md5]");
  if (!tr) return;
  const md5 = tr.dataset.md5;
  try {
    if (ev.target.closest("[data-sstar]")) {
      const row = sidRows.find((r) => r.md5 === md5);
      await invoke("sid_favorite", { md5, on: !row.favorite });
      row.favorite = !row.favorite;
      const td = tr.querySelector("[data-sstar]");
      td.classList.toggle("on", row.favorite);
      td.textContent = row.favorite ? "★" : "☆";
      return;
    }
    $("#sid-list tbody tr.selected")?.classList.remove("selected");
    tr.classList.add("selected");
    await showSidDetails(md5);
  } catch (e) {
    showError(e);
  }
});

// Titel einzelner Stücke aus dem STIL-Eintrag: „(#n)“ beginnt ein Stück, das erste „TITLE:“ danach gilt.
function stilTitles(text) {
  const titles = {};
  let cur = 0;
  for (const line of text.split("\n")) {
    const m = line.match(/^\(#(\d+)\)/);
    if (m) { cur = Number(m[1]); continue; }
    const tt = line.match(/^\s*TITLE:\s*(.*)$/);
    if (tt && cur && !titles[cur]) titles[cur] = tt[1].trim();
  }
  return titles;
}

// STIL-Text zum Lesen: eingerückte Fortsetzungszeilen an die Zeile davor hängen (Felder wie „COMMENT:“ bleiben eigene Zeilen).
function stilReadable(text) {
  const out = [];
  for (const line of text.split("\n")) {
    if (/^\s+\S/.test(line) && !/^\s*[A-Z]+:/.test(line) && out.length) out[out.length - 1] += " " + line.trim();
    else out.push(line.trim());
  }
  return out.join("\n");
}

// Ziele zum Abspielen: alle Geräte (Ultimate mit eigenem SID-Player, die übrigen mit eingebautem Abspieler)
// und alle Emulatoren (VICE über vsid, sonst ebenfalls mit eingebautem Abspieler).
function sidTargets() {
  return [
    ...devices.map((d) => [String(d.id), d.name]),
    ...emulators().map((e, i) => [`emu:${i}`, e.family === "vice" ? t("{name} – vsid", { name: emuLabel(e, i) }) : emuLabel(e, i)]),
  ];
}

async function showSidDetails(md5) {
  sidSelected = md5;
  const d = await invoke("sid_details", { md5 });
  if (sidSelected !== md5 || !sidMode) return;
  const r = d.row;
  const fileStil = d.stil.find(([p]) => p === d.hvsc_path)?.[1] ?? "";
  const titles = stilTitles(fileStil);
  const targets = sidTargets();
  let stored = null;
  try { stored = localStorage.getItem("sidTarget"); } catch { /* egal */ }
  const sel = targets.some(([v]) => v === stored) ? stored : targets[0]?.[0];
  const tunes = Array.from({ length: r.songs }, (_, i) => i + 1).map((n) => `
    <tr class="${n === r.start_song ? "start" : ""}">
      <td class="num">${n}</td><td>${esc(titles[n] ?? (n === r.start_song && r.songs > 1 ? t("Startstück") : ""))}</td>
      <td class="num">${fmtLen(r.lengths[n - 1])}</td>
      <td class="num">${targets.length ? `<button class="small" data-song="${n}" title="${t("Abspielen")}">▶</button>` : ""}</td>
    </tr>`).join("");
  const info = [
    [t("Autor"), r.author],
    [t("Veröffentlicht"), r.released],
    [t("Format"), `${r.kind} v${d.version}`],
    [t("SID-Modell"), r.models.split(",").filter(Boolean).join(", ")],
    [t("SID-Chips"), r.chips > 1 ? String(r.chips) : null],
    [t("Takt"), r.clock],
    [t("Größe"), fmtSize(d.size)],
    [t("HVSC-Pfad"), d.hvsc_path],
  ].filter(([, v]) => v);
  const pane = $("#details");
  pane.innerHTML = `
    <h3>${esc(r.title)}</h3>
    <div class="sub">${esc([r.author, r.year].filter(Boolean).join(" · "))}</div>
    ${targets.length ? `<div class="launch">
      <select id="sid-target">${targets.map(([v, label]) => `<option value="${esc(v)}" ${v === sel ? "selected" : ""}>${esc(label)}</option>`).join("")}</select>
      <button class="primary" data-song="${r.start_song}">${t("Abspielen")}</button>
      <button id="btn-sid-stop" title="${t("Musik anhalten")}">■ ${t("Stopp")}</button>
      <span class="meta hint">${t("Abspielen beendet, was auf dem Gerät gerade läuft.")}</span>
    </div>` : `<p class="meta">${t("Zum Abspielen ein Gerät hinzufügen oder einen Emulator in den Einstellungen eintragen.")}</p>`}
    <h4>${t("Stücke")}</h4>
    <table class="tunes"><tbody>${tunes}</tbody></table>
    ${r.lengths.length ? "" : `<p class="meta">${t("Keine Songlängen bekannt – in den Einstellungen die HVSC-Datei Songlengths.md5 wählen.")}</p>`}
    <dl>${info.map(([k, v]) => `<dt>${esc(k)}</dt><dd>${esc(v)}</dd>`).join("")}</dl>
    ${d.stil.length ? `<h4>STIL</h4>${d.stil.map(([p, text]) => `<div class="meta">${esc(p)}</div><pre class="stil">${esc(stilReadable(text))}</pre>`).join("")}` : ""}
    <h4>${t("Speicherorte")}</h4>
    <ul class="locations">${d.locations.map((l) => `<li><strong>${esc(l.source_label)}</strong> <span class="meta">${esc(l.path)}</span></li>`).join("")}</ul>`;
  pane.hidden = false;
  pane.querySelectorAll("button[data-song]").forEach((b) => b.addEventListener("click", () => playSid(md5, Number(b.dataset.song), b)));
  $("#btn-sid-stop")?.addEventListener("click", (ev) => stopSid(ev.currentTarget));
}

async function stopSid(btn) {
  const target = $("#sid-target")?.value;
  if (!target) return;
  btn.disabled = true;
  try {
    setStatus(await invoke("sid_stop", { target }));
  } catch (e) {
    showError(e);
  } finally {
    btn.disabled = false;
  }
}

async function playSid(md5, song, btn) {
  const target = $("#sid-target")?.value;
  if (!target) return;
  try { localStorage.setItem("sidTarget", target); } catch { /* egal */ }
  btn.disabled = true;
  try {
    setStatus(await invoke("sid_play", { md5, song, target }));
  } catch (e) {
    showError(e);
  } finally {
    btn.disabled = false;
  }
}

// Stand der Songlängen/STIL: kurz über der Liste und ausführlich in den Einstellungen.
async function updateSidDocsNote() {
  const s = await invoke("sid_docs_state");
  const parts = [];
  if (s.lengths_count) parts.push(t("{n} Songlängen", { n: nf(s.lengths_count) }));
  if (s.stil_count) parts.push(t("{n} STIL-Einträge", { n: nf(s.stil_count) }));
  $("#sid-docs-note").textContent = parts.length ? parts.join(" · ") : t("ohne Songlängen und STIL");
  return s;
}

async function loadSidDocs() {
  const s = await updateSidDocsNote();
  const show = (kind, manual, loaded, count, missing) => {
    const el = $(`.sid-doc[data-kind="${kind}"] .sid-doc-path`);
    el.textContent = manual
      ? (missing ? t("Gewählt: {p} – gerade nicht erreichbar, die zuletzt eingelesenen Angaben bleiben.", { p: manual }) : t("Gewählt: {p}", { p: manual }))
      : loaded ? t("Aus der HVSC: {p}", { p: loaded }) : t("Keine – wird aus einer gescannten HVSC gelesen.");
    el.title = count ? t("{n} Einträge eingelesen", { n: nf(count) }) : "";
    $(`.sid-doc[data-kind="${kind}"] [data-sdoc="clear"]`).hidden = !manual && !count;
  };
  show("lengths", s.lengths_path, s.lengths_loaded, s.lengths_count, s.lengths_missing);
  show("stil", s.stil_path, s.stil_loaded, s.stil_count, s.stil_missing);
}

document.querySelectorAll(".sid-doc").forEach((row) => row.addEventListener("click", async (ev) => {
  const b = ev.target.closest("button[data-sdoc]");
  if (!b) return;
  const kind = row.dataset.kind;
  try {
    let path = "";
    if (b.dataset.sdoc === "pick") {
      path = await invoke("plugin:dialog|open", { options: {
        multiple: false, directory: false,
        title: kind === "lengths" ? t("HVSC-Songlängen wählen (Songlengths.md5)") : t("HVSC-STIL wählen (STIL.txt)"),
        filters: [{ name: kind === "lengths" ? "Songlengths.md5" : "STIL.txt", extensions: [kind === "lengths" ? "md5" : "txt"] }],
      } });
      if (!path) return;
    }
    b.disabled = true;
    $("#sid-docs-state").textContent = t("Wird eingelesen …");
    const [notes] = await invoke("sid_docs_set", { kind, path });
    $("#sid-docs-state").textContent = notes.join(" ");
    await loadSidDocs();
    if (sidMode) await runSearch();
  } catch (e) {
    $("#sid-docs-state").textContent = "";
    showError(e);
  } finally {
    b.disabled = false;
  }
}));

$("#btn-sid-reload").addEventListener("click", async (ev) => {
  const b = ev.currentTarget;
  b.disabled = true;
  $("#sid-docs-state").textContent = t("Wird eingelesen …");
  try {
    const [notes] = await invoke("sid_docs_reload");
    $("#sid-docs-state").textContent = notes.length ? notes.join(" ") : t("Keine Songlängen oder STIL gefunden.");
    await loadSidDocs();
    if (sidMode) await runSearch();
  } catch (e) {
    $("#sid-docs-state").textContent = "";
    showError(e);
  } finally {
    b.disabled = false;
  }
});

(async () => {
  translateDom();
  try {
    await invoke("set_language", { lang: LANG });
    await loadPlatforms();
    await loadSources();
    await loadDevices();
    await loadScraperSettings();
    await loadLists();
    await runSearch();
  } catch (e) {
    showError(e);
  }
  backgroundChecks();
})();
