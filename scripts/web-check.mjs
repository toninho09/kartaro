// Checks the web interface in a real Chrome with a temporary data folder:
// node scripts/web-check.mjs <kartaro binary> [folder for the screenshots]
// It needs Node 22 and Chrome or Chromium. CHROME gives another program. KEEP=1 keeps the temporary folder.
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const [binary, out] = process.argv.slice(2);
if (!binary) throw new Error("usage: node scripts/web-check.mjs <kartaro binary> [folder for the screenshots]");
const bin = resolve(binary);
const dir = mkdtempSync(join(tmpdir(), "kartaro-web-check-"));
const repo = join(dir, "repo");
const env = { ...process.env, KARTARO_HOME: join(dir, "home") };
for (const name of ["KARTARO_TALK", "KARTARO_MEMBER"]) delete env[name];
mkdirSync(repo);
if (out) mkdirSync(out, { recursive: true });

const children = [];
let failed = 0;

function check(name, ok, more = "") {
  console.log(ok ? "ok  " : "FAIL", name, ok ? "" : more);
  if (!ok) failed++;
}

const cli = (...args) => execFileSync(bin, args, { env, cwd: repo, encoding: "utf8" }).trim();
const sleep = ms => new Promise(done => setTimeout(done, ms));

async function until(test, ms = 5000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(30)) {
    const value = await test();
    if (value) return value;
  }
  return null;
}

function start(program, args, stream, line) {
  const child = spawn(program, args, { env });
  children.push(child);
  return new Promise((done, fail) => {
    let text = "";
    child[stream].on("data", data => {
      text += data;
      const found = text.match(line);
      if (found) done({ child, found: found[1] });
    });
    child.on("error", fail);
    child.on("exit", () => fail(new Error(`${program} ended: ${text}`)));
  });
}

function chromeProgram() {
  const names = ["google-chrome-stable", "google-chrome", "chromium", "chromium-browser",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"];
  const works = name => {
    try {
      execFileSync(name, ["--version"], { stdio: "ignore" });
      return true;
    } catch {
      return false;
    }
  };
  const found = process.env.CHROME ?? names.find(works);
  if (!found) throw new Error("no Chrome; set CHROME to its program");
  return found;
}

/** One tab, through the DevTools protocol. */
async function openTab() {
  const args = ["--headless=new", "--remote-debugging-port=0", "--no-first-run", `--user-data-dir=${join(dir, "chrome")}`, "about:blank"];
  const { found } = await start(chromeProgram(), args, "stderr", /DevTools listening on (ws:\S+)/);
  const tabs = await (await fetch(`http://127.0.0.1:${new URL(found).port}/json`)).json();
  const socket = new WebSocket(tabs.find(tab => tab.type === "page").webSocketDebuggerUrl);
  await new Promise(done => (socket.onopen = done));
  const waiting = new Map();
  const problems = [];
  const drags = [];
  let last = 0;
  socket.onmessage = message => {
    const data = JSON.parse(message.data);
    if (data.id) return waiting.get(data.id)(data);
    if (data.method === "Input.dragIntercepted") return drags.push(data.params.data);
    const { entry, exceptionDetails } = data.params;
    if (data.method === "Log.entryAdded" && entry.level === "error") problems.push(`${entry.text} ${entry.url ?? ""}`);
    if (data.method === "Runtime.exceptionThrown") problems.push(exceptionDetails.exception?.description ?? exceptionDetails.text);
  };
  const send = (method, params = {}) => new Promise(done => {
    waiting.set(++last, done);
    socket.send(JSON.stringify({ id: last, method, params }));
  });
  for (const part of ["Page", "Runtime", "Log", "Network"]) await send(`${part}.enable`);
  const js = async expression => {
    const reply = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true, userGesture: true });
    const wrong = reply.result?.exceptionDetails;
    if (wrong) throw new Error(`${wrong.exception?.description ?? wrong.text}\nin ${expression}`);
    return reply.result?.result?.value;
  };
  const size = (width, height) => send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 600 });
  const shot = async (name, scheme = "dark") => {
    if (!out) return;
    await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: scheme }] });
    await sleep(100);
    const reply = await send("Page.captureScreenshot");
    writeFileSync(join(out, `${name}.png`), Buffer.from(reply.result.data, "base64"));
  };
  const key = async (name, code, modifiers = 0) => {
    const text = name.length === 1 && !(modifiers & 2) ? name : undefined;
    for (const type of ["keyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key: name, code: name, windowsVirtualKeyCode: code, modifiers, text: type === "keyDown" ? text : undefined });
  };
  /** The middle of an element, or a place in it from the top. */
  const place = async (query, top) => {
    const box = await js(`(() => { const e = document.querySelector(${JSON.stringify(query)}); e.scrollIntoView({ block: "nearest", inline: "nearest" }); const b = e.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2, b.top]; })()`);
    if (!box) throw new Error(`no element ${query}`);
    return { x: box[0], y: top === undefined ? box[1] : box[2] + top };
  };
  const mouse = (type, at, more = {}) => send("Input.dispatchMouseEvent", { type, ...at, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1, ...more });
  const click = async (query, modifiers = 0, button = "left") => {
    const at = await place(query);
    for (const type of ["mousePressed", "mouseReleased"]) await mouse(type, at, { modifiers, button, buttons: button === "right" ? 2 : 1 });
  };
  /** Drags with the real events of the browser. `during` runs before the drop. */
  const drag = async (from, to, during) => {
    await send("Input.setInterceptDrags", { enabled: true });
    const target = await place(to, 12);
    const at = await place(from);
    drags.length = 0;
    await mouse("mousePressed", at);
    for (const step of [6, 14]) await mouse("mouseMoved", { x: at.x + step, y: at.y + step });
    const data = await until(() => drags[0], 2000);
    if (!data) throw new Error(`no drag from ${from}`);
    for (const type of ["dragEnter", "dragOver"]) await send("Input.dispatchDragEvent", { type, ...target, data });
    await during?.();
    await send("Input.dispatchDragEvent", { type: "drop", ...target, data });
    await mouse("mouseReleased", target);
    await send("Input.setInterceptDrags", { enabled: false });
  };
  const type = value => send("Input.insertText", { text: value });
  const go = async address => {
    await js("window.old = true");
    await send("Page.navigate", { url: address });
    await until(() => js('!window.old && document.readyState === "complete"'));
  };
  return { send, js, size, shot, key, go, click, drag, type, problems };
}

const text = 'document.body.innerText';
const cards = 'document.querySelectorAll(".card").length';
const inColumn = (number, status) => `!!document.querySelector("#col-${status} a[href^='/p/api/${number}']")`;

const order = status => `[...document.querySelectorAll("#col-${status} li[data-card]")].map(li => li.dataset.card.split("#")[1]).join()`;
const isIn = (card, status) => cli("list", "-p", "api", `status:${status}`).includes(`api#${card} `);

/** The writes of the human: drag, keys, menus, dialogs. */
async function writes({ js, go, size, shot, key, click, drag, type }, url) {
  const toast = part => until(async () => (await js('document.querySelector("#toasts").innerText')).includes(part));
  await size(1400, 860);
  await go(`${url}/p/api`);
  await until(() => js('!!document.querySelector("#col-todo li[data-card]")'));
  await sleep(500); // The first change of the server.

  // Drag.
  const first = (await js(order("todo"))).split(",");
  await drag(`li[data-card="api#${first[2]}"]`, `li[data-card="api#${first[0]}"]`, () => cli("move", "api#6", "doing"));
  const moved = [first[2], first[0], first[1], ...first.slice(3)].filter(card => card !== "6").join();
  check("a drag puts the card before another", await until(async () => (await js(order("todo"))) === moved), `${await js(order("todo"))} not ${moved}`);
  check("a change during the drag shows after it", await until(() => js(inColumn(6, "doing"))));
  await drag(`li[data-card="api#${first[0]}"]`, "#strip-done");
  check("a drag to a strip moves the card", await until(() => isIn(first[0], "done")));
  await key("z", 90, 2);
  check("Ctrl+Z reverts the drag", await until(() => isIn(first[0], "todo")));

  // The cursor and the selection.
  await until(async () => (await js(order("todo"))) === moved);
  await js("document.activeElement.blur()");
  await key("j", 74);
  await key("j", 74);
  const cursor = 'document.querySelector("li[data-cursor]")?.dataset.card';
  const at = await js(cursor);
  check("j moves the cursor", !!at, at);
  await key("x", 88);
  await key("j", 74);
  await key("x", 88);
  check("x selects cards", (await js('document.querySelector("#selected").innerText')) === "2 selected");
  // Looks at each frame while the page changes.
  await js('window.blinks = 0; window.look = () => { if (document.querySelectorAll("li[data-selected]").length !== 2 || !document.querySelector("li[data-cursor]")) window.blinks++; requestAnimationFrame(window.look); }; window.look()');
  for (let i = 0; i < 3; i++) {
    cli("comment", "api#5", `A change ${i}`);
    await sleep(150);
  }
  check("the marks do not blink at a change", (await js("window.blinks")) === 0, await js("window.blinks"));
  await js("window.look = () => {}");
  check("a change keeps the selection and the cursor", (await js('document.querySelectorAll("li[data-selected]").length')) === 2 && !!(await js(cursor)));
  await shot("selection");
  await js('document.querySelector("[popovertarget=selected-priority]").click(); [...document.querySelectorAll("#selected-priority button")].at(-3).click()');
  check("the selection gets a priority", await toast("2") || (await until(() => js('document.querySelectorAll("li[data-selected] .p1").length === 2'))));
  await key("Escape", 27);
  check("Escape clears the selection", await js('!document.querySelector("li[data-selected]")'));
  await click(`li[data-card="api#${first[3]}"] .cover`, 2);
  check("Ctrl and a click select a card", (await js('document.querySelectorAll("li[data-selected]").length')) === 1);
  await key("Escape", 27);

  // The menu of a card.
  await click(`li[data-card="api#${first[3]}"]`, 0, "right");
  check("the right button opens the menu", await until(() => js('!!document.querySelector("#layer :popover-open")')));
  await shot("card-menu");
  await key("Escape", 27);
  check("Escape closes the menu", await until(() => js('!document.querySelector("#layer").firstElementChild')));

  // A new card. A change of another process does not touch its text.
  await key("n", 78);
  check("n opens a new card", await until(() => js('!!document.querySelector("#layer dialog[open] [name=title]")')));
  await js('document.querySelector("#layer [name=title]").focus()');
  await type("Written in the browser");
  await js('document.querySelector("#layer [name=description]").focus()');
  await type("A text that is not saved");
  cli("comment", "api#5", "Another change");
  await sleep(400);
  check("a change keeps the text of a form", await js('document.querySelector("#layer [name=description]").value === "A text that is not saved" && document.activeElement.name === "description"'));
  await shot("new-card");
  await js("location.reload()");
  await sleep(300);
  await until(() => js('document.readyState === "complete" && !!document.querySelector("#col-todo")'));
  await key("n", 78);
  check("a text stays after a reload", await until(() => js('document.querySelector("#layer [name=description]")?.value === "A text that is not saved"')));
  await js('document.querySelector("#layer form footer .primary").click()');
  check("the new card is on the board", await until(async () => (await js(text)).includes("Written in the browser")));
  await until(() => js('!document.querySelector("#layer dialog")'));
  await key("n", 78);
  await until(() => js('!!document.querySelector("#layer dialog[open] [name=title]")'));
  check("the next card starts empty", (await js('document.querySelector("#layer [name=title]").value + document.querySelector("#layer [name=description]").value')) === "");
  await js('document.querySelector("#layer form").requestSubmit()');
  await sleep(200);
  check("a form with an error stays open", await js('!!document.querySelector("#layer dialog[open]")'));
  await key("Escape", 27);
  await until(() => js('!document.querySelector("#layer dialog")'));

  // The palette and the help.
  await js("document.activeElement.blur()");
  await key("k", 75, 2);
  await until(() => js('!!document.querySelector("dialog.palette[open] input")'));
  await js('document.querySelector("dialog.palette input").focus()');
  await type("refresh tokens");
  check("the palette finds a card", await until(() => js(`document.querySelector("#palette-list [data-active]")?.getAttribute("href")?.startsWith("/p/api/1")`)));
  await shot("palette");
  await key("Enter", 13);
  check("Enter opens the card of the palette", await until(() => js('location.pathname === "/p/api/1" && !!document.querySelector("#app dialog[open]")')));
  await key("Escape", 27);
  await until(() => js('location.pathname === "/p/api" && !document.querySelector("dialog")'));
  await js("document.activeElement.blur()");
  await key("?", 191);
  check("? opens the help", await until(async () => (await js('document.querySelector("#layer dialog")?.innerText ?? ""')).includes("Keyboard shortcuts")));
  await shot("help");
  await key("Escape", 27);
  await until(() => js('!document.querySelector("dialog")'));

  // The suggestions of the filter.
  await key("/", 191);
  await type("tag:au");
  check("the filter suggests a tag", await until(async () => (await js('document.querySelector("#suggestions:popover-open")?.innerText ?? ""')).includes("tag:auth")));
  await key("Tab", 9);
  check("Tab takes the suggestion", await until(async () => (await js('document.querySelector("#filter").value')) === "tag:auth " && (await js(cards)) === 1), await js('document.querySelector("#filter").value'));
  await go(`${url}/p/api`);
}

async function run() {
  execFileSync("git", ["init", "-q"], { cwd: repo });
  cli("project", "add", "api", "--name", "The API");
  const hostile = 'Line one\n<img src=x onerror="document.title=1">\n<script>document.title="hacked"</script>';
  cli("add", "-p", "api", "Rotate the refresh tokens", "--tags", "auth,backend", "--priority", "1", "-d", hostile);
  cli("add", "-p", "api", '<script>document.title="hacked"</script> a title from an issue');
  for (let i = 0; i < 25; i++) cli("add", "-p", "api", `Card number ${i}`);
  cli("comment", "api#1", "A note <b>with tags</b>");
  cli("log", "api#1", "Started the work");

  // The login.
  const token = cli("serve", "--show-token");
  check("the token is the same", token.length === 64 && cli("serve", "--show-token") === token);
  const [server, tab] = await Promise.all([start(bin, ["serve", "--port", "0"], "stdout", /open (http:\S+)/), openTab()]);
  const url = server.found;
  const { js, go, size, shot, key, click, drag, type, problems } = tab;
  await size(1400, 860);
  await go(`${url}/p/api`);
  check("the login shows first", (await js('!!document.querySelector("#token")')) && !(await js(text)).includes("Card number"));
  await shot("login");
  problems.length = 0; // The 401 is an error in the log of the browser.
  await js(`document.querySelector("#token").value = ${JSON.stringify(token)}; document.querySelector("form button").click()`);
  check("the login opens the projects", await until(async () => (await js(text)).includes("27 open cards")), await js(text));
  check("no script reads the cookie", (await js("document.cookie")) === "");
  await shot("projects");

  // The board, and a change of another process.
  await go(`${url}/p/api`);
  check("the board shows the cards", (await js(cards)) === 27, await js(cards));
  await shot("board");
  await shot("board-light", "light");
  await size(900, 500);
  await until(() => js("document.querySelector('#live').getAttribute('hx-trigger') !== null"));
  await sleep(500); // The first change of the server.
  const scrolls = '[document.querySelector(".board").scrollLeft, document.querySelector("#col-todo .cards").scrollTop].join()';
  await js('document.querySelector(".board").scrollLeft = 120; document.querySelector("#col-todo .cards").scrollTop = 300');
  const at = await js(scrolls);
  await js('document.querySelector(".switcher-button").click()');
  const before = Date.now();
  cli("move", "api#5", "doing");
  check("a move of the CLI shows", await until(() => js(inColumn(5, "doing"))));
  console.log("     after", Date.now() - before, "ms with the CLI");
  check("the scroll stays", (await js(scrolls)) === at && at === "120,300", `${at} ${await js(scrolls)}`);
  check("an open menu stays", await js('document.querySelector("#switcher").matches(":popover-open")'));
  await js('const find = document.querySelector("#switcher input"); find.value = "zzz"; find.dispatchEvent(new Event("input", { bubbles: true }))');
  check("the search of a menu hides the others", await js('[...document.querySelectorAll("#switcher a")].every(a => a.hidden)'));
  await key("Escape", 27);

  // The filter.
  await js('{ const i = document.querySelector("#filter"); i.focus(); i.value = "number 1"; i.dispatchEvent(new Event("input", { bubbles: true })) }');
  check("the filter works", await until(async () => (await js(cards)) === 12), await js(cards));
  check("the address has the filter", (await js("location.search")) === "?q=number+1" || (await js("location.search")) === "?q=number%201", await js("location.search"));
  await js('document.querySelector("#filter").value = "number 1 and more"');
  cli("add", "-p", "api", "A new number 1");
  check("a change keeps the filter", await until(async () => (await js(cards)) === 13), await js(cards));
  check("the text in a field and its focus stay", await js('document.activeElement.id === "filter" && document.activeElement.value === "number 1 and more"'));
  for (let i = 0; i < 4; i++) cli("move", "api#4", i % 2 ? "todo" : "doing");
  cli("move", "api#4", "review");
  check("the last of many changes shows", await until(() => js(inColumn(4, "review"))));

  // The dialog of a card.
  await js("document.querySelector(\"a.cover[href^='/p/api/4']\").click()");
  check("a click opens the card", await until(() => js('document.querySelector("dialog")?.open && location.pathname === "/p/api/4"')));
  check("the board stays behind it", (await js(cards)) === 13, await js(cards));
  cli("comment", "api#4", "It comes at once");
  check("a new comment shows", await until(async () => (await js(text)).includes("It comes at once")));
  check("the dialog stays open", await js('document.querySelector("dialog").matches(":modal")'));
  await key("Escape", 27);
  check("Escape closes the card", await until(() => js('!document.querySelector("dialog") && location.pathname === "/p/api"')));
  // The dialog has the keys of the column.
  const paths = await js('[...document.querySelectorAll("#col-todo .cover")].slice(1, 3).map(cover => cover.pathname)');
  const shown = path => js(`location.pathname === "${path}" && !!document.querySelector("#card[open]")?.innerText.includes("api#${path.split("/").at(-1)}")`);
  await js('document.querySelectorAll("#col-todo .cover")[1].click()');
  await until(() => shown(paths[0]));
  await key("j", 74);
  check("j shows the next card", await until(() => shown(paths[1])), await js("location.pathname"));
  await key("k", 75);
  check("k shows the card before", await until(() => shown(paths[0])), await js("location.pathname"));
  await js("history.back()");
  check("Back shows the last card", await until(() => shown(paths[1])), await js("location.pathname"));
  const closed = () => js('!document.querySelector("dialog") && location.pathname === "/p/api"');
  await key("Escape", 27);
  await until(closed);
  await js("document.querySelector(\"a.cover[href^='/p/api/4']\").click()");
  await until(() => shown("/p/api/4"));
  await key("Escape", 27);
  await until(closed);
  await js("history.back()");
  check("Back opens it again", await until(() => js('document.querySelector("dialog")?.matches(":modal") && location.pathname === "/p/api/4"')));
  await go(`${url}/p/api/1`);
  check("the text of a card is only text", (await js("document.title")).startsWith("api#1") && (await js('!document.querySelector("dialog img, dialog script, dialog b")')) && (await js(text)).includes("<script>"));
  check("an address opens its card", await js('document.querySelector("dialog").matches(":modal")'));
  await shot("card");

  await writes(tab, url);

  // A phone.
  await size(390, 780);
  await shot("card-phone");
  await go(`${url}/p/api`);
  check("a phone shows one column", await js('document.querySelector("#col-todo").getBoundingClientRect().width === 390 && document.documentElement.scrollWidth === 390'));
  await js("document.querySelector('.tabs a[data-column=col-review]').click()");
  check("a tab goes to its column", await until(() => js('Math.abs(document.querySelector("#col-review").getBoundingClientRect().left) < 2 && document.querySelector(".tabs .active")?.dataset.column === "col-review"')));
  await js("document.querySelector('.tabs a[data-column=col-done]').click()");
  check("a tab opens a strip", await until(() => js('Math.abs(document.querySelector("#col-done")?.getBoundingClientRect().left) < 2')), await js("location.href"));
  await shot("board-phone");
  check("the menu is closed", await js('getComputedStyle(document.querySelector("#sidebar")).display === "none"'));
  await js('document.querySelector(".menu-button").click()');
  check("the menu opens", await js('document.querySelector("#sidebar").matches(":popover-open")'));
  await shot("menu-phone");

  check("the browser has no error", problems.length === 0, problems.join("\n"));

  // A new server knows no login: the open page goes to the login.
  server.child.kill();
  await sleep(200);
  await start(bin, ["serve", "--port", new URL(url).port], "stdout", /open (http:\S+)/);
  check("the login ends with the server", await until(() => js('!!document.querySelector("#token")'), 10000));
}

try {
  await run();
} catch (error) {
  check("the run", false, error.stack);
}
for (const child of children) child.kill();
await sleep(300);
if (process.env.KEEP) console.log("the data is in", dir);
else rmSync(dir, { recursive: true, force: true });
console.log(failed ? `web-check: ${failed} failed` : "web-check: ok");
process.exit(failed ? 1 : 0);
