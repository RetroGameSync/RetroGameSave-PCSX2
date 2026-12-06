// SPDX-License-Identifier: AGPL-3.0-or-later
// RetroGameSync desktop UI. Plain DOM, no framework. All data is inserted with textContent;
// innerHTML is used only for the static icon strings below.
"use strict";

const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);

const ICONS = {
  refresh: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M20 11a8 8 0 1 0-2.3 5.7"/><path d="M20 4v7h-7"/></svg>',
  chevron: '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="m9 6 6 6-6 6"/></svg>',
};

const state = { ov: null, selected: null, busy: false, loadError: null };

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

const dateFmt = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
const fmtTime = (unix) => (unix == null ? "" : dateFmt.format(new Date(unix * 1000)));
function fmtSize(bytes) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.ceil(bytes / 1024)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}
const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;

function cardKindLabel(kind) {
  return { folder: "Folder card", raw: "Memory card file", no_ecc: "Memory card file (no ECC)" }[kind] || kind;
}

function statusOf(unit) {
  if (!unit) return null;
  if (!unit.status) return { cls: "gone", text: "Not on disk" };
  switch (unit.status.status) {
    case "new": return { cls: "new", text: "Not backed up" };
    case "unchanged": return { cls: "unchanged", text: "Backed up" };
    case "changed": return { cls: "changed", text: unit.checksum_only ? "Changed (checksum only)" : "Changed since backup" };
    default: return { cls: "unreadable", text: "Unreadable" };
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

function toast(text, ms = 4500) {
  const t = document.getElementById("toast");
  t.textContent = text;
  t.hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => (t.hidden = true), ms);
}

function errText(e) {
  return typeof e === "string" ? e : (e && e.message) || String(e);
}

// ------------------------------------------------------------------ data

async function load({ quiet = false } = {}) {
  if (!quiet) renderMain(true);
  try {
    state.ov = await invoke("overview");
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
  const ov = state.ov;
  if (!ov) return [];
  const items = ov.cards.map((c) => ({ id: `card:${c.card_id}`, title: c.card_id, sub: cardSubtitle(c), section: "Memory Cards" }));
  if (ov.gone.length) items.push({ id: "gone", title: "Removed Saves", sub: plural(ov.gone.length, "save", "saves"), section: "History" });
  const attention = ov.leftovers.length + ov.open_restores.length + ov.findings.filter((f) => f.severity === "error").length;
  if (attention) items.push({ id: "attention", title: "Needs Attention", sub: plural(attention, "item", "items"), section: "History" });
  return items;
}

function cardSubtitle(c) {
  const parts = [c.kind === "folder" ? "Folder" : "File"];
  if (!c.formatted) parts.push("unformatted");
  else parts.push(plural(c.saves.length, "save", "saves"));
  if (c.referenced_by.length) parts.push(c.referenced_by.map((r) => r.replace(/ \(.*\)$/, "")).join(", "));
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
  const run = pcsx2Running(ov);
  s.className = "state " + ({ closed: "ok", running: "busy", unknown: "bad" }[run] || "");
  s.textContent = { closed: "PCSX2 closed", running: "PCSX2 running", unknown: "PCSX2 state unknown" }[run] || "";
  const b = document.getElementById("backup");
  b.disabled = state.busy || !ov || run !== "closed";
  b.title = run === "running" ? "Close PCSX2 first. Memory cards may be in the middle of a write." : "";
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
  if (loading && !state.ov) {
    main.append(el("div", { class: "empty" }, el("div", { class: "spinner centered" })));
    return;
  }
  if (state.loadError) {
    main.append(el("div", { class: "empty" },
      el("h2", { text: "Could Not Read the PCSX2 Folder" }),
      el("p", { text: state.loadError }),
      el("p", {}, el("button", { class: "button spaced", type: "button", onclick: () => load(), text: "Try Again" }))));
    return;
  }
  const ov = state.ov;
  if (!ov) return;
  if (!ov.cards.length && !ov.gone.length) {
    main.append(el("div", { class: "empty" },
      el("h2", { text: "No Memory Cards" }),
      el("p", { text: `No memory cards were found in ${ov.memcards_dir}.` })));
    return;
  }
  for (const f of ov.findings.filter((f) => f.severity === "error")) {
    main.append(el("div", { class: "note error" }, el("span", { text: f.message })));
  }
  if (ov.open_restores.length) {
    main.append(el("div", { class: "note warning" }, el("span", { text: "A restore was interrupted. It is completed or rolled back automatically before the next backup or restore." })));
  }
  if (state.selected?.startsWith("card:")) renderCard(main, ov.cards.find((c) => `card:${c.card_id}` === state.selected));
  else if (state.selected === "gone") renderGone(main, ov.gone);
  else if (state.selected === "attention") renderAttention(main, ov);
}

function renderCard(main, card) {
  if (!card) return;
  main.append(el("div", { class: "page-head" }, el("h2", { text: card.card_id })));
  const meta = [cardKindLabel(card.kind)];
  if (card.referenced_by.length) meta.push(`In ${card.referenced_by.join(", ")}`);
  main.append(el("p", { class: "subtle page-meta", text: meta.join(" · ") }));

  if (!card.formatted) {
    main.append(el("div", { class: "empty" }, el("h2", { text: "Not Formatted" }), el("p", { text: "PCSX2 formats a card the first time a game or the BIOS uses it." })));
    return;
  }

  const isImage = card.kind !== "folder";
  if (isImage && card.card_unit) {
    main.append(el("div", { class: "note" }, el("span", {
      text: "This card is a single file. It is backed up and restored as a whole: restoring a version brings back every save on it as it was at that time.",
    })));
    main.append(el("div", { class: "group" }, unitRow("Card Versions", card.card_unit, `${card.card_id}`)));
  }
  if (card.read_error) {
    main.append(el("div", { class: "note error" }, el("span", { text: `The save list could not be read: ${card.read_error}` })));
  }

  main.append(el("h3", { class: "group-title", text: "Saves" }));
  if (!card.saves.length) {
    main.append(el("div", { class: "group" }, el("div", { class: "row" }, el("span", { class: "row-sub", text: "No saves on this card." }))));
  } else {
    main.append(el("div", { class: "group" }, card.saves.map((s) => saveRow(s, isImage))));
  }

  if (!isImage && card.card_unit) {
    main.append(el("h3", { class: "group-title", text: "Card Data" }));
    main.append(el("div", { class: "group" }, unitRow("Card format data", card.card_unit, `${card.card_id} (card format data)`)));
  }
}

function saveRow(s, isImage) {
  const title = s.title || s.name;
  const sub = [s.serial, fmtSize(s.size), s.modified != null ? fmtTime(s.modified) : null].filter(Boolean).join(" · ");
  const body = [
    el("div", { class: "row-main" }, el("div", { class: "row-title", text: title, title: s.name }), el("div", { class: "row-sub", text: sub })),
  ];
  if (isImage || !s.unit) return el("div", { class: "row" }, body);
  return el("button", { class: "row", type: "button", onclick: () => openVersions(s.unit, title) },
    body, el("span", { class: "row-end" }, statusEl(s.unit), plural(s.unit.versions.length, "version", "versions"), icon("chevron", "chevron")));
}

function unitRow(title, unit, sheetTitle, sub) {
  const subText = sub || (unit.versions.length ? `Last backup ${fmtTime(unit.versions[0].created_at)}` : "No backup yet");
  return el("button", { class: "row", type: "button", onclick: () => openVersions(unit, sheetTitle) },
    el("div", { class: "row-main" }, el("div", { class: "row-title", text: title }), el("div", { class: "row-sub", text: subText })),
    el("span", { class: "row-end" }, statusEl(unit), plural(unit.versions.length, "version", "versions"), icon("chevron", "chevron")));
}

function renderGone(main, gone) {
  main.append(el("div", { class: "page-head" }, el("h2", { text: "Removed Saves" })));
  main.append(el("p", { class: "subtle page-meta", text: "These saves are no longer on a memory card. Their stored versions are kept." }));
  main.append(el("div", { class: "group" }, gone.map((u) => unitRow(u.unit_key, u, u.label, u.card_id))));
}

function renderAttention(main, ov) {
  main.append(el("div", { class: "page-head" }, el("h2", { text: "Needs Attention" })));
  main.append(el("p", { class: "subtle page-meta", text: "Nothing here is changed automatically." }));
  if (ov.leftovers.length) {
    main.append(el("h3", { class: "group-title", text: "Crash Leftovers" }));
    main.append(el("div", { class: "note" }, el("span", {
      text: "PCSX2 left a temporary card file behind, for example after a crash. It may contain newer data than the card. Back it up, then resolve it with the command line: rgs orphan --card <name> --convert or --discard.",
    })));
    main.append(el("div", { class: "group" }, ov.leftovers.map((u) => el("div", { class: "row" },
      el("div", { class: "row-main" }, el("div", { class: "row-title", text: u.unit_key }), el("div", { class: "row-sub", text: `Belongs to ${u.card_id}` })),
      el("span", { class: "row-end" }, statusEl(u), plural(u.versions.length, "version", "versions"))))));
  }
  if (ov.open_restores.length) {
    main.append(el("h3", { class: "group-title", text: "Interrupted Restores" }));
    main.append(el("div", { class: "group" }, ov.open_restores.map((j) => el("div", { class: "row" },
      el("div", { class: "row-main" }, el("div", { class: "row-title", text: j.target }), el("div", { class: "row-sub", text: `${j.state}: ${j.detail}` }))))));
  }
}

// ------------------------------------------------------------------ sheets

function openSheet(build) {
  const backdrop = document.getElementById("sheet-backdrop");
  const sheet = document.getElementById("sheet");
  sheet.replaceChildren(...build().filter((c) => c !== null && c !== undefined && c !== false));
  backdrop.hidden = false;
  (sheet.querySelector("[data-autofocus]") || sheet.querySelector("button"))?.focus();
}

function closeSheet() {
  if (state.busy) return;
  document.getElementById("sheet-backdrop").hidden = true;
}

function openVersions(unit, title) {
  const s = statusOf(unit);
  openSheet(() => [
    el("h2", { id: "sheet-title", text: title }),
    el("p", { class: "subtle", text: [s?.text, plural(unit.versions.length, "stored version", "stored versions")].filter(Boolean).join(" · ") }),
    unit.versions.length
      ? el("div", { class: "group" }, unit.versions.map((v) => {
          const isCurrent = unit.head === v.id && unit.status?.status === "unchanged";
          return el("div", { class: "row" },
            el("div", { class: "row-main" },
              el("div", { class: "row-title", text: fmtTime(v.created_at) }),
              el("div", { class: "row-sub", text: [`#${v.id}`, fmtSize(v.total_size), v.reason].join(" · ") })),
            isCurrent
              ? el("span", { class: "row-end", text: "Current" })
              : el("button", { class: "button plain", type: "button", onclick: () => confirmRestore(v.id, title), text: "Restore…" }));
        }))
      : el("div", { class: "note spaced" }, el("span", { text: "No version stored yet. Use Back Up Now while PCSX2 is closed." })),
    el("div", { class: "sheet-actions" }, el("button", { class: "button", type: "button", "data-autofocus": true, onclick: closeSheet, text: "Done" })),
  ]);
}

async function confirmRestore(snapshotId, title) {
  let plan;
  try {
    plan = await invoke("plan_restore", { snapshotId });
  } catch (e) {
    toast(`Cannot prepare the restore: ${errText(e)}`);
    return;
  }
  const blocked = plan.blockers.length > 0;
  openSheet(() => [
    el("h2", { id: "sheet-title", text: "Restore This Version?" }),
    el("p", { class: "subtle", text: title }),
    el("dl", { class: "facts" },
      el("dt", { text: "Version" }), el("dd", { text: `#${plan.snapshot.id}, ${fmtTime(plan.snapshot.created_at)}` }),
      el("dt", { text: "Size" }), el("dd", { text: `${fmtSize(plan.snapshot.total_size)} · ${plural(plan.snapshot.file_count, "file", "files")}` }),
      el("dt", { text: "Fingerprint" }), el("dd", { class: "mono", text: plan.snapshot.unit_hash.slice(0, 16) })),
    el("ol", { class: "steps" },
      plan.current_exists
        ? el("li", { text: "The current content is backed up as a new version first, so this can be undone." })
        : el("li", { text: "Nothing exists at this location yet; the version is created there." }),
      el("li", { text: "The version is copied next to the card, checked, and then swapped in as a whole." }),
      el("li", { text: "The result is verified against the stored fingerprint." })),
    blocked ? el("div", { class: "note error spaced" }, el("span", { text: plan.blockers.join(" ") })) : null,
    el("div", { class: "sheet-actions" },
      el("button", { class: "button", type: "button", "data-autofocus": true, onclick: closeSheet, text: "Cancel" }),
      el("button", { class: "button primary", type: "button", disabled: blocked, onclick: (ev) => doRestore(ev.currentTarget, snapshotId), text: "Restore" })),
  ]);
}

async function doRestore(button, snapshotId) {
  state.busy = true;
  button.disabled = true;
  button.textContent = "Restoring…";
  try {
    const r = await invoke("restore", { snapshotId });
    state.busy = false;
    closeSheet();
    if (r.outcome.outcome === "already_current") toast("Already identical to this version. Nothing was changed.");
    else toast(r.outcome.pre_snapshot != null
      ? `Restored and verified. The previous content is kept as version #${r.outcome.pre_snapshot}.`
      : "Restored and verified.", 7000);
  } catch (e) {
    state.busy = false;
    closeSheet();
    toast(`Restore failed, nothing was replaced: ${errText(e)}`, 9000);
  }
  await load({ quiet: true });
}

// ------------------------------------------------------------------ actions

async function backupNow() {
  const b = document.getElementById("backup");
  state.busy = true;
  b.disabled = true;
  b.textContent = "Backing Up…";
  try {
    const r = await invoke("backup_now");
    if (r.failed) toast(`${plural(r.failed, "item", "items")} could not be backed up: ${r.lines.filter((l) => l.error).map((l) => l.error).join("; ")}`, 9000);
    else if (r.created) toast(`${plural(r.created, "new version", "new versions")} saved.`);
    else toast("Everything was already backed up.");
  } catch (e) {
    toast(`Backup failed: ${errText(e)}`, 9000);
  } finally {
    state.busy = false;
    b.textContent = "Back Up Now";
  }
  await load({ quiet: true });
}

document.getElementById("refresh").innerHTML = ICONS.refresh;
document.getElementById("refresh").addEventListener("click", () => load({ quiet: true }));
document.getElementById("backup").addEventListener("click", backupNow);
document.getElementById("sheet-backdrop").addEventListener("click", (e) => { if (e.target.id === "sheet-backdrop") closeSheet(); });
document.addEventListener("keydown", (e) => { if (e.key === "Escape") closeSheet(); });
window.addEventListener("focus", () => { if (!state.busy) load({ quiet: true }); });
load();
