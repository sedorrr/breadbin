// Eigenes Fenster eines Plugins (z. B. Fernbedienung, panel.html): laufendes Bild, Joystick, Tasten,
// Textzeile und Knöpfe. Bild, Joystick, Tasten und Text schickt Breadbin selbst an das Ziel; Knöpfe
// rufen das Plugin. Das Fenster ist ein eigenes Programmfenster, frei verschieb- und skalierbar.
// Nutzt aus i18n.js: t, EN, LANG, translateDom.
"use strict";

const { invoke } = window.__TAURI__.core;
const { listen, emitTo } = window.__TAURI__.event;
const thisWindow = window.__TAURI__.window.getCurrentWindow();

function esc(s) {
  return String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
}

/** Text eines Plugins in der Oberflächensprache. */
function pt(x) {
  if (!x) return "";
  if (typeof x === "string") return x;
  return (LANG === "de" ? x.de || x.en : x.en || x.de) || "";
}

/** Rückfrage mit eigenem Bestätigungsknopf; liefert true bei Bestätigung. */
async function pAsk(message, title, okLabel) {
  const answer = await invoke("plugin:dialog|message", {
    message, title, kind: "warning", buttons: { OkCancelCustom: [okLabel, t("Abbrechen")] },
  });
  return answer === "Ok" || answer === okLabel || answer?.Custom === okLabel;
}

Object.assign(EN, {
  "Schließen": "Close",
  "Abbrechen": "Cancel",
  "{name} läuft …": "{name} is running …",
  "Ziel": "Target",
  "Ziele neu lesen": "Reload targets",
  "Kein Bild für dieses Ziel.": "No picture for this target.",
  "Bild: {error}": "Picture: {error}",
  "Joystick": "Joystick",
  "Port": "Port",
  "Feuer": "Fire",
  "Pfeiltasten und Leertaste als Joystick": "Arrow keys and space bar as joystick",
  "Tasten": "Keys",
  "Tastatur des Rechners an den C64": "Computer keyboard to the C64",
  "Dieses Ziel nimmt keinen Joystick an.": "This target does not accept a joystick.",
  "Dieses Ziel nimmt keine Tasten an.": "This target does not accept keys.",
  "Text tippen": "Type text",
  "Tippen": "Type",
  "mit RETURN": "with RETURN",
  "Fenster offen lassen und in der Liste ein Spiel wählen, um es zu starten.":
    "Keep the window open and choose a game in the list to start it.",
  "Nur über den Tastaturpuffer: wirkt in BASIC und Menüs, nicht in Spielen mit eigener Tastaturabfrage.":
    "Keyboard buffer only: works in BASIC and menus, not in games with their own keyboard scan.",
});

/** PC-Taste (`event.code`) → C64-Tasten (Namen wie beim Ultimate). Lage wie bei VICE (positionsgleich). */
const PC_KEYS = (() => {
  const m = {
    Space: ["space"], Enter: ["return"], NumpadEnter: ["return"], Backspace: ["inst_del"], Escape: ["run_stop"],
    Home: ["clr_home"], Tab: ["ctrl"], AltLeft: ["commodore"], PageUp: ["restore"],
    F1: ["f1"], F2: ["left_shift", "f1"], F3: ["f3"], F4: ["left_shift", "f3"],
    F5: ["f5"], F6: ["left_shift", "f5"], F7: ["f7"], F8: ["left_shift", "f7"],
    ArrowDown: ["cursor_up_down"], ArrowUp: ["left_shift", "cursor_up_down"],
    ArrowRight: ["cursor_left_right"], ArrowLeft: ["left_shift", "cursor_left_right"],
    Minus: ["plus"], Equal: ["minus"], Comma: ["comma"], Period: ["period"], Slash: ["slash"],
    Semicolon: ["colon"], Quote: ["semicolon"], BracketLeft: ["at"], BracketRight: ["star"],
    Backslash: ["equals"], Backquote: ["arrow_left"], IntlBackslash: ["arrow_left"],
    NumpadAdd: ["plus"], NumpadSubtract: ["minus"], NumpadMultiply: ["star"], NumpadDivide: ["slash"],
    NumpadDecimal: ["period"], Insert: ["pound"], End: ["arrow_up"],
  };
  for (let c = 65; c <= 90; c++) m["Key" + String.fromCharCode(c)] = [String.fromCharCode(c + 32)];
  for (let n = 0; n <= 9; n++) { m["Digit" + n] = [String(n)]; m["Numpad" + n] = [String(n)]; }
  return m;
})();
const MODIFIER_CODES = ["ShiftLeft", "ShiftRight", "ControlLeft", "ControlRight", "AltRight", "MetaLeft", "MetaRight", "CapsLock"];
const JOY_CODES = { ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right", Space: "fire", ControlRight: "fire" };
const PANEL_KEYS = [
  ["F1", ["f1"]], ["F2", ["left_shift", "f1"]], ["F3", ["f3"]], ["F4", ["left_shift", "f3"]],
  ["F5", ["f5"]], ["F6", ["left_shift", "f5"]], ["F7", ["f7"]], ["F8", ["left_shift", "f7"]],
  ["RUN/STOP", ["run_stop"]], ["RESTORE", ["restore"]], ["RETURN", ["return"]], ["SPACE", ["space"]],
  ["DEL", ["inst_del"]], ["HOME", ["clr_home"]], ["↑", ["left_shift", "cursor_up_down"]], ["↓", ["cursor_up_down"]],
  ["←", ["left_shift", "cursor_left_right"]], ["→", ["cursor_left_right"]], ["C=", ["commodore"]],
  ["Y", ["y"]], ["N", ["n"]], ["1", ["1"]], ["2", ["2"]],
];

function hasCap(target, need) {
  if (!need) return true;
  return !!target?.caps?.[need];
}

/** Im Hauptfenster gewählte Spiele (markierte, sonst das angezeigte) – fragt das Hauptfenster. */
function currentSelection() {
  const nonce = Math.random().toString(36).slice(2);
  return new Promise((resolve) => {
    let done = false;
    let unlisten = null;
    const finish = (sel) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      unlisten?.();
      resolve(sel);
    };
    const timer = setTimeout(() => finish([]), 1500);
    listen("panel-selection", (e) => {
      if (e.payload?.nonce === nonce) finish(e.payload.selection ?? []);
    }).then((u) => {
      unlisten = u;
      if (done) u();
      return emitTo("main", "panel-selection-request", { reply: thisWindow.label, nonce });
    }).catch(() => finish([]));
  });
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function panelPart(el, ei) {
  const label = el.label ? `<h4>${esc(pt(el.label))}</h4>` : "";
  switch (el.type) {
    case "screen":
      return `<div class="panel-screen" data-el="${ei}"><img alt=""><p class="meta msg"></p></div>`;
    case "joystick":
      return `<div class="panel-block" data-el="${ei}">${label || `<h4>${esc(t("Joystick"))}</h4>`}
        <div class="panel-row"><label class="inline">${esc(t("Port"))} <select class="joyport"><option>2</option><option>1</option></select></label>
        <label class="inline"><input type="checkbox" class="joykeys"> ${esc(t("Pfeiltasten und Leertaste als Joystick"))}</label></div>
        <div class="joypad">
          <button data-j="up,left">↖</button><button data-j="up">↑</button><button data-j="up,right">↗</button>
          <button data-j="left">←</button><button data-j="fire" class="fire">${esc(t("Feuer"))}</button><button data-j="right">→</button>
          <button data-j="down,left">↙</button><button data-j="down">↓</button><button data-j="down,right">↘</button>
        </div><p class="meta msg"></p></div>`;
    case "keyboard":
      return `<div class="panel-block" data-el="${ei}">${label || `<h4>${esc(t("Tasten"))}</h4>`}
        <div class="panel-keys">${PANEL_KEYS.map(([l], i) => `<button class="small" data-k="${i}">${esc(l)}</button>`).join("")}</div>
        <label class="inline"><input type="checkbox" class="pckeys"> ${esc(t("Tastatur des Rechners an den C64"))}</label>
        <p class="meta msg"></p></div>`;
    case "text":
      return `<div class="panel-block" data-el="${ei}">${label || `<h4>${esc(t("Text tippen"))}</h4>`}
        <div class="prow"><input class="ptext" spellcheck="false" autocomplete="off" placeholder='load"*",8,1'>
        <label class="inline"><input type="checkbox" class="penter" checked> ${esc(t("mit RETURN"))}</label>
        <button class="small ptype">${esc(t("Tippen"))}</button></div></div>`;
    case "buttons":
      return `<div class="panel-block" data-el="${ei}">${label}<div class="panel-buttons">
        ${el.buttons.map((b, bi) => `<button class="small" data-b="${bi}">${esc(pt(b.label))}</button>`).join("")}</div></div>`;
    default:
      return "";
  }
}

function openPanel(pv, d) {
  document.title = `${pt(pv.panel.title)} – Breadbin`;
  let targets = pv.targets;
  let targetId = targets.some((x) => x.id === pv.panel.target) ? pv.panel.target : targets[0]?.id;
  let open = true;
  let queue = Promise.resolve();
  const target = () => targets.find((x) => x.id === targetId);
  const status = (text, bad) => {
    const s = d.querySelector(".panel-status");
    s.textContent = text;
    s.classList.toggle("bad", !!bad);
  };
  /** Eingaben der Reihe nach schicken (Drücken vor Loslassen). */
  const send = (fn) => { queue = queue.then(fn).catch((e) => status(String(e), true)); return queue; };
  const input = (events) => {
    if (!targetId) return queue;
    const tg = targetId;
    return send(() => invoke("panel_input", { panel: pv.id, target: tg, events }));
  };

  d.innerHTML = `<div class="panel-row"><label class="inline">${esc(t("Ziel"))} <select class="ptarget"></select></label>
      <button class="small preload" title="${esc(t("Ziele neu lesen"))}">↻</button><span class="spacer"></span>
      <button class="small pclose">${esc(t("Schließen"))}</button></div>
    <p class="panel-status meta">${esc(t("Fenster offen lassen und in der Liste ein Spiel wählen, um es zu starten."))}</p>
    <div class="panel-body">${pv.panel.elements.map(panelPart).join("")}</div>`;

  const refreshCaps = () => {
    const tg = target();
    d.querySelectorAll("[data-el]").forEach((box) => {
      const el = pv.panel.elements[+box.dataset.el];
      const msg = box.querySelector(".msg");
      const enable = (ok) => box.querySelectorAll("button, input, select").forEach((b) => { b.disabled = !ok; });
      if (el.type === "joystick") {
        const ok = hasCap(tg, "joystick");
        enable(ok);
        msg.textContent = ok ? "" : t("Dieses Ziel nimmt keinen Joystick an.");
      } else if (el.type === "keyboard") {
        const ok = hasCap(tg, "keyboard");
        enable(ok);
        msg.textContent = !ok ? t("Dieses Ziel nimmt keine Tasten an.")
          : (tg?.kind === "vice" ? t("Nur über den Tastaturpuffer: wirkt in BASIC und Menüs, nicht in Spielen mit eigener Tastaturabfrage.") : "");
      } else if (el.type === "text") {
        enable(hasCap(tg, "text"));
      } else if (el.type === "buttons") {
        box.querySelectorAll("[data-b]").forEach((b) => { b.disabled = !hasCap(tg, el.buttons[+b.dataset.b].needs); });
      } else if (el.type === "screen" && !hasCap(tg, "screen")) {
        box.querySelector("img").removeAttribute("src");
        msg.textContent = t("Kein Bild für dieses Ziel.");
      }
    });
  };
  const sel = d.querySelector(".ptarget");
  const fillTargets = () => {
    if (!targets.some((x) => x.id === targetId)) targetId = targets[0]?.id;
    sel.innerHTML = "";
    for (const x of targets) sel.add(new Option(x.name, x.id, false, x.id === targetId));
    refreshCaps();
  };
  sel.addEventListener("change", () => {
    if (hasCap(target(), "joystick")) input([{ kind: "release_all" }]);
    targetId = sel.value;
    refreshCaps();
  });
  d.querySelector(".preload").addEventListener("click", async () => {
    try {
      targets = await invoke("panel_targets", { panel: pv.id });
      fillTargets();
    } catch (e) {
      status(String(e), true);
    }
  });

  // Bild: nacheinander abfragen (nie zwei Anfragen gleichzeitig), im Hintergrund pausieren.
  d.querySelectorAll(".panel-screen").forEach((box) => {
    const el = pv.panel.elements[+box.dataset.el];
    const img = box.querySelector("img");
    const msg = box.querySelector(".msg");
    const every = Math.max(200, el.interval_ms || 500);
    (async () => {
      while (open) {
        const tg = target();
        if (!document.hidden && hasCap(tg, "screen")) {
          const id = targetId;
          try {
            const url = await invoke("panel_screen", { panel: pv.id, target: id });
            if (open && id === targetId) { img.src = url; msg.textContent = ""; }
          } catch (e) {
            if (open && id === targetId) msg.textContent = t("Bild: {error}", { error: String(e) });
            await sleep(3000);
          }
        }
        await sleep(every);
      }
    })();
  });

  // Joystick: drücken und halten, loslassen beim Hochnehmen oder Verlassen des Knopfs.
  const port = () => +(d.querySelector(".joyport")?.value ?? 2);
  d.querySelectorAll(".joypad button").forEach((b) => {
    const inputs = b.dataset.j.split(",");
    b.addEventListener("pointerdown", (e) => {
      e.preventDefault();
      b.classList.add("down");
      input([{ kind: "joystick", port: port(), transition: "press", inputs }]);
    });
    const up = () => {
      if (!b.classList.contains("down")) return;
      b.classList.remove("down");
      input([{ kind: "joystick", port: port(), transition: "release", inputs }]);
    };
    b.addEventListener("pointerup", up);
    b.addEventListener("pointerleave", up);
  });

  // Tasten zum Anklicken. Ein „tap“ hält nur ~40 ms; manche Programme fragen seltener ab →
  // drücken, kurz halten, loslassen. VICE bekommt Tasten nur über den Tastaturpuffer (einmal).
  const tapKeys = (keys) => {
    if (target()?.kind === "vice" || keys[0] === "restore") {
      input([{ kind: "keyboard", transition: "tap", inputs: keys }]);
      return;
    }
    input([{ kind: "keyboard", transition: "press", inputs: keys }]);
    send(() => sleep(150));
    input([{ kind: "keyboard", transition: "release", inputs: keys }]);
  };
  d.querySelectorAll(".panel-keys [data-k]").forEach((b) => {
    b.addEventListener("click", () => tapKeys(PANEL_KEYS[+b.dataset.k][1]));
  });

  // Tastatur des Rechners und Pfeiltasten als Joystick (nur solange das Fenster den Fokus hat).
  const held = new Map();
  const joyHeld = new Set();
  const onKey = (e) => {
    if (!open) return;
    if (e.target.matches?.("input.ptext, select")) return;
    const down = e.type === "keydown";
    const joyKeys = d.querySelector(".joykeys")?.checked && hasCap(target(), "joystick");
    if (joyKeys && JOY_CODES[e.code]) {
      e.preventDefault();
      if (e.repeat) return;
      const dir = JOY_CODES[e.code];
      if (down === joyHeld.has(dir)) return;
      if (down) joyHeld.add(dir); else joyHeld.delete(dir);
      input([{ kind: "joystick", port: port(), transition: down ? "press" : "release", inputs: [dir] }]);
      return;
    }
    const pcKeys = d.querySelector(".pckeys")?.checked && hasCap(target(), "keyboard");
    if (!pcKeys || MODIFIER_CODES.includes(e.code)) return;
    if (down) {
      const base = PC_KEYS[e.code];
      if (!base) return;
      e.preventDefault();
      if (e.repeat || held.has(e.code)) return;
      const keys = e.shiftKey && !base.includes("left_shift") && base[0] !== "restore" ? ["left_shift", ...base] : base;
      if (target()?.kind === "vice" || keys[0] === "restore") {
        input([{ kind: "keyboard", transition: "tap", inputs: keys }]);
        return;
      }
      held.set(e.code, keys);
      input([{ kind: "keyboard", transition: "press", inputs: keys }]);
    } else if (held.has(e.code)) {
      e.preventDefault();
      const keys = held.get(e.code);
      held.delete(e.code);
      input([{ kind: "keyboard", transition: "release", inputs: keys }]);
    }
  };
  document.addEventListener("keydown", onKey, true);
  document.addEventListener("keyup", onKey, true);

  // Textzeile
  d.querySelectorAll(".ptype").forEach((b) => {
    const box = b.closest(".panel-block");
    const inp = box.querySelector(".ptext");
    const go = () => {
      const text = inp.value + (box.querySelector(".penter").checked ? "\n" : "");
      if (!text || !targetId) return;
      const tg = targetId;
      send(() => invoke("panel_text", { panel: pv.id, target: tg, text }).then(() => { inp.value = ""; }));
    };
    b.addEventListener("click", go);
    inp.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); go(); } });
  });

  // Knöpfe des Plugins
  d.querySelectorAll("[data-b]").forEach((b) => {
    const ei = +b.closest("[data-el]").dataset.el;
    const bi = +b.dataset.b;
    const def = pv.panel.elements[ei].buttons[bi];
    b.addEventListener("click", async () => {
      if (!targetId) return;
      if (def.confirm && !(await pAsk(pt(def.confirm), pt(def.label), pt(def.label)))) return;
      status(t("{name} läuft …", { name: pt(def.label) }));
      try {
        const msgs = await invoke("panel_button", {
          panel: pv.id, target: targetId, element: ei, button: bi, selection: await currentSelection(),
        });
        status(msgs.map(pt).join(" · "));
      } catch (e) {
        status(String(e), true);
      }
    });
  });

  // Schließen räumt Breadbin selbst auf (Eingaben loslassen, Videostrom aus, Plugin beenden).
  d.querySelector(".pclose").addEventListener("click", () => thisWindow.close());
  fillTargets();
}

(async () => {
  translateDom();
  // Gestaltung der Plugins gilt auch hier.
  invoke("plugin_styles").then((r) => applyPluginStyles(r.styles)).catch(() => {});
  const root = document.getElementById("panel");
  const id = Number(new URLSearchParams(location.search).get("id"));
  try {
    openPanel(await invoke("panel_view", { panel: id }), root);
  } catch (e) {
    root.innerHTML = `<p class="panel-status bad">${esc(String(e))}</p>`;
  }
})();
