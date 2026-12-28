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
//   data-stay                            the menu stays open after the click.
//   data-files                           a field that gets a file from a paste or a drop.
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
    keptFields[text || check ? "add" : "delete"](old);
  }
  return true;
};
Idiomorph.defaults.callbacks.beforeAttributeUpdated = (name, element) => {
  // A dialog or a part that is open stays open.
  if (name === "open") return false;
  return !((name === "value" || name === "checked") && keptFields.has(element));
};
const go = url => htmx.ajax("GET", url, { source: document.body, target: "#app", select: "#app > *", swap: "morph:innerHTML" });
const refresh = () => htmx.trigger("#live", "changed");

// ---- Toasts
function toast(text, error) {
  const line = document.createElement("div");
  line.className = error ? "toast error" : "toast";
  line.textContent = text;
  line.addEventListener("click", () => line.remove());
  const toasts = $("#toasts");
  toasts.append(line);
  // The last popover is over the dialogs.
  if (toasts.matches(":popover-open")) toasts.hidePopover();
  toasts.showPopover();
  setTimeout(() => line.remove(), 6000);
}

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
  if (result.toast) toast(result.toast);
  if (result.error) toast(result.error, true);
  if (result.celebrate) celebrate();
  if (result.card) cursor = result.card;
  if (result.layer) openLayer(result.layer);
  const open = $(".card-dialog");
  if (path === "/do/theme") location.reload();
  else if (result.open) go(result.open);
  // The link "Close" reads the board.
  else if (result.close && open?.dataset.card === result.close) closeDialog(open);
  else refresh();
  return reply.ok ? result : null;
}

/** The values of a control, with the selected cards when it is for them. */
function values(control) {
  const own = JSON.parse(control.dataset.values ?? "{}");
  return control.closest("[data-selection]") ? { ...own, cards: selectedCards().join(",") } : own;
}

// ---- Layers: a menu or a dialog that is not in the address
let layerNumber = 0;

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
  $$("[data-draft]", layer).forEach(field => (field.value ||= sessionStorage.getItem(field.dataset.draft) ?? ""));
  $$("[data-fill]", layer).forEach(async list => (list.innerHTML = await rowsOf(list.dataset.fill, "")));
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

const closeMenus = () => $$(":popover-open:not(#toasts)").forEach(menu => menu.hidePopover());

/** Opens the layer of a control, at the pointer or under the control. */
function openControl(control, point) {
  const url = new URL(control.dataset.layer, location.origin);
  if (control.closest("[data-selection]")) url.searchParams.set("cards", selectedCards().join(","));
  if (control.dataset.card !== undefined && cursor) url.searchParams.set("card", cursor);
  const box = control.getBoundingClientRect();
  openLayer(url, point ?? { x: box.left, y: box.bottom + 4 });
}

// ---- Dialogs. The server puts the dialog of a card in the page. Only the browser can open it over the page.
const openDialogs = () => $$("#app dialog[data-modal]:not([open])").forEach(dialog => dialog.showModal());

/** Closes a dialog. The dialog of a card follows its link "Close", so the address changes too. */
function closeDialog(dialog) {
  const close = $("a[data-close]", dialog);
  if (close) close.click();
  else dialog.close();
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
const restored = new WeakSet();
let shownCard = null;
let editing = null;
let seen = null;
let focusReply = false;

/** Puts the texts of the last visit in the new fields. */
function restoreDrafts() {
  for (const field of $$("#app [data-draft]")) {
    if (restored.has(field)) continue;
    restored.add(field);
    const text = sessionStorage.getItem(field.dataset.draft);
    if (text !== null && !isChanged(field)) field.value = text;
  }
}

/** Shows the state of the browser in the dialog. A new page does not have it. */
function paintCard() {
  restoreDrafts();
  const dialog = $(".card-dialog");
  const card = dialog?.dataset.card ?? null;
  if (card !== shownCard) editing = null;
  shownCard = card;
  if (!dialog) return;
  dialog.toggleAttribute("data-dirty", changedFields($("#card-form")).length > 0);
  const text = $("[name=description]", dialog);
  const box = text.closest(".description");
  box.toggleAttribute("data-drafted", isChanged(text));
  box.toggleAttribute("data-editing", editing ?? (isChanged(text) || !text.defaultValue.trim()));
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

/** Opens the card of a list. */
function openCard(item) {
  const address = $(".cover", item).href;
  history.pushState(history.state, "", address);
  go(address);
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
  const field = event.target;
  if (field.dataset?.attach !== undefined) {
    attach([...field.files]);
    field.value = "";
  }
  // The other fields of the dialog depend on this one.
  if (field.dataset?.reload) openLayer(`${field.dataset.reload}&${new URLSearchParams({ [field.name]: field.value })}`);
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
  const tab = event.target.closest(".tabs a");
  if (tab && showColumn(tab.dataset.column)) {
    event.preventDefault();
    event.stopPropagation();
  }
}, true);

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
  const dialog = control.closest("#layer dialog");
  if (dialog) dialog.close();
  if (control.dataset.stay === undefined) closeMenus();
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
  if (!form.dataset?.post) return;
  event.preventDefault();
  event.stopPropagation();
  if (form.dataset.sending) return;
  const { changes, clear } = form.dataset;
  const changed = changes === undefined ? null : changedFields(form).map(field => [field, field.value]);
  if (changed && !changed.length) return;
  const fields = changed ? changed.map(([field, text]) => [field.name, text]) : new FormData(form, event.submitter);
  form.dataset.sending = "true";
  const result = await post(form.dataset.post, { ...values(form), ...Object.fromEntries(fields) });
  delete form.dataset.sending;
  // With an error, the text stays.
  if (!result) return form.id === "reply-form" && $("#reply").focus();
  // The server has these texts now. A text that the human typed after the click is a new change.
  changed?.forEach(([field, text]) => (field.defaultValue = text));
  [...form.elements].forEach(field => field.dataset.draft && !(changed && isChanged(field)) && sessionStorage.removeItem(field.dataset.draft));
  if (clear !== undefined) form.reset();
  form.closest("#layer dialog")?.close();
  paintCard();
}, true);

// ---- Fields
document.addEventListener("input", event => {
  const field = event.target;
  const { find, list, draft } = field.dataset ?? {};
  // The search of a menu hides the items that do not match.
  if (find) {
    const text = field.value.trim().toLowerCase();
    $$(find).forEach(item => (item.hidden = !item.textContent.toLowerCase().includes(text)));
  }
  if (draft && isChanged(field)) sessionStorage.setItem(draft, field.value);
  else if (draft) sessionStorage.removeItem(draft);
  if (field.closest(".card-dialog")) paintCard();
  if (list) loadRows(field, list);
  if (field.id === "filter") suggest(field);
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

/** The values for the term at the caret of the filter. */
async function suggest(field) {
  const list = $("#suggestions");
  const caret = field.selectionStart;
  const text = field.value;
  const rows = document.activeElement === field ? await rowsOf(list.dataset.source, text.slice(0, caret), { after: text.slice(caret) }) : "";
  if (field.value !== text) return;
  list.innerHTML = rows;
  list.firstElementChild?.setAttribute("data-active", "");
  if (!rows.trim()) return list.matches(":popover-open") && list.hidePopover();
  const box = field.closest(".search").getBoundingClientRect();
  list.style.left = `${box.left}px`;
  list.style.top = `${box.bottom + 4}px`;
  if (!list.matches(":popover-open")) list.showPopover();
}

function useSuggestion(row) {
  const field = $("#filter");
  const { before, after } = row.dataset;
  field.value = before + after;
  field.setSelectionRange(before.length, before.length);
  field.focus();
  $("#suggestions").hidePopover();
  field.dispatchEvent(new Event("input", { bubbles: true }));
}

document.addEventListener("mousedown", event => {
  const row = event.target.closest?.("#suggestions .menu-item");
  if (!row) return;
  event.preventDefault();
  useSuggestion(row);
});
document.addEventListener("focusout", event => {
  const list = $("#suggestions");
  if (event.target.id === "filter" && list?.matches(":popover-open")) list.hidePopover();
});

// ---- Keys
/** The keys of a field with a list. `true`: the list used the key. */
function listKey(event) {
  const field = event.target;
  const suggestions = field.id === "filter" && $("#suggestions:popover-open");
  const rows = suggestions ? "#suggestions .menu-item" : field.dataset?.list ? "#palette-list .menu-item" : null;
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
    suggestions.hidePopover();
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
