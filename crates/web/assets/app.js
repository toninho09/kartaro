// The parts of the interface that need the browser: the dialogs, the menus, the toasts and the text that the
// human did not save. All the rest comes from the server.
"use strict";

const $$ = (query, root = document) => [...root.querySelectorAll(query)];

// A change of the board changes only the new parts of the page. These parts belong to the human:
Idiomorph.defaults.ignoreActiveValue = true;
Idiomorph.defaults.callbacks.beforeAttributeUpdated = (name, element) => {
  // a dialog or a part that is open,
  if (name === "open") return false;
  // and a field with a text that the server does not have.
  if (name === "value" && element.value !== element.defaultValue) return false;
  if (name === "checked" && element.checked !== element.defaultChecked) return false;
  return true;
};

// The server puts a dialog in the page. Only the browser can open it over the page.
const openDialogs = () => $$("dialog[data-modal]:not([open])").forEach(dialog => dialog.showModal());

// Escape follows the link "Close", so the address changes too.
document.addEventListener("cancel", event => {
  const close = event.target.querySelector?.("[data-close]");
  if (close) {
    event.preventDefault();
    close.click();
  }
}, true);

// A click outside of a dialog closes it.
document.addEventListener("mousedown", event => {
  if (event.target.matches?.("dialog[data-modal]")) event.target.querySelector("[data-close]")?.click();
});

const closeMenus = () => $$(":popover-open").forEach(menu => menu.hidePopover());

function toast(text, error) {
  const line = document.createElement("div");
  line.className = error ? "toast error" : "toast";
  line.textContent = text;
  line.addEventListener("click", () => line.remove());
  document.querySelector("#toasts").append(line);
  setTimeout(() => line.remove(), 6000);
}

// The board shows one column at a time on a phone. A tab goes to its column.
function showColumn(id) {
  const column = document.getElementById(id);
  column?.scrollIntoView({ block: "nearest", inline: "start", behavior: "instant" });
  return column;
}

function markTab() {
  const board = document.querySelector(".board");
  if (!board) return;
  const left = board.getBoundingClientRect().left;
  const shown = $$(".column", board).find(column => column.getBoundingClientRect().right > left + 40);
  $$(".tabs a").forEach(tab => tab.classList.toggle("active", tab.dataset.column === shown?.id));
}

document.addEventListener("scroll", event => event.target.matches?.(".board") && markTab(), true);

document.addEventListener("click", event => {
  const tab = event.target.closest(".tabs a");
  if (tab && showColumn(tab.dataset.column)) {
    event.preventDefault();
    event.stopPropagation();
  }
}, true);

// The search of a menu hides the items that do not match.
document.addEventListener("input", event => {
  const items = event.target.dataset?.find;
  if (!items) return;
  const text = event.target.value.trim().toLowerCase();
  $$(items).forEach(item => (item.hidden = !item.textContent.toLowerCase().includes(text)));
});
document.addEventListener("keydown", event => {
  if (event.key !== "Enter" || !event.target.dataset?.find) return;
  event.preventDefault();
  $$(event.target.dataset.find).find(item => !item.hidden)?.click();
});

document.addEventListener("htmx:beforeRequest", event => event.detail.boosted && closeMenus());
document.addEventListener("htmx:afterSettle", event => {
  openDialogs();
  if (event.detail.boosted && location.hash) showColumn(location.hash.slice(1));
  markTab();
});

document.addEventListener("toast", event => toast(event.detail.value ?? event.detail.text, event.detail.error));
document.addEventListener("htmx:responseError", event => {
  const page = new DOMParser().parseFromString(event.detail.xhr.responseText, "text/html");
  toast(page.querySelector("[role=alert]")?.textContent ?? "The server has an error.", true);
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
  htmx.ajax("GET", location.pathname + location.search, { source: document.body, target: "#app", select: "#app > *", swap: "morph:innerHTML" });
});

document.addEventListener("DOMContentLoaded", () => {
  openDialogs();
  markTab();
});
