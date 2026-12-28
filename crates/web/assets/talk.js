// The conversation with an agent, and the news that come with no change of the board. It uses the functions of `app.js`.
//
// The page has the state of the conversation and its requests. Its messages change many times in a second, so the
// server only tells that there is new text, and this script asks for the units that changed.
"use strict";

const messages = () => $(".talk .messages");
/** The tool calls whose diff opened already. The human can close it after that. */
const openedDiffs = new WeakSet();
let readsTalk = false;
let readAgain = false;
let seenTalk = false;

const isAtEnd = box => box.scrollHeight - box.scrollTop - box.clientHeight < 60;
/** The question of an agent takes a part of the place of the messages. Their end stays in view. */
const boxSize = new ResizeObserver(entries => entries.forEach(({ target: box }) => box.follows && (box.scrollTop = box.scrollHeight)));

/** Reads the messages that the page does not have, or the ones before the item `before`. */
async function readTalk(before) {
  const box = messages();
  if (!box) return;
  if (readsTalk) return void (readAgain = true);
  readsTalk = true;
  const reply = await ask(`${box.dataset.source}/items?${before ? `before=${before}` : `after=${box.at ?? ""}`}`);
  const text = await reply?.text();
  readsTalk = false;
  // The human can open another conversation in that time.
  if (reply?.ok && box.isConnected) putUnits(box, text, Boolean(before));
  if (readAgain) {
    readAgain = false;
    readTalk();
  }
}

function putUnits(box, text, isOlder) {
  const page = new DOMParser().parseFromString(text, "text/html").body.firstElementChild;
  const { at, more, all } = page.dataset;
  const atEnd = isAtEnd(box);
  const [height, top] = [box.scrollHeight, box.scrollTop];
  const units = $$(".unit", page);
  if (all !== undefined) $$(".unit", box).forEach(unit => unit.remove());
  if (units.length) $(".empty", box)?.remove();
  const first = isOlder ? $(".unit", box) : null;
  for (const unit of units) {
    const old = document.getElementById(unit.id);
    if (old) Idiomorph.morph(old, unit.outerHTML, { morphStyle: "outerHTML" });
    else box.insertBefore(unit, first);
  }
  if (isOlder || all !== undefined) {
    $(".earlier", box)?.remove();
    if (Number(more)) box.prepend(earlier(more));
  }
  // The number of an older part is not the one of the end.
  if (!isOlder) box.at = at;
  $(".talk > .facts").replaceChildren(...$(".facts", page).childNodes);
  for (const tool of $$(".tool[data-diff]", box)) {
    if (!openedDiffs.has(tool)) tool.open = true;
    openedDiffs.add(tool);
  }
  readBodies(box);
  if (isOlder) box.scrollTop = top + box.scrollHeight - height;
  else if (atEnd || all !== undefined) box.scrollTop = box.scrollHeight;
  box.follows = isAtEnd(box);
}

function earlier(before) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "button quiet earlier";
  button.textContent = "Show earlier messages";
  button.addEventListener("click", () => readTalk(before));
  return button;
}

/** Reads the content of the tool calls that show. */
function readBodies(box) {
  for (const tool of $$(".tool[open]", box)) {
    const { body, at } = tool.dataset;
    if (tool.shown === at || !tool.checkVisibility()) continue;
    tool.shown = at;
    ask(body).then(async reply => {
      if (!reply?.ok) return;
      const text = await reply.text();
      const atEnd = isAtEnd(box);
      // A newer read has its own reply.
      if (tool.shown === at) $(".tool-body", tool).innerHTML = text;
      if (atEnd) box.scrollTop = box.scrollHeight;
    });
  }
}

document.addEventListener("toggle", event => {
  if (event.target.matches?.(".talk .messages details")) readBodies(messages());
}, true);
document.addEventListener("scroll", event => event.target.matches?.(".messages") && (event.target.follows = isAtEnd(event.target)), true);

/** Shows the messages of a new page, and tells the server that the human sees them. */
function paintTalk() {
  const box = messages();
  if (box && box.at === undefined) {
    boxSize.observe(box);
    readTalk();
  }
  const talk = $(".talk[data-unread]");
  if (!talk) seenTalk = false;
  else if (!seenTalk && document.visibilityState === "visible") {
    seenTalk = true;
    post("/do/talk-seen", { talk: talk.dataset.talk });
  }
  const notify = $("#notify");
  if (notify) notify.hidden = !("Notification" in window) || !isSecureContext || Notification.permission !== "default";
}

actions.notify = async () => {
  await Notification.requestPermission();
  paintTalk();
};

/** A notification. A page behind another window also sends it to the desktop, when the human permitted it. */
function onNotice(event) {
  const { title, body, talk, error } = JSON.parse(event.data);
  const isVisible = document.visibilityState === "visible";
  if (isVisible && talk && $(`.talk[data-talk="${talk}"]`)) return;
  toast(`${title}: ${body}`, error);
  if (!isVisible && "Notification" in window && Notification.permission === "granted") {
    // Two pages with the same text give one notification.
    new Notification(title, { body, tag: `${title} ${body}` });
  }
}

const onTalk = event => event.data === $(".talk")?.dataset.talk && readTalk();

document.addEventListener("htmx:sseOpen", event => {
  const { source } = event.detail;
  source.addEventListener("notice", onNotice);
  source.addEventListener("talk", onTalk);
  // The text that came while there was no connection.
  readTalk();
});

document.addEventListener("htmx:afterSwap", paintTalk);
document.addEventListener("DOMContentLoaded", paintTalk);
document.addEventListener("visibilitychange", paintTalk);

// The last output of the agents is not in the board, so no change tells it.
setInterval(() => $("[data-again]") && !$("dialog[open]") && document.visibilityState === "visible" && refresh(), 2000);

// Enter sends a message, and Shift+Enter makes a new line. The keyboard of a phone has no Shift+Enter.
document.addEventListener("keydown", event => {
  const field = event.target;
  if (event.defaultPrevented || event.isComposing || event.key !== "Enter" || event.shiftKey) return;
  if (field.dataset?.enter === undefined || isPhone()) return;
  event.preventDefault();
  if (field.value.trim()) field.form.requestSubmit();
});
