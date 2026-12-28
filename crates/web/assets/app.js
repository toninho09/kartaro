// The parts of the interface that need the browser: the dialogs, the menus, the keys, the drag of a card, the
// selection, the toasts and the text that the human did not save. All the rest comes from the server.
//
// The page tells what a control does:
//   data-post="/do/…" data-values="{…}"  sends a write. On a form, the fields are the values.
//   data-layer="/layer/…"                opens a menu or a dialog over the page.
//   data-run="name" data-value="…"       runs one of `actions`.
//   data-selection                       adds the selected cards to the control or to the controls in it.
//   data-key="n"                         the key clicks the control.
//   data-own                             the script fills the element, so a new page does not change it.
//   data-draft="name"                    keeps the text of a field until the server has it.
//   data-changes                         a form that sends only the fields that the human changed.
//   data-clear                           a form that is empty after it is sent.
//   data-list                            the address that a search form of a dialog reads. The reply goes in `data-part`.
//   data-counts                          the word and the noun of the button that tells how many boxes have a mark.
//   data-after                           a write that the script sends when the layer shows.
//   data-form                            a `data-layer` that gets the fields of its form, without the named one.
//   data-part                            the part of a dialog that `data-reload` of its fields gives again.
//   data-asks                            a group of fields whose `output` has the reply of the server to them.
//   data-saves                           a form that sends each field by itself, as `field` and `text`.
//   data-stay                            the menu stays open after the click.
//   data-files                           a field that gets a file from a paste or a drop.
//   data-menu-of="#menu"                 the menu with the values for the text of the field.
"use strict";

const $ = (query, root = document) => root.querySelector(query);
const $$ = (query, root = document) => [...root.querySelectorAll(query)];

// ---- A new page: only its new parts change. These parts belong to the human.
// Do not use `ignoreActiveValue`: with it, all the content of the element with the focus stays old, also of a dialog.
const keptFields = new WeakSet();
Idiomorph.defaults.callbacks.beforeNodeMorphed = (old, page) => {
  if (old.dataset?.own !== undefined) return false;
  if (old.matches?.("input, textarea")) {
    // A field with a text that the server does not have. The library changes the attribute before the value, so
    // this must be known before both.
    const text = old.value !== old.defaultValue && old.value !== page.value;
    const check = old.checked !== old.defaultChecked && old.checked !== page.checked;
    const saves = old.form?.dataset.saves !== undefined;
    // The server can have the text with a small change, for example with no space at the end.
    const types = old === document.activeElement && saves;
    // The library uses the same element for another card, another draft or another conversation. The text is not
    // for it.
    const isOther = old.dataset.draft !== page.dataset.draft;
    if (isOther && saves && text && !isSaving(old)) giveBack(old.value);
    keptFields[!isOther && (text || check || types) ? "add" : "delete"](old);
  }
  return true;
};
Idiomorph.defaults.callbacks.beforeAttributeUpdated = (name, element) => {
  // A dialog or a part that is open stays open.
  if (name === "open") return false;
  return !((name === "value" || name === "checked") && keptFields.has(element));
};
const go = url => (leftSearch = true) && htmx.ajax("GET", url, { source: document.body, target: "#app", select: "#app > *", swap: "morph:innerHTML" });
const refresh = () => htmx.trigger("#live", "changed");

/** Goes to an address as a click on its link. htmx prepares the links of a new page some ms after it shows, so a
 * click on one of them before that loads the full page. */
function visit(address) {
  closeMenus();
  closeLayer();
  history.pushState(history.state, "", address);
  go(address);
}

// ---- Toasts
function toast(text, error, copied) {
  const line = document.createElement("div");
  line.className = error ? "toast error" : "toast";
  line.textContent = text;
  line.addEventListener("click", () => {
    line.remove();
    if (copied !== undefined) navigator.clipboard?.writeText(copied).then(() => toast("Copied"));
  });
  const toasts = $("#toasts");
  toasts.append(line);
  // The last popover is over the dialogs.
  if (toasts.matches(":popover-open")) toasts.hidePopover();
  toasts.showPopover();
  if (copied === undefined) setTimeout(() => line.remove(), 6000);
}

/** The page has no place for this text now. The message stays until a click. */
const giveBack = text => toast(`This text was not saved. Click to copy it: ${text}`, true, text);

/** The message of a page with an error. */
function problem(text) {
  const page = new DOMParser().parseFromString(text, "text/html");
  return $("[role=alert]", page)?.textContent ?? "The server has an error.";
}

/** Asks the server. A login that ended loads the page again, which shows the login. */
async function ask(url, options) {
  const reply = await fetch(url, options).catch(() => null);
  if (!reply) toast("Kartaro does not answer.", true);
  if (reply?.status === 401) location.reload();
  return reply?.status === 401 ? null : reply;
}

// ---- Writes: one after the other, in the order of the human.
let last = Promise.resolve();
const post = (path, values) => (last = last.then(() => send(path, values)));

async function send(path, values) {
  const body = new URLSearchParams();
  for (const [name, value] of Object.entries(values)) body.set(name, value ?? "");
  return deliver(path, { method: "POST", body });
}

/** Sends a write and does what the reply tells. `null`: the write has an error. */
async function deliver(path, options) {
  const reply = await ask(path, options);
  if (!reply) return null;
  const text = await reply.text();
  let result;
  try {
    result = JSON.parse(text);
  } catch {
    result = { error: problem(text) };
  }
  if (path === "/do/theme") location.reload();
  else show(result);
  return reply.ok ? result : null;
}

/** Shows the result of a write, or of a long work of the server. */
function show(result) {
  if (result.toast) toast(result.toast);
  if (result.error) toast(result.error, true);
  if (result.celebrate) celebrate();
  if (result.card) cursor = result.card;
  if (result.layer) openLayer(result.layer);
  const open = $(".card-dialog");
  // The new address comes first: a change of the board in this moment reads the page of the address.
  if (result.open) visit(result.open);
  // The link "Close" reads the board.
  else if (result.close && open?.dataset.card === result.close) closeDialog(open);
  else refresh();
}

/** The values of a control, with the selected cards when it is for them. */
function values(control) {
  const own = JSON.parse(control.dataset.values ?? "{}");
  return control.closest("[data-selection]") ? { ...own, cards: selectedCards().join(",") } : own;
}

// ---- Layers: a menu or a dialog that is not in the address
let layerNumber = 0;
let layerRead = 0;

function closeLayer() {
  layerNumber += 1;
  $("#layer").replaceChildren();
}

async function openLayer(url, at) {
  const number = ++layerNumber;
  const reply = await ask(url);
  if (!reply) return;
  const text = await reply.text();
  if (!reply.ok) return toast(problem(text), true);
  // A later click opened another layer.
  if (number !== layerNumber) return;
  const layer = $("#layer");
  layer.innerHTML = text;
  htmx.process(layer);
  $$("[data-draft]", layer).forEach(field => (field.value = sessionStorage.getItem(field.dataset.draft) ?? field.value));
  fillLists(layer);
  $$("form[data-list]", layer).forEach(form => form.requestSubmit());
  const after = $("[data-after]", layer);
  if (after) post(after.dataset.after, values(after));
  const dialog = $("dialog", layer);
  if (dialog) {
    dialog.showModal();
    dialog.addEventListener("close", closeLayer);
    markRow(dialog, 0);
    return;
  }
  const menu = $("[popover]", layer);
  if (!menu) return;
  menu.showPopover();
  menu.addEventListener("toggle", event => event.newState === "closed" && menu.isConnected && closeLayer());
  const { width, height } = menu.getBoundingClientRect();
  menu.style.left = `${Math.max(8, Math.min(at.x, innerWidth - width - 8))}px`;
  menu.style.top = `${Math.max(8, Math.min(at.y, innerHeight - height - 8))}px`;
  $("a, button", menu)?.focus({ focusVisible: false });
}

/** Reads a part of a dialog again. The other fields keep their texts. */
async function readPart(part, url) {
  const read = (part.read = (part.read ?? 0) + 1);
  part.ariaBusy = "true";
  const reply = await ask(url);
  if (part.read === read) part.ariaBusy = null;
  if (!reply || part.read !== read || !part.isConnected) return;
  const text = await reply.text();
  if (!reply.ok) return toast(problem(text), true);
  const own = part.contains(document.activeElement) ? document.activeElement.id : "";
  part.innerHTML = text;
  if (own) document.getElementById(own)?.focus();
  fillLists(part);
  countMarks(part);
}

/** Tells the number of the boxes with a mark in the button of the form. */
function countMarks(part) {
  if (!part?.dataset.counts) return;
  const [word, noun] = part.dataset.counts.split(",");
  const marks = $$("input:checked:not(:disabled), input[type=hidden]", part).length;
  const button = $("footer .primary", part.closest("form"));
  button.disabled = !marks;
  button.textContent = marks ? `${word} ${marks} ${noun}${marks === 1 ? "" : "s"}` : word;
}

const fillLists = root =>
  $$("[data-fill]", root).forEach(async list => (list.innerHTML = await rowsOf(list.dataset.fill, "")));

/** Asks the server about the fields of a group (`data-asks`), for example for the next starts of a schedule. */
function askLater(field) {
  const group = field.closest?.("[data-asks]");
  if (!group) return;
  clearTimeout(group.timer);
  group.timer = setTimeout(async () => {
    const own = new FormData(field.form);
    const names = new Set($$("[name]", group).map(field => field.name));
    const sent = new URLSearchParams([...own].filter(([name]) => names.has(name)));
    const read = (group.read = (group.read ?? 0) + 1);
    const reply = await ask(`${group.dataset.asks}?${sent}`);
    if (reply?.ok && group.read === read) $("output", group).innerHTML = await reply.text();
  }, 200);
}

/** Reads the dialog again after a change of the board, or for another target. The texts of the human stay. A dialog with
 * work that did not end waits for the message of the server, except with `force`. The message can be `lost`. */
async function readLayer(force, lost) {
  const dialog = $("#layer dialog[data-live]");
  if (!dialog || (dialog.dataset.busy !== undefined && !force)) return;
  const url = new URL(dialog.dataset.live, location.origin);
  const target = $("[name=target]", dialog)?.value;
  if (target) url.searchParams.set("target", target);
  const read = (layerRead += 1);
  const reply = await ask(url);
  if (!reply) return;
  const text = await reply.text();
  // The human closed the dialog, or a newer read started.
  if (read !== layerRead || !dialog.isConnected) return;
  if (reply.ok) return Idiomorph.morph(dialog, text, { morphStyle: "outerHTML" });
  // The work ended in this moment. Its message comes.
  if (dialog.dataset.busy !== undefined && !lost) return;
  dialog.close();
  toast(problem(text), true);
}

/** The end of a long work: a merge, a push or a revert. */
function onWork(event) {
  const result = JSON.parse(event.data);
  const dialog = $("#layer dialog[data-job]");
  const isOpen = dialog?.dataset.job === result.job;
  if (isOpen && result.done) dialog.close();
  else if (isOpen) {
    delete dialog.dataset.busy;
    readLayer();
  } else if (result.failed) result.error = result.failed;
  show(result);
}

const onChange = () => readLayer();

// A new connection can have lost a message.
document.addEventListener("htmx:sseOpen", event => {
  const { source } = event.detail;
  source.addEventListener("reply", onWork);
  source.addEventListener("change", onChange);
  readLayer(true, true);
});

setInterval(() => $$("#layer [data-seconds]").forEach(text => (text.textContent = Number(text.textContent) + 1)), 1000);

const closeMenus = () => $$(":popover-open:not(#toasts)").forEach(menu => menu.hidePopover());

/** Opens the layer of a control, at the pointer or under the control. */
function openControl(control, point) {
  const url = new URL(control.dataset.layer, location.origin);
  if (control.closest("[data-selection]")) url.searchParams.set("cards", selectedCards().join(","));
  if (control.dataset.card !== undefined && cursor) url.searchParams.set("card", cursor);
  // The next dialog of the same work starts with the fields of this one.
  if (control.dataset.form !== undefined) {
    const fields = new FormData(control.closest("form"));
    fields.delete(control.dataset.form);
    fields.forEach((value, name) => url.searchParams.set(name, value));
  }
  const box = control.getBoundingClientRect();
  openLayer(url, point ?? { x: box.left, y: box.bottom + 4 });
}

// ---- Dialogs. The server puts the dialog of a card in the page. Only the browser can open it over the page.
// Do not use `autofocus` in `#app`: htmx gives the focus to it after each new page, also while the human types.
const openDialogs = () => $$("#app dialog[data-modal]:not([open])").forEach(dialog => {
  dialog.showModal();
  dialog.focus();
});

/** Closes a dialog. The dialog of a card follows its link "Close", so the address changes too. */
function closeDialog(dialog) {
  const close = $("a[data-close]", dialog);
  if (!close) return dialog.close();
  visit(close.href);
  searchAgain();
}

document.addEventListener("cancel", event => {
  if (!event.target.matches?.("dialog[data-modal]")) return;
  event.preventDefault();
  closeDialog(event.target);
}, true);

// A click outside of a dialog closes it. A form with a text stays. The dialog of a card keeps its texts.
document.addEventListener("mousedown", event => {
  const dialog = event.target;
  if (dialog.matches?.("dialog[data-modal]") && (dialog.matches(".card-dialog") || !$("form", dialog))) closeDialog(dialog);
});

// ---- The dialog of a card. The texts that the human did not save stay in the browser.
const isChanged = field => field.name && field.value !== field.defaultValue;
const changedFields = form => [...form.elements].filter(isChanged);
// The draft that each field got.
const restored = new WeakMap();
let shownCard = null;
let editing = null;
let seen = null;
let focusReply = false;

/** Puts the texts of the last visit in the new fields. */
function restoreDrafts() {
  for (const field of $$("#app [data-draft]")) {
    if (restored.get(field) === field.dataset.draft) continue;
    restored.set(field, field.dataset.draft);
    const text = sessionStorage.getItem(field.dataset.draft);
    if (text !== null && !isChanged(field)) field.value = text;
    if (field.form?.dataset.saves !== undefined) saveField(field);
  }
}

// ---- The forms that save each field by itself (`data-saves`)
const SAVE_DELAY = 800;
// The save of each field that waits or that the server did not answer yet.
const saves = new WeakMap();
const isSaving = field => saves.has(field);

/** Saves a text some time after the last key, so a new draft of an agent does not replace it. The save has the card
 * and the draft of this moment, because the page can show another one before it goes. */
function saveLater(field) {
  const old = saves.get(field);
  const draft = field.dataset.draft;
  if (old && old.draft !== draft) sendSave(field, old);
  else if (old && !old.sent) {
    clearTimeout(old.timer);
    saves.delete(field);
  }
  const text = field.value;
  if (!isChanged(field) || (old?.sent && old.draft === draft && old.text === text)) return;
  const save = { draft, text, path: field.form.dataset.post, values: { ...values(field.form), field: field.name, text } };
  save.timer = setTimeout(() => sendSave(field, save), SAVE_DELAY);
  saves.set(field, save);
}

function saveField(field) {
  saveLater(field);
  if (saves.has(field)) sendSave(field, saves.get(field));
}

async function sendSave(field, save) {
  if (save.sent) return;
  save.sent = true;
  clearTimeout(save.timer);
  const result = await post(save.path, save.values);
  if (saves.get(field) === save) saves.delete(field);
  const shows = field.isConnected && field.dataset.draft === save.draft;
  // With an error, the text stays in its field.
  if (!result) return shows ? undefined : giveBack(save.text);
  if (sessionStorage.getItem(save.draft) === save.text) sessionStorage.removeItem(save.draft);
  if (!shows) return;
  field.defaultValue = save.text;
  // The human typed more, or put the old text back.
  if (field.value !== save.text) saveLater(field);
}

// ---- A wide chart shows its end first, where the work is, and a week shows the morning.
const shownCharts = new WeakSet();

function showChartEnds() {
  for (const box of $$(".chart[data-end]")) {
    if (shownCharts.has(box)) continue;
    shownCharts.add(box);
    box.scrollLeft = box.scrollWidth;
  }
  for (const first of $$("[data-first]")) {
    const box = first.closest(".week");
    if (shownCharts.has(box)) continue;
    shownCharts.add(box);
    box.scrollTop = first.offsetTop - $(".weekday", box).offsetHeight;
  }
  // On a phone the pages of the settings are one row that scrolls.
  const pages = $(".settings-pages");
  if (pages && !shownCharts.has(pages)) {
    shownCharts.add(pages);
    const open = $(".active", pages);
    if (open) pages.scrollLeft = open.offsetLeft - pages.offsetLeft - 12;
  }
}

/** Shows the state of the browser in the dialog. A new page does not have it. */
function paintCard() {
  restoreDrafts();
  const dialog = $(".card-dialog");
  const card = dialog?.dataset.card ?? null;
  if (card !== shownCard) {
    editing = null;
    root.removeAttribute("data-code-tab");
  }
  shownCard = card;
  if (!dialog) return;
  dialog.toggleAttribute("data-dirty", changedFields($("#card-form")).length > 0);
  const text = $("[name=description]", dialog);
  const box = text.closest(".description");
  box.toggleAttribute("data-drafted", isChanged(text));
  box.toggleAttribute("data-editing", editing ?? (isChanged(text) || !text.defaultValue.trim()));
  paintCode();
  if (focusReply) $("#reply").focus();
  focusReply = false;
  // The human sees the changes of the agents now. One try for each state of the board.
  const { unread } = dialog.dataset;
  if (unread && document.visibilityState === "visible" && seen !== `${card} ${unread}`) {
    seen = `${card} ${unread}`;
    post("/do/seen", { card });
  }
}

document.addEventListener("visibilitychange", paintCard);

// ---- The code of a card. The page has the notes, and the diff comes one time for each part of a round.
const root = document.documentElement;
const saved = name => localStorage.getItem(`kartaro-${name}`) ?? "";
/** Keeps a choice of this browser. The style sheet reads it from the document. */
function choose(name, value) {
  if (value) localStorage.setItem(`kartaro-${name}`, value);
  else localStorage.removeItem(`kartaro-${name}`);
  root.toggleAttribute(`data-${name}`, Boolean(value));
}
["split", "code-hidden", "files-hidden"].forEach(name => root.toggleAttribute(`data-${name}`, Boolean(saved(name))));
if (saved("side")) root.style.setProperty("--side", saved("side"));

/** The files that the human saw, as "round path". Only for this page. */
const viewed = new Set();
/** The note that shows after its round is there. */
let goal = null;
/** The editor of a note keeps its round in the address, also when a new round comes. */
let pinned = false;

const noteDraft = () => `note:${shownCard}`;
const codeBox = () => $(".card-dialog .diff");
const isAll = () => $(".code")?.dataset.part === "";
const isPhone = () => matchMedia("(max-width: 760px)").matches;

/** Shows the code of the open card. */
async function paintCode() {
  const box = codeBox();
  // A hidden panel reads nothing.
  if (!box?.checkVisibility()) return;
  const split = Boolean(saved("split")) && !isPhone();
  if (box.shown !== split) {
    box.shown = split;
    box.textContent = "Reading the code…";
    if (!(await readFiles(box, `${box.dataset.diff}&split=${split}`, split, () => box.replaceChildren()))) return;
    openDraft();
  }
  paintViewed(box);
  paintNotes(box);
  if (goal) goToNote(box);
}

/** Adds the next files. `false`: another mode or part replaced them. */
async function readFiles(box, url, split, ready) {
  const reply = await ask(url);
  const text = reply ? await reply.text() : "";
  if (box.shown !== split || !box.isConnected) return false;
  ready();
  if (!reply?.ok) {
    box.shown = null;
    const line = document.createElement("p");
    line.className = "empty error";
    line.textContent = reply ? problem(text) : "Kartaro does not answer.";
    box.append(line);
    return false;
  }
  box.insertAdjacentHTML("beforeend", text);
  const more = $(".more-files", box);
  if (more) nextFiles.observe(more);
  return true;
}

async function readMore(more) {
  const box = more.closest(".diff");
  if (!box || more.dataset.reading) return;
  more.dataset.reading = "true";
  if (!(await readFiles(box, more.dataset.more, box.shown, () => more.remove()))) return;
  paintViewed(box);
  paintNotes(box);
}

const nextFiles = new IntersectionObserver(entries => {
  entries.filter(entry => entry.isIntersecting).forEach(entry => {
    nextFiles.unobserve(entry.target);
    readMore(entry.target);
  });
}, { rootMargin: "1200px" });

const filesOf = (box, path) => $$(".file-diff", box).filter(file => file.dataset.path === path);

/** The parts of a file. It reads the files before it when they are not there. */
async function findFiles(box, path) {
  for (;;) {
    const files = filesOf(box, path);
    const more = $(".more-files", box);
    if (files.length || !more) return files;
    if (more.dataset.reading) await new Promise(done => setTimeout(done, 100));
    else await readMore(more);
  }
}

async function showFile(path) {
  const [file] = await findFiles(codeBox(), path);
  if (!file) return;
  file.open = true;
  file.scrollIntoView({ block: "start" });
}

const viewedKey = path => `${$(".code").dataset.round} ${path}`;

function paintViewed(box) {
  for (const file of $$(".file-diff", box)) {
    const seenFile = viewed.has(viewedKey(file.dataset.path));
    $("[data-viewed]", file).checked = seenFile;
    // A viewed file folds to its header one time. The human can open it again.
    if (seenFile && !file.folded) file.open = false;
    file.folded = seenFile;
  }
  const rows = $$(".code-file");
  rows.forEach(row => row.toggleAttribute("data-seen", viewed.has(viewedKey(row.dataset.path))));
  $("#viewed-count").textContent = rows.filter(row => row.hasAttribute("data-seen")).length;
}

const lineCell = (files, side, line) => {
  for (const file of files) {
    const cell = $(`td.n[data-side="${side}"][data-n="${CSS.escape(line)}"]`, file);
    if (cell) return cell;
  }
  return null;
};

function noteRow(cell, content, name) {
  const row = document.createElement("tr");
  row.className = "note-row";
  row.dataset.note = name;
  const place = row.insertCell();
  place.colSpan = cell.closest("table").matches(".split") ? 4 : 3;
  place.append(content);
  // The notes of one line stay in their order.
  let last = cell.parentElement;
  while (last.nextElementSibling?.matches(".note-row:not([data-note=new])")) last = last.nextElementSibling;
  last.after(row);
  return row;
}

/** Puts the notes of the page under their lines. A note that did not change stays. */
function paintNotes(box) {
  const notes = new Map($$(".code-notes > .line-note").map(note => [note.dataset.note, note]));
  for (const row of $$(".note-row:not([data-note=new])", box)) {
    const note = notes.get(row.dataset.note);
    if (note?.outerHTML === row.source) notes.delete(row.dataset.note);
    else row.remove();
  }
  for (const [name, note] of notes) {
    const { path, side, line } = note.dataset;
    const cell = lineCell(filesOf(box, path), side, line);
    if (cell) noteRow(cell, note.cloneNode(true), name).source = note.outerHTML;
  }
}

async function goToNote(box) {
  const note = $(`.code-notes > [data-note="${goal}"]`);
  // The page of the other round comes later.
  if (!note) return;
  goal = null;
  await findFiles(box, note.dataset.path);
  const row = $(`.note-row[data-note="${note.dataset.note}"]`, box);
  if (!row) return;
  row.closest("details").open = true;
  row.scrollIntoView({ block: "center" });
}

// The editor of a note. The lines are the two ends of the note: { side, line }.
const rowOf = node => (node?.nodeType === Node.TEXT_NODE ? node.parentElement : node)?.closest?.(".file-diff tr:not(.hunk, .note-row)");

/** The number of a line that gets the note. "Split" has the side under the pointer. */
function cellOf(node) {
  const row = rowOf(node);
  if (!row) return null;
  const cells = $$("td.n", row);
  if (!row.closest("table").matches(".split")) return cells.findLast(cell => cell.dataset.n);
  const cell = (node.nodeType === Node.TEXT_NODE ? node.parentElement : node).closest("td");
  const own = cells.find(n => n === cell || n.nextElementSibling === cell);
  return own?.dataset.n ? own : null;
}

/** The lines of the selected text, when `cell` is in the same file. */
function selectedCells(cell) {
  const text = getSelection();
  if (text.isCollapsed || !text.rangeCount) return [cell, cell];
  const range = text.getRangeAt(0);
  const start = cellOf(range.startContainer);
  let end = cellOf(range.endContainer);
  // A selection that ends before the first letter of a line does not have this line.
  if (end && range.endOffset === 0 && rowOf(range.endContainer) !== rowOf(range.startContainer)) {
    const before = rowOf(range.endContainer).previousElementSibling;
    end = before && $$("td.n", before).findLast(n => n.dataset.n && (!end.closest(".split") || n.dataset.side === end.dataset.side));
  }
  const file = cell.closest(".file-diff");
  if (!start || !end || start.closest(".file-diff") !== file || end.closest(".file-diff") !== file) return [cell, cell];
  const rows = $$("tr", file);
  const at = rows.indexOf(rowOf(cell));
  return at < rows.indexOf(rowOf(start)) || at > rows.indexOf(rowOf(end)) ? [cell, cell] : [start, end];
}

function openNote(start, end, text) {
  const file = start.closest(".file-diff");
  const rows = $$("tr", file).filter(row => rowOf(row));
  const own = rows.slice(rows.indexOf(rowOf(start)), rows.indexOf(rowOf(end)) + 1);
  if (own.length > 50) return toast("Select at most 50 lines for one note.", true);
  // A note with a text moves to the new lines.
  const old = $(".diff .note-form textarea")?.value;
  removeNote();
  const form = $(".code-notes template").content.firstElementChild.cloneNode(true);
  const fields = { path: file.dataset.path, start_side: start.dataset.side, start: start.dataset.n, side: end.dataset.side, line: end.dataset.n };
  Object.entries(fields).forEach(([name, value]) => (form.elements[name].value = value));
  $(".lines-text", form).textContent = start === end ? `Line ${fields.line}` : `Lines ${fields.start}-${fields.line}`;
  form.elements.body.value = text ?? old ?? "";
  own.forEach(row => row.classList.add("picked"));
  noteRow(end, form, "new");
  getSelection().removeAllRanges();
  // The round stays when a new one comes.
  const address = new URL(location.href);
  if (!address.searchParams.get("round")) {
    pinned = true;
    address.searchParams.set("round", $(".code").dataset.round);
    history.replaceState(history.state, "", address);
  }
  keepNote(form);
  return form.elements.body;
}

const keepNote = form => sessionStorage.setItem(noteDraft(), JSON.stringify({ ...Object.fromEntries(new FormData(form)), round: $(".code").dataset.round, pinned }));

function removeNote() {
  $$(".diff .picked").forEach(row => row.classList.remove("picked"));
  $(".diff [data-note=new]")?.remove();
}

function closeNote() {
  removeNote();
  sessionStorage.removeItem(noteDraft());
  if (!pinned) return;
  pinned = false;
  const address = new URL(location.href);
  address.searchParams.delete("round");
  history.replaceState(history.state, "", address);
  refresh();
}

/** Opens the editor again after a reload or after the human saw another round. */
async function openDraft() {
  const draft = JSON.parse(sessionStorage.getItem(noteDraft()) ?? "null");
  if (!draft || !isAll() || draft.round !== $(".code").dataset.round) return;
  const files = await findFiles(codeBox(), draft.path);
  const [start, end] = [lineCell(files, draft.start_side, draft.start), lineCell(files, draft.side, draft.line)];
  if (!start || !end || $(".diff .note-form")) return;
  pinned = draft.pinned;
  openNote(start, end, draft.body);
}

// One button for all the lines: it is on the line under the pointer.
const plus = document.createElement("button");
plus.type = "button";
plus.className = "add-note";
plus.title = "Add a note";
plus.textContent = "+";
document.addEventListener("mouseover", event => {
  const cell = event.target !== plus && isAll() && cellOf(event.target);
  if (cell) cell.append(plus);
});
document.addEventListener("mousedown", event => {
  // The click keeps the selected text.
  if (event.target === plus) event.preventDefault();
  const cell = event.target.closest?.(".split td");
  // A selection in "Split" has only the text of its side.
  if (cell) cell.closest("table").dataset.pick = cell.cellIndex < 2 ? "old" : "new";
});
document.addEventListener("click", event => {
  const cell = event.target.closest?.(".file-diff td.n[data-n]");
  if (cell && isAll()) openNote(...selectedCells(cellOf(cell)))?.focus();
});

// The line between the two sides of the dialog.
document.addEventListener("pointerdown", event => {
  if (event.target.dataset?.divider === undefined) return;
  const dialog = event.target.closest("dialog").getBoundingClientRect();
  const move = own => root.style.setProperty("--side", `${Math.round(Math.max(360, Math.min(900, dialog.width - 380, own.clientX - dialog.left)))}px`);
  event.target.setPointerCapture(event.pointerId);
  event.target.addEventListener("pointermove", move);
  event.target.addEventListener("pointerup", () => {
    event.target.removeEventListener("pointermove", move);
    localStorage.setItem("kartaro-side", root.style.getPropertyValue("--side"));
  }, { once: true });
});

/** Opens the card of a list. */
function openCard(item) {
  const address = $(".cover", item).href;
  visit(address);
}

/** The card in Review that the keys change: the open card, or the card with the cursor. */
function reviewCard() {
  const dialog = $(".card-dialog[open]");
  if (dialog) return dialog.dataset.status === "review" ? dialog.dataset.card : null;
  const at = $("li[data-cursor]");
  return at?.closest("[data-drop=review], .reviews") ? at.dataset.card : null;
}

function approve() {
  const card = reviewCard();
  if (card) post("/do/approve", { card });
}

/** Sends the card back with the text of the reply. With no text, the human writes it first. */
function requestChanges(card = reviewCard()) {
  if (!card) return;
  const form = $(".card-dialog[open] #reply-form");
  if (!form) {
    focusReply = true;
    return openCard(cards().find(item => item.dataset.card === card));
  }
  if ($("#reply").value.trim()) form.requestSubmit($("[value=changes]", form));
  else $("#reply").focus();
}

// ---- Files: a paste, a drop or the button "Attach"
async function attach(files, field) {
  const card = $(".card-dialog")?.dataset.card;
  if (!card) return;
  for (const file of files) {
    if (file.size > 10 * 1024 * 1024) {
      toast(`${file.name} is larger than 10 MB.`, true);
      continue;
    }
    const path = `/do/attach?${new URLSearchParams({ card, name: file.name || "image.png" })}`;
    last = last.then(() => deliver(path, { method: "POST", body: file }));
    const result = await last;
    if (result?.insert && field) insertLine(field, result.insert);
  }
}

/** Puts a text on its own line at the caret. */
function insertLine(field, text) {
  const before = field.value.slice(0, field.selectionStart);
  const start = before && !before.endsWith("\n") ? "\n" : "";
  field.setRangeText(`${start}${text}\n`, field.selectionStart, field.selectionEnd, "end");
  field.dispatchEvent(new Event("input", { bubbles: true }));
}

document.addEventListener("paste", event => {
  const field = event.target.closest?.("[data-files]");
  const files = [...(event.clipboardData?.files ?? [])];
  if (!field || !files.length) return;
  event.preventDefault();
  attach(files, field);
});

const hasFiles = event => event.dataTransfer?.types.includes("Files");
// Without this, the browser opens the file in place of the board.
document.addEventListener("dragover", event => hasFiles(event) && event.preventDefault());
document.addEventListener("drop", event => {
  if (!hasFiles(event)) return;
  event.preventDefault();
  attach([...event.dataTransfer.files], event.target.closest?.("[data-files]"));
});

document.addEventListener("change", event => {
  if (event.target.matches("#layer [data-live] [name=target]")) return readLayer();
  const field = event.target;
  if (field.form?.dataset.saves !== undefined) saveField(field);
  if (field.dataset?.attach !== undefined) {
    attach([...field.files]);
    field.value = "";
  }
  // The other fields of the dialog depend on this one.
  if (field.dataset?.reload) {
    const url = `${field.dataset.reload}&${new URLSearchParams({ [field.name]: field.value })}`;
    const part = field.closest("[data-part]");
    if (part) readPart(part, url);
    else openLayer(url);
  }
  askLater(field);
  countMarks(field.closest?.("[data-counts]"));
});

// ---- The cursor and the selection. They are only in this page.
let cursor = null;
const selection = new Set();

const cards = (root = document) => $$("li[data-card]", root);
const selectedCards = () => [...new Set(cards().map(card => card.dataset.card))].filter(card => selection.has(card));

/** Marks the cards. A new page does not have the marks. */
function paint() {
  const shown = new Set(cards().map(card => card.dataset.card));
  selection.forEach(card => shown.has(card) || selection.delete(card));
  let first = true;
  for (const card of cards()) {
    const at = card.dataset.card === cursor;
    // A card with two tags is in two lanes. The cursor is on the first one.
    card.toggleAttribute("data-cursor", at && first);
    if (at) first = false;
    card.toggleAttribute("data-selected", selection.has(card.dataset.card));
  }
  document.body.classList.toggle("selecting", selection.size > 0);
  const merge = $("#selected-merge");
  if (merge) merge.hidden = !$("li[data-selected][data-can-queue]");
  const text = $("#selected");
  if (text) text.textContent = `${selection.size} selected`;
}

function setCursor(card) {
  cursor = card?.dataset.card ?? null;
  paint();
  card?.scrollIntoView({ block: "nearest", inline: "nearest" });
}

function toggleSelected(card) {
  if (!selection.delete(card)) selection.add(card);
  paint();
}

function clearSelection() {
  selection.clear();
  paint();
}

/** Moves the cursor in its column, or to the next column that has cards. */
function step(down, side) {
  const lists = $$(".cards").filter(list => cards(list).length);
  const at = $("li[data-cursor]");
  const list = at?.parentElement;
  if (!list) return setCursor(lists.length ? cards(lists[0])[0] : null);
  const row = cards(list).indexOf(at);
  const next = side ? lists[lists.indexOf(list) + side] : list;
  if (!next) return;
  const items = cards(next);
  setCursor(items[Math.max(0, Math.min(items.length - 1, row + down))]);
}

/** Shows the next card of the column in the open dialog. */
function stepCard(down) {
  const link = $$("li[data-card] .cover").find(cover => cover.pathname === location.pathname);
  if (!link) return;
  const items = cards(link.closest(".cards"));
  const next = items[items.indexOf(link.closest("li")) + down];
  if (!next) return;
  setCursor(next);
  openCard(next);
}

/** A click with shift selects from the cursor, and with ctrl or cmd adds one card. */
function clickCard(card, event) {
  const reference = card.dataset.card;
  if (event.shiftKey) {
    const items = cards(card.parentElement);
    const from = items.findIndex(item => item.dataset.card === cursor);
    const to = items.indexOf(card);
    const range = from < 0 ? [card] : items.slice(Math.min(from, to), Math.max(from, to) + 1);
    range.forEach(item => selection.add(item.dataset.card));
    paint();
  } else if (event.ctrlKey || event.metaKey) {
    toggleSelected(reference);
  } else {
    selection.clear();
    setCursor(card);
    return false;
  }
  return true;
}

// ---- Drag. A phone uses the menu of the card.
let dragged = null;
let waiting = false;

const over = target => {
  $$("[data-over]").forEach(element => element.removeAttribute("data-over"));
  target?.setAttribute("data-over", "");
};

document.addEventListener("dragstart", event => {
  const card = event.target.closest?.("li[data-card]");
  if (!card) return;
  const own = card.dataset.card;
  if (!selection.has(own)) clearSelection();
  dragged = selection.has(own) ? selectedCards() : [own];
  event.dataTransfer.effectAllowed = "move";
  event.dataTransfer.setData("text/plain", dragged.join(", "));
  // Chrome stops a drag when the page changes in this event.
  setTimeout(() => dragged && document.body.classList.add("dragging"));
});

document.addEventListener("dragover", event => {
  const list = dragged && event.target.closest?.("[data-drop]");
  if (!list) return over(null);
  event.preventDefault();
  over(event.target.closest("li[data-card]") ?? list);
});

document.addEventListener("drop", event => {
  const list = dragged && event.target.closest?.("[data-drop]");
  if (!list) return;
  event.preventDefault();
  const moving = dragged;
  const before = event.target.closest("li[data-card], li[data-next]");
  const anchors = new Map();
  for (let item = before; item; item = item.nextElementSibling) {
    const card = item.dataset.card ?? item.dataset.next;
    const project = card?.split("#")[0];
    if (card && !moving.includes(card) && !anchors.has(project)) anchors.set(project, card);
  }
  if (moving.length === 1 && before?.dataset.card === moving[0]) return;
  // The card moves at once. The next page corrects its place.
  if (list.matches(".cards")) {
    const items = moving.map(card => cards().find(item => item.dataset.card === card)).filter(Boolean);
    const place = before && moving.includes(before.dataset.card) ? null : before;
    items.forEach(item => list.insertBefore(item, place));
  }
  if (moving.length > 1) clearSelection();
  post("/do/move", { cards: moving.join(","), status: list.dataset.drop, before: [...anchors.values()].join(",") });
});

document.addEventListener("dragend", () => {
  dragged = null;
  over(null);
  document.body.classList.remove("dragging");
  if (waiting) refresh();
  waiting = false;
});

// A new page during a drag removes the card under the pointer.
document.addEventListener("htmx:beforeSwap", event => {
  if (!dragged) return;
  event.detail.shouldSwap = false;
  waiting = true;
});

// ---- Actions of the controls
const copy = async (text, name) => {
  await navigator.clipboard.writeText(text).then(() => toast(`Copied ${name}`), () => toast("The browser does not permit the copy.", true));
};

const actions = {
  clear: clearSelection,
  select: toggleSelected,
  copy: text => copy(text, text),
  "copy-prompt": text => copy(text, "the prompt"),
  "copy-command": text => copy(text, "the command"),
  // The same form as the topics of the app: nobody can guess it.
  "random-topic": selector => {
    const bytes = crypto.getRandomValues(new Uint8Array(12));
    $(selector).value = "kartaro-" + Array.from(bytes, b => b.toString(16).padStart(2, "0")).join("");
  },
  "copy-page": async url => {
    const reply = await ask(url);
    if (reply?.ok) copy($("pre", new DOMParser().parseFromString(await reply.text(), "text/html")).textContent, "the card");
  },
  switcher: () => {
    const sidebar = $("#sidebar");
    if (!sidebar.checkVisibility()) sidebar.showPopover();
    $("#switcher").showPopover();
    $("#switcher input").focus();
  },
  changes: requestChanges,
  write: () => {
    editing = true;
    paintCard();
    $(".card-dialog [name=description]").focus();
  },
  preview: async () => {
    editing = false;
    paintCard();
    const field = $(".card-dialog [name=description]");
    if (!isChanged(field)) return;
    const reply = await ask("/layer/preview", { method: "POST", body: new URLSearchParams({ card: shownCard, text: field.value }) });
    const shown = $(".unsaved-preview");
    if (!reply?.ok || !shown) return;
    shown.innerHTML = await reply.text();
    htmx.process(shown);
  },
  code: () => {
    choose("code-hidden", saved("code-hidden") ? "" : "true");
    paintCode();
  },
  tab: value => {
    root.toggleAttribute("data-code-tab", value === "code");
    paintCode();
  },
  files: () => choose("files-hidden", saved("files-hidden") ? "" : "true"),
  split: value => {
    choose("split", value);
    paintCode();
  },
  file: showFile,
  "cancel-note": closeNote,
  discard: () => {
    for (const field of changedFields($("#card-form"))) {
      field.value = field.defaultValue;
      sessionStorage.removeItem(field.dataset.draft);
    }
    editing = null;
    paintCard();
  },
};

document.addEventListener("click", event => {
  const card = event.target.closest(".cover")?.closest("li[data-card]");
  if (card && event.button === 0 && clickCard(card, event)) {
    event.preventDefault();
    event.stopPropagation();
    return;
  }
  const note = event.target.closest("[data-goto]");
  if (note) goal = note.dataset.goto;
  const tab = event.target.closest(".tabs a");
  if (tab && showColumn(tab.dataset.column)) {
    event.preventDefault();
    event.stopPropagation();
  }
}, true);

// The script opens the links, not htmx. htmx prepares the links of a new page some ms after it shows: before that, a
// click would load the full page, or open the address that the link had in the last page.
let linkClick = null;

document.addEventListener("htmx:confirm", event => {
  if (!event.detail.elt.matches("a")) return;
  event.preventDefault();
  linkClick = event.detail.triggeringEvent;
});

document.addEventListener("click", event => {
  const link = event.target.closest("a[href]");
  const isStopped = event.defaultPrevented && event !== linkClick;
  if (!link || isStopped || event.button || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
  const isPage = link.origin === location.origin && !link.target && !link.hasAttribute("download") && !link.closest("[hx-boost=false]");
  if (!isPage || link.getAttribute("href").startsWith("#")) return;
  event.preventDefault();
  visit(link.href);
});

document.addEventListener("click", event => {
  const control = event.target.closest("[data-post]:not(form), [data-layer], [data-run], button[data-close]");
  if (!control || control.disabled) return;
  const { post: path, layer, run, value } = control.dataset;
  if (layer) return openControl(control);
  if (path) {
    const sent = values(control);
    if (control.closest("[data-selection]") && path === "/do/move") clearSelection();
    post(path, sent);
  }
  if (control.dataset.stay === undefined) {
    control.closest("#layer dialog")?.close();
    closeMenus();
  }
  if (run) actions[run](value);
});

// The right button, or a long touch, opens the menu of a card, a column or a filter.
document.addEventListener("contextmenu", event => {
  const menu = event.target.closest("[data-context]") && $("[data-menu]", event.target.closest("[data-context]"));
  if (!menu || event.target.closest("input")) return;
  event.preventDefault();
  openControl(menu, { x: event.clientX, y: event.clientY });
});

document.addEventListener("submit", async event => {
  const form = event.target;
  if (form.dataset?.list) {
    event.preventDefault();
    event.stopPropagation();
    const part = $("[data-part]", form.closest("dialog"));
    // The marks of the other pages go with the search.
    const sent = [...new FormData(part.closest("form")), ...new FormData(form, event.submitter)];
    return readPart(part, `${form.dataset.list}?${new URLSearchParams(sent)}`);
  }
  if (!form.dataset?.post) return;
  event.preventDefault();
  event.stopPropagation();
  // Its fields save themselves.
  if (form.dataset.sending || form.dataset.saves !== undefined) return;
  const { changes, clear } = form.dataset;
  const changed = changes === undefined ? null : changedFields(form).map(field => [field, field.value]);
  if (changed && !changed.length) return;
  const fields = changed ? changed.map(([field, text]) => [field.name, text]) : new FormData(form, event.submitter);
  form.dataset.sending = "true";
  const result = await post(form.dataset.post, { ...values(form), ...Object.fromEntries(fields) });
  delete form.dataset.sending;
  const layer = form.closest("#layer dialog");
  if (layer?.dataset.live && (!result || result.stay)) {
    if (result) layer.dataset.busy = "";
    return readLayer(true);
  }
  if (result && form.matches(".note-form")) closeNote();
  // With an error, the text stays.
  if (!result) return form.id === "reply-form" && $("#reply").focus();
  // The server has these texts now. A text that the human typed after the click is a new change.
  changed?.forEach(([field, text]) => (field.defaultValue = text));
  [...form.elements].forEach(field => field.dataset.draft && !(changed && isChanged(field)) && sessionStorage.removeItem(field.dataset.draft));
  if (clear !== undefined) form.reset();
  if (form.dataset.post === "/do/queue" && !result.stay) clearSelection();
  if (!result.stay) layer?.close();
  paintCard();
}, true);

// ---- The searches of the page. A search waits for the end of the text. When the human goes to another place before
// that, for example to a card, the search does not take them away from it. The text shows its cards later.
const SEARCHES = "form.filter, form.archive-search";
let leftSearch = false;

document.addEventListener("htmx:confirm", event => {
  const { elt, triggeringEvent } = event.detail;
  // `go` tells it for its own requests: htmx can send one of them again after a refresh.
  if (elt.id === "live" || elt === document.body) return;
  if (!elt.matches(SEARCHES)) leftSearch = true;
  else if (leftSearch && triggeringEvent?.type === "input") event.preventDefault();
});

/** Sends the texts that waited behind a card. */
function searchAgain() {
  for (const form of $$(SEARCHES).filter(form => changedFields(form).length)) {
    leftSearch = false;
    htmx.trigger(form, "input");
  }
}

// ---- Fields
document.addEventListener("input", event => {
  const field = event.target;
  if (field.form?.matches(SEARCHES)) leftSearch = false;
  const { find, list, draft } = field.dataset ?? {};
  // This must be known before a new paint of the dialog.
  if (field.dataset?.viewed !== undefined) {
    viewed[field.checked ? "add" : "delete"](viewedKey(field.dataset.viewed));
    if (!field.checked) field.closest("details").open = true;
    return paintViewed(codeBox());
  }
  // The search of a menu hides the items that do not match.
  if (find) {
    const text = field.value.trim().toLowerCase();
    $$(find).forEach(item => (item.hidden = !item.textContent.toLowerCase().includes(text)));
  }
  if (draft && isChanged(field)) sessionStorage.setItem(draft, field.value);
  else if (draft) sessionStorage.removeItem(draft);
  if (field.form?.dataset.saves !== undefined) saveLater(field);
  askLater(field);
  if (field.form?.matches(".note-form")) keepNote(field.form);
  else if (field.closest(".card-dialog")) paintCard();
  if (list) loadRows(field, list);
  if (field.dataset?.menuOf) suggest(field);
});

/** Marks one row of a list with a cursor. */
function markRow(root, index) {
  const rows = $$("#palette-list .menu-item", root);
  rows.forEach((row, i) => row.toggleAttribute("data-active", i === index));
  rows[index]?.scrollIntoView({ block: "nearest" });
}

const rowsOf = async (url, text, more = {}) => {
  const address = new URL(url, location.origin);
  Object.entries({ text, ...more }).forEach(([name, value]) => address.searchParams.set(name, value));
  const reply = await ask(address);
  return reply?.ok ? reply.text() : "";
};

async function loadRows(field, list) {
  const text = field.value;
  const rows = await rowsOf(list, text);
  if (field.value !== text) return;
  const target = $("#palette-list");
  if (!target) return;
  target.innerHTML = rows;
  htmx.process(target);
  markRow(document, 0);
}

function moveRow(selector, down) {
  const rows = $$(selector);
  const at = rows.findIndex(row => row.hasAttribute("data-active"));
  const next = (at + down + rows.length) % rows.length;
  rows.forEach((row, i) => row.toggleAttribute("data-active", i === next));
  rows[next]?.scrollIntoView({ block: "nearest" });
}

/** The line of the caret, and the text around it. */
function lineOf(field) {
  const { value, selectionStart: caret } = field;
  const start = caret ? value.lastIndexOf("\n", caret - 1) + 1 : 0;
  const end = value.indexOf("\n", caret) < 0 ? value.length : value.indexOf("\n", caret);
  return { head: value.slice(0, start), before: value.slice(start, caret), after: value.slice(caret, end), tail: value.slice(end) };
}

const menuOf = field => (field.dataset?.menuOf ? $(field.dataset.menuOf) : null);
const hideMenu = list => list?.matches(":popover-open") && list.hidePopover();

/** The values for the text at the caret: a term of the filter, a command or a file. */
async function suggest(field) {
  const list = menuOf(field);
  const text = field.value;
  const { head, before, after } = lineOf(field);
  const isMessage = field.matches("textarea");
  // Most of a message has no menu.
  if (isMessage && !(head === "" && before.startsWith("/")) && !before.includes("@")) return hideMenu(list);
  const rows = document.activeElement === field ? await rowsOf(list.dataset.source, before, { after, first: head === "" }) : "";
  if (field.value !== text) return;
  list.innerHTML = rows;
  $(".menu-item", list)?.setAttribute("data-active", "");
  if (!$(".menu-item", list)) return hideMenu(list);
  const box = (field.closest(".search") ?? field).getBoundingClientRect();
  list.style.left = `${box.left}px`;
  // The field of a message is at the end of the page, so its menu is above it.
  if (isMessage) list.style.bottom = `${innerHeight - box.top + 4}px`;
  else list.style.top = `${box.bottom + 4}px`;
  if (!list.matches(":popover-open")) list.showPopover();
}

/** Puts the text of a row of the menu in the line of the caret. */
function useSuggestion(row) {
  const field = $(`[data-menu-of="#${row.closest(".menu").id}"]`);
  const { head, tail } = lineOf(field);
  const start = head + row.dataset.before;
  field.value = start + row.dataset.after + tail;
  field.setSelectionRange(start.length, start.length);
  field.focus();
  hideMenu(menuOf(field));
  field.dispatchEvent(new Event("input", { bubbles: true }));
}

document.addEventListener("mousedown", event => {
  const row = event.target.closest?.(".menu .menu-item[data-before]");
  if (!row) return;
  event.preventDefault();
  useSuggestion(row);
});
document.addEventListener("focusout", event => hideMenu(menuOf(event.target)));

// ---- Keys
/** The keys of a field with a list. `true`: the list used the key. */
function listKey(event) {
  const field = event.target;
  const menu = menuOf(field);
  const suggestions = menu?.matches(":popover-open");
  const rows = suggestions ? `${field.dataset.menuOf} .menu-item` : field.dataset?.list ? "#palette-list .menu-item" : null;
  if (rows && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
    moveRow(rows, event.key === "ArrowDown" ? 1 : -1);
    return true;
  }
  const active = rows && $(`${rows.split(" ")[0]} [data-active]`);
  if (active && (event.key === "Enter" || (suggestions && event.key === "Tab"))) {
    if (suggestions) useSuggestion(active);
    else active.click();
    return true;
  }
  if (suggestions && event.key === "Escape") {
    const leave = $("[data-leave]", menu);
    if (leave) useSuggestion(leave);
    else hideMenu(menu);
    return true;
  }
  if (field.dataset?.find && event.key === "Enter") {
    $$(field.dataset.find).find(item => !item.hidden)?.click();
    return true;
  }
  return false;
}

const openPalette = text => {
  const url = new URL($("#palette-button").dataset.layer, location.origin);
  if (cursor) url.searchParams.set("card", cursor);
  url.searchParams.set("text", text);
  openLayer(url);
};

const keys = {
  j: () => step(1), ArrowDown: () => step(1),
  k: () => step(-1), ArrowUp: () => step(-1),
  h: () => step(0, -1), ArrowLeft: () => step(0, -1),
  l: () => step(0, 1), ArrowRight: () => step(0, 1),
  Enter: () => $("li[data-cursor] .cover")?.click(),
  x: () => cursor && toggleSelected(cursor),
  m: () => openPalette("Move to "),
  p: actions.switcher,
  "/": () => $("#filter")?.select(),
  "?": () => openLayer("/layer/help"),
  A: approve,
  R: () => requestChanges(),
  Escape: clearSelection,
};

const dialogKeys = {
  j: () => stepCard(1), ArrowDown: () => stepCard(1),
  k: () => stepCard(-1), ArrowUp: () => stepCard(-1),
  A: approve,
  R: () => requestChanges(),
};

document.addEventListener("keydown", event => {
  if (event.isComposing || event.altKey) return;
  if (listKey(event)) return event.preventDefault();
  // A title is one line, also when it wraps.
  if (event.key === "Enter" && event.target.dataset?.line !== undefined) {
    event.preventDefault();
    return event.target.form.requestSubmit();
  }
  const typing = event.target.closest?.("input, textarea, select, [contenteditable]");
  const blocked = $("dialog[open]") || $(":popover-open:not(#toasts)");
  let run;
  if (event.ctrlKey || event.metaKey) {
    if (event.shiftKey) return;
    if (event.key === "k") run = () => $("dialog.palette") ? closeDialog($("dialog.palette")) : openPalette("");
    else if (event.key === "/") run = keys["?"];
    // In a field, the browser reverts the text.
    else if (event.key === "z" && !typing && !blocked) run = () => post("/do/undo", {});
  } else if (!typing && !blocked) {
    // A control with the focus uses Enter.
    if (event.key === "Enter" && event.target.closest?.("a, button, summary")) return;
    if (/^[1-9]$/.test(event.key)) run = () => $$("#switcher a[href^='/p/']")[event.key - 1]?.click();
    else {
      const control = $(`[data-key="${CSS.escape(event.key)}"]`);
      run = keys[event.key] ?? (control && (() => (control.matches("a, button") ? control : $("a, button", control)).click()));
    }
  } else if (!typing && $(".card-dialog[open]") && !$("#layer").firstElementChild && !$(":popover-open:not(#toasts)")) {
    run = dialogKeys[event.key];
  }
  if (!run) return;
  event.preventDefault();
  run();
});

// ---- The board shows one column at a time on a phone. A tab goes to its column.
function showColumn(id) {
  const column = document.getElementById(id);
  column?.scrollIntoView({ block: "nearest", inline: "start", behavior: "instant" });
  return column;
}

function markTab() {
  const board = $(".board");
  if (!board) return;
  const left = board.getBoundingClientRect().left;
  const shown = $$(".column", board).find(column => column.getBoundingClientRect().right > left + 40);
  $$(".tabs a").forEach(tab => tab.classList.toggle("active", tab.dataset.column === shown?.id));
}

document.addEventListener("scroll", event => event.target.matches?.(".board") && markTab(), true);

// ---- The last card left Review.
function celebrate() {
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const colors = ["#5e6ad2", "#4cb782", "#f2c94c", "#f2994a", "#eb5757", "#26b5ce"];
  for (let i = 0; i < 80; i += 1) {
    const piece = document.createElement("i");
    piece.className = "confetti";
    piece.style.left = `${Math.random() * 100}vw`;
    piece.style.background = colors[i % colors.length];
    document.body.append(piece);
    const turn = `rotate(${Math.random() * 1080 - 540}deg)`;
    const fall = [{ transform: "none" }, { transform: `translate(${Math.random() * 160 - 80}px, 105vh) ${turn}` }];
    piece.animate(fall, { duration: 1600 + Math.random() * 1400, easing: "ease-in" }).finished.finally(() => piece.remove());
  }
}

// ---- htmx
document.addEventListener("htmx:beforeRequest", event => event.detail.boosted && (closeMenus(), closeLayer()));
// The new page does not have the marks of the script. They come back before the browser draws it.
document.addEventListener("htmx:afterSwap", () => {
  openDialogs();
  markTab();
  paint();
  paintCard();
  showChartEnds();
});
document.addEventListener("htmx:afterSettle", event => {
  openDialogs();
  if (event.detail.boosted && location.hash) showColumn(location.hash.slice(1));
  markTab();
});
document.addEventListener("htmx:responseError", event => {
  const { xhr, elt } = event.detail;
  toast(problem(xhr.responseText), true);
  // Another process deleted the open card.
  if (xhr.status === 404 && elt.id === "live" && $(".card-dialog")) closeDialog($(".card-dialog"));
});
document.addEventListener("htmx:sendError", () => toast("Kartaro does not answer.", true));

// A new server knows no login. The connection for the changes only fails, so the page asks for the reason.
document.addEventListener("htmx:sseError", async () => {
  const reply = await fetch(location.href, { method: "HEAD" }).catch(() => null);
  if (reply?.status === 401) location.reload();
});

// "Back" reads the page of the address again and keeps what did not change.
addEventListener("popstate", event => {
  event.stopImmediatePropagation();
  go(location.pathname + location.search);
});

document.addEventListener("DOMContentLoaded", () => {
  document.documentElement.toggleAttribute("data-mac", /Mac|iPhone|iPad/.test(navigator.platform));
  openDialogs();
  markTab();
  paint();
  paintCard();
});

// ---- "While you were away": a key or the mouse is a use of the board. The server needs it one time each minute.
let usedAt = 0;
async function useBoard() {
  if (Date.now() - usedAt < 60000) return;
  usedAt = Date.now();
  const reply = await fetch("/do/used", { method: "POST" }).catch(() => null);
  if (reply?.ok && (await reply.json()).away) refresh();
}
for (const name of ["pointermove", "pointerdown", "wheel", "keydown"]) {
  document.addEventListener(name, useBoard, { capture: true, passive: true });
}
