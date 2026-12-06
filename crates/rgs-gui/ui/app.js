// SPDX-License-Identifier: AGPL-3.0-or-later
// RetroGameSync desktop UI (German). Plain DOM, no framework. All data is inserted with textContent;
// innerHTML is used only for the static icon strings below.
"use strict";

const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);

const ICONS = {
  refresh: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M20 11a8 8 0 1 0-2.3 5.7"/><path d="M20 4v7h-7"/></svg>',
  chevron: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="m9 6 6 6-6 6"/></svg>',
};

// info: app_info (version, setup state, folders). setup: { mode: "first"|"change", candidates, picked, selected, firstBackup }.
const state = { ov: null, info: null, setup: null, selected: null, busy: false, loadError: null, session: null };

// ------------------------------------------------------------------ helpers

function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (v === undefined || v === null || v === false) continue;
    if (k === "class") node.className = v;
    else if (k === "text") node.textContent = v;
    else if (k.startsWith("on")) node.addEventListener(k.slice(2), v);
    else node.setAttribute(k, v === true ? "" : v);
  }
  for (const c of children.flat()) if (c !== null && c !== undefined && c !== false) node.append(c);
  return node;
}

function icon(name, cls) {
  const s = el("span", { class: cls, "aria-hidden": "true" });
  s.innerHTML = ICONS[name];
  s.style.display = "inline-flex";
  return s;
}

const dateFmt = new Intl.DateTimeFormat("de-DE", { dateStyle: "medium", timeStyle: "short" });
const numFmt = new Intl.NumberFormat("de-DE", { maximumFractionDigits: 1 });
const fmtTime = (unix) => (unix == null ? "" : dateFmt.format(new Date(unix * 1000)));
function fmtSize(bytes) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.ceil(bytes / 1024)} KB`;
  return `${numFmt.format(bytes / 1024 / 1024)} MB`;
}
const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;
const versions = (n) => plural(n, "Version", "Versionen");

function cardKindLabel(kind) {
  return { folder: "Ordnerkarte", raw: "Kartendatei", no_ecc: "Kartendatei (ohne ECC)" }[kind] || kind;
}

/// Stored "reason" texts are written in English by the engine; show the known ones in German.
function reasonText(r) {
  if (r === "manual" || r === "manual (app)") return "manuell gesichert";
  if (r.startsWith("pre-restore")) return "vor einer Wiederherstellung";
  if (r === "before launch") return "vor dem Spielstart";
  if (r.startsWith("launch") || r.startsWith("after")) return "nach dem Spielen";
  if (r.startsWith("crash leftover")) return "Absturzrest";
  if (r.startsWith("converted")) return "aus Absturzrest umgewandelt";
  return r;
}

function statusOf(unit) {
  if (!unit) return null;
  if (!unit.status) return { cls: "gone", text: "Nicht mehr vorhanden" };
  switch (unit.status.status) {
    case "new": return { cls: "new", text: "Nicht gesichert" };
    case "unchanged": return { cls: "unchanged", text: "Gesichert" };
    case "changed": return { cls: "changed", text: unit.checksum_only ? "Geändert (nur Prüfsumme)" : "Seit Sicherung geändert" };
    default: return { cls: "unreadable", text: "Nicht lesbar" };
  }
}

function statusEl(unit) {
  const s = statusOf(unit);
  return s ? el("span", { class: `status ${s.cls}`, text: s.text }) : null;
}

function pcsx2Running(ov) {
  if (!ov) return null;
  if (ov.pcsx2_running.Err !== undefined) return "unknown";
  return ov.pcsx2_running.Ok.length > 0 ? "running" : "closed";
}

function blockerText(b) {
  switch (b.code) {
    case "pcsx2_running": return "PCSX2 läuft. Bitte PCSX2 zuerst beenden.";
    case "folder_card_missing": return "Die Ordnerkarte dieses Spielstands gibt es hier nicht mehr.";
    case "crash_leftover": return "Absturzreste werden nie direkt zurückgespielt (Befehlszeile: rgs orphan).";
    case "blocking_finding": return `Im PCSX2-Ordner gibt es ein Problem, das zuerst gelöst werden muss: ${b.message}`;
    default: return b.message;
  }
}

function toast(text, ms = 4500) {
  const t = document.getElementById("toast");
  t.textContent = text;
  t.hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => (t.hidden = true), ms);
}

const basename = (p) => p.split(/[\\/]/).pop();

function errText(e) {
  const s = typeof e === "string" ? e : (e && e.message) || String(e);
  if (s.startsWith("not starting PCSX2: ")) return `PCSX2 wurde nicht gestartet, damit nichts verloren geht: ${s.slice(20)}`;
  if (s.startsWith("no game image known")) return "Für diesen Spielstand ist kein Spiel bekannt. Bitte die Spieldatei auswählen.";
  if (s === "PCSX2 not found") return "PCSX2 wurde nicht gefunden. Bitte das PCSX2-Programm auswählen.";
  if (s.startsWith("a game session is already running")) return "Es läuft bereits ein Spiel.";
  if (/pcsx2.*running|running.*pcsx2/i.test(s)) return "PCSX2 läuft. Bitte PCSX2 zuerst beenden.";
  if (/another RetroGameSync|lock/i.test(s)) return `Eine andere RetroGameSync-Aktion läuft gerade (${s}).`;
  if (s === "location_fixed") return "Der PCSX2-Ordner ist beim Start der App fest vorgegeben und kann hier nicht geändert werden.";
  if (s.startsWith("not_a_pcsx2_folder: ")) return `In ${s.slice(20)} wurde kein PCSX2-Ordner gefunden (keine Einstellungen und keine Speicherkarten).`;
  if (s === "no_log_yet") return "Es gibt noch keine Protokolldatei.";
  if (s.startsWith("forbidden_option: ")) return `Die Option ${s.slice(18)} ist nicht erlaubt, weil sie Ordner, Spiel oder Spielstand an RetroGameSync vorbei ändern würde.`;
  if (s.startsWith("unclosed quote")) return "Bei den PCSX2-Optionen fehlt ein schließendes Anführungszeichen.";
  return s;
}

// ------------------------------------------------------------------ data

async function load({ quiet = false } = {}) {
  if (!quiet) renderMain(true);
  try {
    state.info = await invoke("app_info");
  } catch (e) {
    state.info = null;
  }
  if (state.info?.setup_required && !state.setup) state.setup = { mode: "first", firstBackup: true };
  if (state.setup) {
    await loadSetup();
    render();
    return;
  }
  try {
    state.ov = await invoke("overview");
    state.session = await invoke("session_state");
    state.loadError = null;
  } catch (e) {
    state.ov = null;
    state.loadError = errText(e);
  }
  const ids = navItems().map((n) => n.id);
  if (!ids.includes(state.selected)) state.selected = ids[0] || null;
  render();
}

function navItems() {
  if (state.setup) return [];
  const appItems = state.info ? [
    { id: "settings", title: "Einstellungen", sub: "Ordner, Sicherungen, Protokoll", section: "App" },
    { id: "about", title: "Über RetroGameSync", sub: `Version ${state.info.version}`, section: "App" },
  ] : [];
  const ov = state.ov;
  if (!ov) return appItems;
  const items = [{ id: "games", title: "Spiele", sub: plural(ov.games.length, "Spiel", "Spiele"), section: "Bibliothek" }];
  items.push(...ov.cards.map((c) => ({ id: `card:${c.card_id}`, title: c.card_id, sub: cardSubtitle(c), section: "Speicherkarten" })));
  if (ov.gone.length) items.push({ id: "gone", title: "Entfernte Spielstände", sub: plural(ov.gone.length, "Spielstand", "Spielstände"), section: "Verlauf" });
  const attention = ov.leftovers.length + ov.open_restores.length + ov.findings.filter((f) => f.severity === "error").length;
  if (attention) items.push({ id: "attention", title: "Bitte prüfen", sub: plural(attention, "Eintrag", "Einträge"), section: "Verlauf" });
  return items.concat(appItems);
}

function slotLabel(ref) {
  return ref.replace(/ \(.*\)$/, "");
}

function cardSubtitle(c) {
  const parts = [c.kind === "folder" ? "Ordner" : "Datei"];
  if (!c.formatted) parts.push("nicht formatiert");
  else parts.push(plural(c.saves.length, "Spielstand", "Spielstände"));
  if (c.referenced_by.length) parts.push(c.referenced_by.map(slotLabel).join(", "));
  return parts.join(" · ");
}

// ------------------------------------------------------------------ render

function render() {
  renderToolbar();
  renderSidebar();
  renderMain(false);
}

function renderToolbar() {
  const ov = state.ov;
  document.getElementById("data-root").textContent = ov ? ov.data_root : "";
  const s = document.getElementById("pcsx2-state");
  const run = state.session ? "session" : pcsx2Running(ov);
  s.className = "state " + ({ closed: "ok", running: "busy", session: "busy", unknown: "bad" }[run] || "");
  s.textContent = { closed: "PCSX2 beendet", running: "PCSX2 läuft", session: "Spiel läuft", unknown: "PCSX2-Status unbekannt" }[run] || "";
  const b = document.getElementById("backup");
  b.disabled = state.busy || !ov || Boolean(state.setup) || run !== "closed";
  b.title = run === "running" || run === "session" ? "Bitte PCSX2 zuerst beenden. Speicherkarten könnten gerade beschrieben werden." : "";
}

function renderSidebar() {
  const nav = document.getElementById("sidebar");
  nav.replaceChildren();
  let section = null;
  for (const item of navItems()) {
    if (item.section !== section) {
      section = item.section;
      nav.append(el("h3", { text: section }));
    }
    nav.append(
      el("button", {
        class: "nav-item", type: "button", "aria-current": item.id === state.selected ? "true" : "false",
        onclick: () => { state.selected = item.id; render(); document.getElementById("main").focus(); },
      }, el("span", { text: item.title }), el("span", { class: "subtle", text: item.sub }))
    );
  }
}

function renderMain(loading) {
  const main = document.getElementById("main");
  main.replaceChildren();
  if (state.setup && !loading) {
    renderSetup(main);
    return;
  }
  if (loading && !state.ov) {
    main.append(el("div", { class: "empty" }, el("div", { class: "spinner centered" })));
    return;
  }
  if (state.selected === "settings") return renderSettings(main);
  if (state.selected === "about") return renderAbout(main);
  if (state.loadError) {
    main.append(el("div", { class: "empty" },
      el("h2", { text: "PCSX2-Ordner konnte nicht gelesen werden" }),
      el("p", { text: state.loadError }),
      el("p", {},
        el("button", { class: "button spaced", type: "button", onclick: () => load(), text: "Erneut versuchen" }),
        state.info && !state.info.location_fixed ? " " : null,
        state.info && !state.info.location_fixed ? el("button", { class: "button spaced", type: "button", onclick: startChangeFolder, text: "Anderen Ordner wählen…" }) : null)));
    return;
  }
  const ov = state.ov;
  if (!ov) return;
  if (!ov.cards.length && !ov.gone.length && !ov.games.length) {
    main.append(el("div", { class: "empty" },
      el("h2", { text: "Keine Speicherkarten" }),
      el("p", { text: `In ${ov.memcards_dir} wurden keine Speicherkarten gefunden.` })));
    return;
  }
  if (state.session) main.append(sessionBanner(state.session));
  if (!ov.pcsx2_exe) {
    main.append(el("div", { class: "note" },
      el("span", { class: "row-main", text: "PCSX2 wurde nicht gefunden. Zum Spielen bitte das PCSX2-Programm auswählen." }),
      el("button", { class: "button plain", type: "button", onclick: choosePcsx2, text: "PCSX2 auswählen…" })));
  }
  for (const f of ov.findings.filter((f) => f.severity === "error")) {
    main.append(el("div", { class: "note error" }, el("span", { text: f.message })));
  }
  if (ov.open_restores.length) {
    main.append(el("div", { class: "note warning" }, el("span", { text: "Eine Wiederherstellung wurde unterbrochen. Sie wird vor der nächsten Sicherung oder Wiederherstellung automatisch abgeschlossen oder zurückgenommen." })));
  }
  if (state.selected === "games") renderGames(main, ov);
  else if (state.selected?.startsWith("card:")) renderCard(main, ov.cards.find((c) => `card:${c.card_id}` === state.selected));
  else if (state.selected === "gone") renderGone(main, ov.gone);
  else if (state.selected === "attention") renderAttention(main, ov);
}

/// Saves on all cards whose serial matches, with the card they are on.
function savesOfGame(ov, serial) {
  const out = [];
  for (const c of ov.cards) {
    for (const s of c.saves) if (s.serial && s.serial.toUpperCase() === serial.toUpperCase()) out.push({ card: c, save: s });
  }
  return out;
}

function renderGames(main, ov) {
  main.append(el("div", { class: "page-head" }, el("h2", { text: "Spiele" })));
  const gl = ov.game_list;
  const meta = gl.state === "loaded" ? `${plural(ov.games.length, "Spiel", "Spiele")} · aus der PCSX2-Spieleliste` : plural(ov.games.length, "Spiel", "Spiele");
  main.append(el("p", { class: "subtle page-meta", text: meta }));
  if (gl.state === "missing") {
    main.append(el("div", { class: "note" }, el("span", { text: "PCSX2 hat in diesem Ordner noch keine Spieleliste. Richte in PCSX2 unter Einstellungen › Spieleliste deinen Spieleordner ein und öffne PCSX2 einmal; danach erscheinen deine Spiele hier." })));
  } else if (gl.state === "unreadable") {
    main.append(el("div", { class: "note warning" }, el("span", { text: `Die PCSX2-Spieleliste konnte nicht gelesen werden (${gl.detail}). Spiele lassen sich weiterhin über einen Spielstand auswählen.` })));
  }
  if (!ov.games.length) return;

  const search = el("input", { class: "search", type: "search", placeholder: "Suchen", "aria-label": "Spiele durchsuchen", value: state.gameFilter || "" });
  const list = el("div", { class: "group" });
  const fill = () => {
    const q = (state.gameFilter || "").trim().toLowerCase();
    const games = ov.games.filter((g) => !q || (g.title || "").toLowerCase().includes(q) || g.serial.toLowerCase().includes(q) || basename(g.path).toLowerCase().includes(q));
    list.replaceChildren(...(games.length ? games.map((g) => gameRow(ov, g)) : [el("div", { class: "row" }, el("span", { class: "row-sub", text: "Kein Spiel gefunden." }))]));
  };
  search.addEventListener("input", () => { state.gameFilter = search.value; fill(); });
  fill();
  if (ov.games.length > 8) main.append(search);
  main.append(list);
}

function gameRow(ov, g) {
  const title = g.title || basename(g.path);
  const saves = savesOfGame(ov, g.serial);
  const savesText = saves.length
    ? `${plural(saves.length, "Spielstand", "Spielstände")} auf ${[...new Set(saves.map((x) => x.card.card_id))].join(", ")}`
    : "Noch kein Spielstand";
  const pseudo = { serial: g.serial, game: { path: g.path, title: g.title, source: g.source, alternatives: 0 } };
  return el("div", {
    class: "row clickable", role: "button", tabindex: "0",
    onclick: (e) => { if (!e.target.closest("button")) openGame(ov, g); },
    onkeydown: (e) => { if ((e.key === "Enter" || e.key === " ") && e.target === e.currentTarget) { e.preventDefault(); openGame(ov, g); } },
  },
    el("div", { class: "row-main" },
      el("div", { class: "row-title", text: title, title: g.path }),
      el("div", { class: "row-sub", text: `${g.serial} · ${savesText}` })),
    el("span", { class: "row-end" }, playButton(pseudo), icon("chevron", "chevron")));
}

function openGame(ov, g) {
  const title = g.title || basename(g.path);
  const saves = savesOfGame(ov, g.serial);
  const pseudo = { serial: g.serial, game: { path: g.path, title: g.title, source: g.source, alternatives: 0 } };
  const canPlay = !state.session && pcsx2Running(ov) === "closed" && ov.pcsx2_exe;
  openSheet(() => [
    el("h2", { id: "sheet-title", text: title }),
    el("p", { class: "subtle", text: `${g.serial} · ${basename(g.path)}` }),
    el("h3", { class: "group-title", text: "Spielstände" }),
    el("div", { class: "group" }, saves.length
      ? saves.map(({ card, save }) => el("button", {
          class: "row", type: "button",
          onclick: () => { closeSheet(); state.selected = `card:${card.card_id}`; render(); },
        },
          el("div", { class: "row-main" },
            el("div", { class: "row-title", text: save.title || save.name }),
            el("div", { class: "row-sub", text: [card.card_id, save.modified != null ? fmtTime(save.modified) : null].filter(Boolean).join(" · ") })),
          el("span", { class: "row-end" }, save.unit ? statusEl(save.unit) : null, icon("chevron", "chevron"))))
      : el("div", { class: "row" }, el("span", { class: "row-sub", text: "Noch kein Spielstand. Nach dem ersten Speichern im Spiel erscheint er hier und wird gesichert." }))),
    ...gameSection(pseudo),
    el("div", { class: "sheet-actions" },
      el("button", { class: "button", type: "button", "data-autofocus": true, onclick: closeSheet, text: "Fertig" }),
      el("button", { class: "button primary", type: "button", disabled: !canPlay, onclick: () => { closeSheet(); play(g.serial); }, text: "Spielen" })),
  ]);
}

function renderCard(main, card) {
  if (!card) return;
  main.append(el("div", { class: "page-head" }, el("h2", { text: card.card_id })));
  const meta = [cardKindLabel(card.kind)];
  if (card.referenced_by.length) meta.push(`In ${card.referenced_by.map(slotLabel).join(", ")}`);
  main.append(el("p", { class: "subtle page-meta", text: meta.join(" · ") }));

  if (!card.formatted) {
    main.append(el("div", { class: "empty" }, el("h2", { text: "Nicht formatiert" }), el("p", { text: "PCSX2 formatiert eine Karte, sobald ein Spiel oder das BIOS sie zum ersten Mal benutzt." })));
    return;
  }

  const isImage = card.kind !== "folder";
  if (isImage && card.card_unit) {
    main.append(el("div", { class: "note" }, el("span", {
      text: "Diese Karte ist eine einzelne Datei. Sie wird als Ganzes gesichert und wiederhergestellt: Eine ältere Version bringt alle Spielstände darauf in den damaligen Zustand zurück.",
    })));
    main.append(el("div", { class: "group" }, unitRow("Versionen der Karte", card.card_unit, `${card.card_id}`)));
  }
  if (card.read_error) {
    main.append(el("div", { class: "note error" }, el("span", { text: `Die Spielstände konnten nicht gelesen werden: ${card.read_error}` })));
  }

  main.append(el("h3", { class: "group-title", text: "Spielstände" }));
  if (!card.saves.length) {
    main.append(el("div", { class: "group" }, el("div", { class: "row" }, el("span", { class: "row-sub", text: "Keine Spielstände auf dieser Karte." }))));
  } else {
    main.append(el("div", { class: "group" }, card.saves.map((s) => saveRow(s, isImage))));
  }

  if (!isImage && card.card_unit) {
    main.append(el("h3", { class: "group-title", text: "Kartendaten" }));
    main.append(el("div", { class: "group" }, unitRow("Formatdaten der Karte", card.card_unit, `${card.card_id} (Formatdaten)`)));
  }
}

function saveRow(s, isImage) {
  const title = s.title || s.name;
  const sub = [s.serial, fmtSize(s.size), s.modified != null ? fmtTime(s.modified) : null].filter(Boolean).join(" · ");
  const gameLine = s.serial ? (s.game ? `Spiel: ${s.game.title || basename(s.game.path)}` : "Kein Spiel zugeordnet") : null;
  const body = el("div", { class: "row-main" },
    el("div", { class: "row-title", text: title, title: s.name }),
    el("div", { class: "row-sub", text: sub }),
    gameLine ? el("div", { class: "row-sub", text: gameLine, title: s.game ? s.game.path : "" }) : null);
  const hasVersions = !isImage && s.unit;
  const end = el("span", { class: "row-end" },
    hasVersions ? statusEl(s.unit) : null,
    hasVersions ? versions(s.unit.versions.length) : null,
    playButton(s),
    icon("chevron", "chevron"));
  const open = () => (hasVersions ? openVersions(s.unit, title, s) : openGameSheet(s, title));
  return el("div", {
    class: "row clickable", role: "button", tabindex: "0",
    onclick: (e) => { if (!e.target.closest("button")) open(); },
    onkeydown: (e) => { if ((e.key === "Enter" || e.key === " ") && e.target === e.currentTarget) { e.preventDefault(); open(); } },
  }, body, end);
}

/// "Spielen" for a known game, "Spiel wählen…" otherwise; disabled while PCSX2 or a session runs.
function playButton(s) {
  if (!s.serial) return null;
  if (state.session) {
    const mine = state.session.serial.toUpperCase() === s.serial.toUpperCase();
    return el("button", { class: "button", type: "button", disabled: true, text: mine ? "Läuft…" : "Spielen" });
  }
  if (!s.game) return el("button", { class: "button plain", type: "button", onclick: () => chooseGame(s.serial), text: "Spiel wählen…" });
  const run = pcsx2Running(state.ov);
  const blocked = run !== "closed" ? "Bitte PCSX2 zuerst beenden." : !state.ov.pcsx2_exe ? "PCSX2 wurde nicht gefunden." : "";
  return el("button", {
    class: "button", type: "button", disabled: Boolean(blocked) || state.busy,
    title: blocked || `${s.game.path}\nVorher und nachher wird automatisch gesichert.`,
    onclick: () => play(s.serial), text: "Spielen",
  });
}

function gameSection(s) {
  if (!s || !s.serial) return [];
  const g = s.game;
  const src = g ? (g.source === "chosen" ? "selbst ausgewählt" : "aus der PCSX2-Spieleliste") : null;
  const extra = g && g.alternatives ? ` · ${g.alternatives} weitere Kopie(n) in der Spieleliste` : "";
  return [
    el("h3", { class: "group-title", text: "Spiel" }),
    el("div", { class: "group" }, el("div", { class: "row" },
      el("div", { class: "row-main" },
        el("div", { class: "row-title", text: g ? (g.title || basename(g.path)) : "Kein Spiel zugeordnet", title: g ? g.path : "" }),
        el("div", { class: "row-sub", text: g ? `${src}${extra}` : `Seriennummer ${s.serial}` })),
      el("span", { class: "row-end" },
        g && g.source === "chosen" ? el("button", { class: "button plain", type: "button", onclick: () => clearGame(s.serial), text: "Zurücksetzen" }) : null,
        el("button", { class: "button plain", type: "button", onclick: () => chooseGame(s.serial), text: g ? "Andere Datei…" : "Spiel wählen…" })))),
    el("p", { class: "subtle spaced", text: "„Spielen“ sichert zuerst alle Spielstände, startet dann PCSX2 mit diesem Spiel und sichert nach dem Beenden erneut. Den Spielstand lädst du wie gewohnt im Spiel." }),
  ];
}

function openGameSheet(s, title) {
  openSheet(() => [
    el("h2", { id: "sheet-title", text: title }),
    el("p", { class: "subtle", text: "Spielstand auf einer Kartendatei. Versionen gibt es für die ganze Karte." }),
    ...gameSection(s),
    el("div", { class: "sheet-actions" },
      el("button", { class: "button", type: "button", "data-autofocus": true, onclick: closeSheet, text: "Fertig" }),
      s.game ? el("button", { class: "button primary", type: "button", disabled: Boolean(state.session) || pcsx2Running(state.ov) !== "closed" || !state.ov.pcsx2_exe, onclick: () => { closeSheet(); play(s.serial); }, text: "Spielen" }) : null),
  ]);
}

function sessionBanner(sn) {
  const name = sn.title || basename(sn.game);
  const text = {
    backing_up: `${name}: Spielstände werden vor dem Start gesichert…`,
    started: `${name} läuft in PCSX2. Lade deinen Spielstand im Spiel. Nach dem Beenden von PCSX2 wird automatisch gesichert.`,
    exited: `${name}: PCSX2 wurde beendet. Spielstände werden gesichert…`,
    waiting_for_other_pcsx2: `${name}: Ein weiteres PCSX2-Fenster läuft noch. Gesichert wird, sobald es beendet ist.`,
    backing_up_after: `${name}: Spielstände werden nach dem Spielen gesichert…`,
  }[sn.step.step] || name;
  return el("div", { class: "note warning" }, el("div", { class: "spinner" }), el("span", { text }));
}

function unitRow(title, unit, sheetTitle, sub) {
  const subText = sub || (unit.versions.length ? `Zuletzt gesichert ${fmtTime(unit.versions[0].created_at)}` : "Noch nicht gesichert");
  return el("button", { class: "row", type: "button", onclick: () => openVersions(unit, sheetTitle) },
    el("div", { class: "row-main" }, el("div", { class: "row-title", text: title }), el("div", { class: "row-sub", text: subText })),
    el("span", { class: "row-end" }, statusEl(unit), versions(unit.versions.length), icon("chevron", "chevron")));
}

function renderGone(main, gone) {
  main.append(el("div", { class: "page-head" }, el("h2", { text: "Entfernte Spielstände" })));
  main.append(el("p", { class: "subtle page-meta", text: "Diese Spielstände sind auf keiner Speicherkarte mehr. Ihre gesicherten Versionen bleiben erhalten." }));
  main.append(el("div", { class: "group" }, gone.map((u) => unitRow(u.unit_key, u, u.label, u.card_id))));
}

function renderAttention(main, ov) {
  main.append(el("div", { class: "page-head" }, el("h2", { text: "Bitte prüfen" })));
  main.append(el("p", { class: "subtle page-meta", text: "Hier wird nichts automatisch verändert." }));
  if (ov.leftovers.length) {
    main.append(el("h3", { class: "group-title", text: "Absturzreste" }));
    main.append(el("div", { class: "note" }, el("span", {
      text: "PCSX2 hat eine temporäre Kartendatei hinterlassen, zum Beispiel nach einem Absturz. Sie kann neuere Daten als die Karte enthalten. Erst sichern, dann über die Befehlszeile auflösen: rgs orphan --card <Name> --convert oder --discard.",
    })));
    main.append(el("div", { class: "group" }, ov.leftovers.map((u) => el("div", { class: "row" },
      el("div", { class: "row-main" }, el("div", { class: "row-title", text: u.unit_key }), el("div", { class: "row-sub", text: `Gehört zu ${u.card_id}` })),
      el("span", { class: "row-end" }, statusEl(u), versions(u.versions.length))))));
  }
  if (ov.open_restores.length) {
    main.append(el("h3", { class: "group-title", text: "Unterbrochene Wiederherstellungen" }));
    main.append(el("div", { class: "group" }, ov.open_restores.map((j) => el("div", { class: "row" },
      el("div", { class: "row-main" }, el("div", { class: "row-title", text: j.target }), el("div", { class: "row-sub", text: `${j.state}: ${j.detail}` }))))));
  }
}

// ------------------------------------------------------------------ setup, settings, about

const choiceKey = (c) => JSON.stringify(c);

function choiceLabel(c) {
  return { default: "Standardordner von PCSX2", portable: "Portables PCSX2", folder: "Selbst gewählter Ordner" }[c.mode] || c.mode;
}

async function loadSetup() {
  try {
    state.setup.candidates = await invoke("setup_candidates");
  } catch (e) {
    state.setup.candidates = [];
    state.setup.error = errText(e);
  }
  const all = setupOptions();
  if (!all.some((c) => choiceKey(c.choice) === state.setup.selected)) {
    const first = all.find((c) => c.exists && (c.has_settings || c.cards > 0));
    state.setup.selected = first ? choiceKey(first.choice) : null;
  }
}

function setupOptions() {
  const s = state.setup;
  const list = [...(s.candidates || [])];
  if (s.picked && !list.some((c) => choiceKey(c.choice) === choiceKey(s.picked.choice))) list.push(s.picked);
  return list;
}

const usable = (c) => c.exists && (c.has_settings || c.cards > 0);

function candidateSub(c) {
  if (!c.exists) return "Nicht vorhanden";
  if (!usable(c)) return "Kein PCSX2-Ordner (keine Einstellungen, keine Speicherkarten)";
  return c.cards ? `${plural(c.cards, "Speicherkarte", "Speicherkarten")} gefunden` : "PCSX2-Einstellungen gefunden, noch keine Speicherkarte";
}

function renderSetup(main) {
  const s = state.setup;
  const first = s.mode === "first";
  if (first) main.append(el("img", { class: "brand-icon", src: "assets/app-icon.png", alt: "" }));
  main.append(el("div", { class: "page-head" }, el("h2", { text: first ? "Willkommen bei RetroGameSync" : "PCSX2-Ordner ändern" })));
  main.append(el("p", { class: "subtle page-meta", text: first
    ? "RetroGameSync sichert die Spielstände deiner PS2-Speicherkarten aus PCSX2 und kann jede gesicherte Version wiederherstellen. Wähle zuerst den PCSX2-Ordner, um den es gehen soll. Bis du bestätigst, wird nichts gesichert oder verändert."
    : "Gesicherte Versionen bleiben erhalten; sie gehören zum jeweiligen Ordner." }));
  if (s.error) main.append(el("div", { class: "note error" }, el("span", { text: s.error })));
  const options = setupOptions();
  if (!options.some(usable)) {
    main.append(el("div", { class: "note warning" }, el("span", {
      text: "Hier wurde noch kein PCSX2-Ordner gefunden. Starte PCSX2 einmal, damit es seinen Ordner anlegt, oder wähle den Ordner selbst aus.",
    })));
  }
  main.append(el("div", { class: "group" },
    options.map((c) => {
      const key = choiceKey(c.choice);
      const on = key === s.selected;
      return el("button", {
        class: "row choice", type: "button", "aria-pressed": on ? "true" : "false", disabled: !usable(c),
        onclick: () => { s.selected = key; render(); },
      },
        el("span", { class: "check", "aria-hidden": "true" }),
        el("div", { class: "row-main" },
          el("div", { class: "row-title", text: choiceLabel(c.choice) }),
          el("div", { class: "row-sub", text: c.data_root, title: c.data_root }),
          el("div", { class: "row-sub", text: candidateSub(c) })));
    }),
    el("button", { class: "row", type: "button", onclick: pickFolder },
      el("div", { class: "row-main" }, el("div", { class: "row-title accent", text: "Anderen Ordner wählen…" })),
      icon("chevron", "chevron"))));
  const sel = options.find((c) => choiceKey(c.choice) === s.selected);
  if (sel && !sel.can_launch) {
    main.append(el("div", { class: "note warning spaced" }, el("span", {
      text: "Mit diesem Ordner können Spiele nicht über RetroGameSync gestartet werden, weil PCSX2 nur Ordner mit dem Namen „PCSX2“ übernimmt. Sichern und Wiederherstellen funktionieren.",
    })));
  }
  main.append(el("label", { class: "toggle spaced" },
    el("input", { type: "checkbox", checked: s.firstBackup, onchange: (e) => { s.firstBackup = e.target.checked; } }),
    el("span", { text: first ? "Danach gleich eine erste Sicherung anlegen (nur wenn PCSX2 beendet ist)" : "Danach gleich sichern (nur wenn PCSX2 beendet ist)" })));
  main.append(el("div", { class: "sheet-actions" },
    first ? null : el("button", { class: "button", type: "button", onclick: () => { state.setup = null; load(); }, text: "Abbrechen" }),
    el("button", { class: "button primary", type: "button", disabled: !sel || state.busy, onclick: () => confirmSetup(sel), text: "Diesen Ordner verwenden" })));
}

async function pickFolder() {
  try {
    const c = await invoke("pick_data_folder");
    if (!c) return;
    if (!usable(c)) {
      toast(`In ${c.data_root} wurde kein PCSX2-Ordner gefunden. Wähle den Ordner „PCSX2“ (mit den Unterordnern „inis“ und „memcards“).`, 9000);
      return;
    }
    state.setup.picked = c;
    state.setup.selected = choiceKey(c.choice);
    render();
  } catch (e) {
    toast(`Auswahl fehlgeschlagen: ${errText(e)}`, 9000);
  }
}

async function confirmSetup(c) {
  state.busy = true;
  render();
  try {
    await invoke("set_location", { choice: c.choice });
  } catch (e) {
    state.busy = false;
    toast(errText(e), 9000);
    render();
    return;
  }
  const backup = state.setup.firstBackup;
  state.busy = false;
  state.setup = null;
  state.selected = null;
  await load();
  if (backup && state.ov && pcsx2Running(state.ov) === "closed") await backupNow();
}

function startChangeFolder() {
  if (state.session) return toast("Während ein Spiel läuft, kann der Ordner nicht geändert werden.");
  state.setup = { mode: "change", firstBackup: false, selected: state.info?.choice ? choiceKey(state.info.choice) : null };
  load();
}

function settingRow(title, value, sub, button) {
  return el("div", { class: "row" },
    el("div", { class: "row-main" },
      el("div", { class: "row-title", text: title }),
      value ? el("div", { class: "row-sub", text: value, title: value }) : null,
      sub ? el("div", { class: "row-sub", text: sub }) : null),
    button ? el("span", { class: "row-end" }, button) : null);
}

function renderSettings(main) {
  const info = state.info;
  const ov = state.ov;
  main.append(el("div", { class: "page-head" }, el("h2", { text: "Einstellungen" })));
  main.append(el("p", { class: "subtle page-meta", text: "RetroGameSync verändert nie die Einstellungen von PCSX2." }));
  if (!info) return;

  main.append(el("h3", { class: "group-title", text: "PCSX2" }));
  const folderSub = info.location_fixed ? "Beim Start der App fest vorgegeben" : info.choice ? choiceLabel(info.choice) : "";
  main.append(el("div", { class: "group" },
    settingRow("Datenordner", ov ? ov.data_root : "", folderSub,
      info.location_fixed ? null : el("button", { class: "button plain", type: "button", disabled: Boolean(state.session), onclick: startChangeFolder, text: "Ändern…" })),
    settingRow("Programm", ov?.pcsx2_exe || "Nicht gefunden", "Wird zum Starten von Spielen verwendet.",
      el("button", { class: "button plain", type: "button", onclick: async () => { await choosePcsx2(); }, text: "Ändern…" }))));

  main.append(el("h3", { class: "group-title", text: "Spielstart" }));
  const lo = { ...(info.launch_options || { fullscreen: false, fastboot: false, bigpicture: false, extra: "" }) };
  const save = async () => {
    try {
      await invoke("set_launch_options", { options: lo });
      info.launch_options = { ...lo };
      toast("Startoptionen gespeichert. Sie gelten ab dem nächsten „Spielen“.");
    } catch (e) {
      lo.extra = info.launch_options?.extra || ""; // keep the last stored, valid extra options
      toast(errText(e), 9000);
    }
  };
  const toggleRow = (key, title, sub) => el("label", { class: "row clickable" },
    el("div", { class: "row-main" }, el("div", { class: "row-title", text: title }), el("div", { class: "row-sub", text: sub })),
    el("input", { type: "checkbox", class: "switch", checked: lo[key], onchange: (e) => { lo[key] = e.target.checked; save(); } }));
  const extra = el("input", { class: "field mono", type: "text", value: lo.extra, placeholder: "Optionen, durch Leerzeichen getrennt", spellcheck: "false", "aria-label": "Weitere PCSX2-Optionen" });
  main.append(el("div", { class: "group" },
    toggleRow("fullscreen", "Im Vollbild starten", "PCSX2-Option -fullscreen"),
    toggleRow("fastboot", "BIOS-Startbild überspringen", "PCSX2-Option -fastboot"),
    toggleRow("bigpicture", "Big-Picture-Modus", "Die PCSX2-Oberfläche für Controller (-bigpicture)"),
    el("div", { class: "row" },
      el("div", { class: "row-main" }, el("div", { class: "row-title", text: "Weitere PCSX2-Optionen" }), extra),
      el("span", { class: "row-end" }, el("button", { class: "button plain", type: "button", onclick: () => { lo.extra = extra.value; save(); }, text: "Übernehmen" })))));
  main.append(el("p", { class: "subtle spaced", text: "Auflösung, Hochskalierung und Grafik stellst du in PCSX2 selbst ein (Einstellungen › Grafik); dafür gibt es keine Startoption. RetroGameSync ändert die Einstellungen von PCSX2 nicht." }));

  main.append(el("h3", { class: "group-title", text: "Sicherungen" }));
  main.append(el("div", { class: "group" },
    settingRow("Speicherort", info.state_dir || "", `${fmtSize(info.store_bytes)} belegt · Gesicherte Versionen werden nie automatisch gelöscht.`,
      el("button", { class: "button plain", type: "button", onclick: () => openLocation("backups"), text: "Im Explorer öffnen" }))));

  main.append(el("h3", { class: "group-title", text: "Hilfe bei Problemen" }));
  main.append(el("div", { class: "group" },
    settingRow("Protokolldatei", info.log_file || "", "Enthält Aktionen und Fehlermeldungen mit Ordnernamen, aber keine Spielstände. Bei Problemen kannst du sie mitschicken.",
      el("button", { class: "button plain", type: "button", onclick: () => openLocation("log"), text: "Öffnen" }))));
}

function renderAbout(main) {
  const info = state.info;
  main.append(el("img", { class: "brand-icon", src: "assets/app-icon.png", alt: "" }));
  main.append(el("div", { class: "page-head" }, el("h2", { text: "RetroGameSync" })));
  main.append(el("p", { class: "subtle page-meta", text: `Version ${info ? info.version : ""} · Testversion · Your games. Your saves. Your cloud.` }));
  main.append(el("div", { class: "group" },
    settingRow("Lizenz", "GNU Affero General Public License, Version 3 oder neuer",
      "RetroGameSync ist freie Software: Du darfst sie nutzen, weitergeben und verändern. Es gibt keinerlei Gewährleistung.",
      el("button", { class: "button plain", type: "button", onclick: () => showText("Lizenz", "license_text"), text: "Anzeigen" })),
    settingRow("Quelltext", info?.source_url || "",
      info?.source_url ? "Hier gibt es den vollständigen Quelltext." : "Den vollständigen Quelltext bekommst du auf Nachfrage von der Person, von der du diese Testversion hast.", null),
    settingRow("Verwendete Software", "Tauri, SQLite und weitere Open-Source-Bausteine",
      "Die Lizenzen und Urheberrechtshinweise dieser Bausteine.",
      el("button", { class: "button plain", type: "button", onclick: () => showText("Lizenzen verwendeter Software", "third_party_notices"), text: "Anzeigen" }))));
  main.append(el("p", { class: "subtle spaced", text: "PCSX2 ist ein eigenständiges Projekt und gehört nicht zu RetroGameSync. RetroGameSync verändert PCSX2 nicht und enthält weder BIOS-Dateien noch Spiele." }));
}

async function showText(title, cmd) {
  let text;
  try {
    text = await invoke(cmd);
  } catch (e) {
    return toast(errText(e), 9000);
  }
  openSheet(() => [
    el("h2", { id: "sheet-title", text: title }),
    el("pre", { class: "text-box", text }),
    el("div", { class: "sheet-actions" }, el("button", { class: "button", type: "button", "data-autofocus": true, onclick: closeSheet, text: "Fertig" })),
  ], { wide: true });
}

async function openLocation(what) {
  try {
    await invoke("open_location", { what });
  } catch (e) {
    toast(errText(e), 9000);
  }
}

// ------------------------------------------------------------------ sheets

function openSheet(build, { wide = false } = {}) {
  const backdrop = document.getElementById("sheet-backdrop");
  const sheet = document.getElementById("sheet");
  sheet.classList.toggle("wide", wide);
  sheet.replaceChildren(...build().filter((c) => c !== null && c !== undefined && c !== false));
  backdrop.hidden = false;
  (sheet.querySelector("[data-autofocus]") || sheet.querySelector("button"))?.focus();
}

function closeSheet() {
  if (state.busy) return;
  document.getElementById("sheet-backdrop").hidden = true;
}

function openVersions(unit, title, save) {
  const s = statusOf(unit);
  openSheet(() => [
    el("h2", { id: "sheet-title", text: title }),
    el("p", { class: "subtle", text: [s?.text, plural(unit.versions.length, "gesicherte Version", "gesicherte Versionen")].filter(Boolean).join(" · ") }),
    unit.versions.length
      ? el("div", { class: "group" }, unit.versions.map((v) => {
          const isCurrent = unit.head === v.id && unit.status?.status === "unchanged";
          return el("div", { class: "row" },
            el("div", { class: "row-main" },
              el("div", { class: "row-title", text: fmtTime(v.created_at) }),
              el("div", { class: "row-sub", text: [`#${v.id}`, fmtSize(v.total_size), reasonText(v.reason)].join(" · ") })),
            isCurrent
              ? el("span", { class: "row-end", text: "Aktuell" })
              : el("button", { class: "button plain", type: "button", onclick: () => confirmRestore(v.id, title), text: "Wiederherstellen…" }));
        }))
      : el("div", { class: "note spaced" }, el("span", { text: "Noch keine Version gesichert. „Jetzt sichern“ funktioniert, solange PCSX2 beendet ist." })),
    ...gameSection(save),
    el("div", { class: "sheet-actions" }, el("button", { class: "button", type: "button", "data-autofocus": true, onclick: closeSheet, text: "Fertig" })),
  ]);
}

async function confirmRestore(snapshotId, title) {
  let plan;
  try {
    plan = await invoke("plan_restore", { snapshotId });
  } catch (e) {
    toast(`Wiederherstellung kann nicht vorbereitet werden: ${errText(e)}`);
    return;
  }
  const blocked = plan.blockers.length > 0;
  openSheet(() => [
    el("h2", { id: "sheet-title", text: "Diese Version wiederherstellen?" }),
    el("p", { class: "subtle", text: title }),
    el("dl", { class: "facts" },
      el("dt", { text: "Version" }), el("dd", { text: `#${plan.snapshot.id}, ${fmtTime(plan.snapshot.created_at)}` }),
      el("dt", { text: "Größe" }), el("dd", { text: `${fmtSize(plan.snapshot.total_size)} · ${plural(plan.snapshot.file_count, "Datei", "Dateien")}` }),
      el("dt", { text: "Prüfwert" }), el("dd", { class: "mono", text: plan.snapshot.unit_hash.slice(0, 16) })),
    el("ol", { class: "steps" },
      plan.current_exists
        ? el("li", { text: "Der aktuelle Stand wird zuerst als neue Version gesichert. Das lässt sich also rückgängig machen." })
        : el("li", { text: "An dieser Stelle gibt es noch nichts; die Version wird dort angelegt." }),
      el("li", { text: "Die Version wird neben der Karte vorbereitet, geprüft und dann als Ganzes eingesetzt." }),
      el("li", { text: "Das Ergebnis wird mit dem gespeicherten Prüfwert verglichen." })),
    blocked ? el("div", { class: "note error spaced" }, el("span", { text: plan.blockers.map(blockerText).join(" ") })) : null,
    el("div", { class: "sheet-actions" },
      el("button", { class: "button", type: "button", "data-autofocus": true, onclick: closeSheet, text: "Abbrechen" }),
      el("button", { class: "button primary", type: "button", disabled: blocked, onclick: (ev) => doRestore(ev.currentTarget, snapshotId), text: "Wiederherstellen" })),
  ]);
}

async function doRestore(button, snapshotId) {
  state.busy = true;
  button.disabled = true;
  button.textContent = "Wird wiederhergestellt…";
  try {
    const r = await invoke("restore", { snapshotId });
    state.busy = false;
    closeSheet();
    if (r.outcome.outcome === "already_current") toast("Der Spielstand entspricht bereits dieser Version. Es wurde nichts verändert.");
    else toast(r.outcome.pre_snapshot != null
      ? `Wiederhergestellt und geprüft. Der vorherige Stand ist als Version #${r.outcome.pre_snapshot} gesichert.`
      : "Wiederhergestellt und geprüft.", 7000);
  } catch (e) {
    state.busy = false;
    closeSheet();
    toast(`Wiederherstellung fehlgeschlagen, es wurde nichts ersetzt: ${errText(e)}`, 9000);
  }
  await load({ quiet: true });
}

// ------------------------------------------------------------------ actions

async function backupNow() {
  const b = document.getElementById("backup");
  state.busy = true;
  b.disabled = true;
  b.textContent = "Wird gesichert…";
  try {
    const r = await invoke("backup_now");
    if (r.failed) toast(`${plural(r.failed, "Eintrag konnte", "Einträge konnten")} nicht gesichert werden: ${r.lines.filter((l) => l.error).map((l) => l.error).join("; ")}`, 9000);
    else if (r.created) toast(`${plural(r.created, "neue Version", "neue Versionen")} gesichert.`);
    else toast("Alles war bereits gesichert.");
  } catch (e) {
    toast(`Sicherung fehlgeschlagen: ${errText(e)}`, 9000);
  } finally {
    state.busy = false;
    b.textContent = "Jetzt sichern";
  }
  await load({ quiet: true });
}

async function chooseGame(serial) {
  try {
    const path = await invoke("choose_game", { serial });
    if (path) toast(`Spiel für ${serial} gemerkt: ${basename(path)}`);
  } catch (e) {
    toast(`Auswahl fehlgeschlagen: ${errText(e)}`, 9000);
  }
  closeSheet();
  await load({ quiet: true });
}

async function clearGame(serial) {
  try {
    await invoke("clear_game", { serial });
  } catch (e) {
    toast(errText(e), 9000);
  }
  closeSheet();
  await load({ quiet: true });
}

async function choosePcsx2() {
  try {
    const path = await invoke("choose_pcsx2");
    if (path) toast(`PCSX2 gemerkt: ${path}`);
  } catch (e) {
    toast(`Auswahl fehlgeschlagen: ${errText(e)}`, 9000);
  }
  await load({ quiet: true });
}

async function play(serial) {
  try {
    await invoke("play", { serial });
    state.session = await invoke("session_state");
    render();
  } catch (e) {
    toast(errText(e), 9000);
  }
}

function onSessionEvent(ev) {
  const p = ev.payload;
  const name = p.session.title || basename(p.session.game);
  if (p.kind === "step") {
    state.session = p.session;
    render();
    return;
  }
  state.session = null;
  if (p.kind === "failed") {
    toast(`${name}: ${errText(p.error)}`, 12000);
  } else {
    const r = p.report;
    if (r.after_skipped) toast(`${name} beendet. Ein weiteres PCSX2 läuft noch, daher wurde noch nicht gesichert. Bitte später „Jetzt sichern“.`, 12000);
    else if (r.after_failed) toast(`${name} beendet. Beim Sichern danach gab es Probleme; bitte „Bitte prüfen“ ansehen.`, 12000);
    else if (r.changed) toast(`${name} beendet. ${plural(r.changed, "Spielstand wurde", "Spielstände wurden")} neu gesichert.`, 8000);
    else toast(`${name} beendet. An den Spielständen hat sich nichts geändert.`, 8000);
  }
  load({ quiet: true });
}

window.__TAURI__.event.listen("session", onSessionEvent);
document.getElementById("refresh").innerHTML = ICONS.refresh;
document.getElementById("refresh").addEventListener("click", () => load({ quiet: true }));
document.getElementById("backup").addEventListener("click", backupNow);
document.getElementById("sheet-backdrop").addEventListener("click", (e) => { if (e.target.id === "sheet-backdrop") closeSheet(); });
document.addEventListener("keydown", (e) => { if (e.key === "Escape") closeSheet(); });
window.addEventListener("focus", () => { if (!state.busy) load({ quiet: true }); });
load();
