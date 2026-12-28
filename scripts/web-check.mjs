// Checks the web interface in a real Chrome with a temporary data folder:
// node scripts/web-check.mjs <kartaro binary> [folder for the screenshots]
// It needs Node 22 and Chrome or Chromium. CHROME gives another program. KEEP=1 keeps the temporary folder.
// ONLY="settings phone" runs only these parts: board writes dialogs code merges agents project settings phone.
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";

const [binary, out] = process.argv.slice(2);
if (!binary) throw new Error("usage: node scripts/web-check.mjs <kartaro binary> [folder for the screenshots]");
const bin = resolve(binary);
const dir = mkdtempSync(join(tmpdir(), "kartaro-web-check-"));
const repo = join(dir, "repo");
const tools = join(dir, "tools");
// A shell with no profile of the user: the server finds the false `glab` first, and never the real one.
// A home of its own: the server lists its folders and makes new projects there.
const home = join(dir, "user");
const env = { ...process.env, HOME: home, KARTARO_HOME: join(dir, "home"), SHELL: join(tools, "sh"), PATH: `${tools}:${process.env.PATH}` };
for (const name of ["KARTARO_TALK", "KARTARO_MEMBER", "CLAUDE_CONFIG_DIR", "CODEX_HOME"]) delete env[name];
mkdirSync(repo);
mkdirSync(tools);
mkdirSync(join(home, "projects", "shop"), { recursive: true });
// The menus show only the CLIs that know Kartaro.
writeFileSync(join(home, ".claude.json"), JSON.stringify({ mcpServers: { kartaro: { command: resolve(binary), args: ["mcp"] } } }));
writeFileSync(join(home, ".gitconfig"), "[user]\n\tname = Kartaro\n\temail = check@example.com\n[init]\n\tdefaultBranch = main\n");
writeFileSync(env.SHELL, '#!/bin/sh\nflags=$(printf %s "$1" | tr -d li)\nshift\nexec /bin/sh "$flags" "$@"\n', { mode: 0o755 });
// The server starts agents. A real one would cost money, so each name of an agent CLI is a program that only ends.
for (const name of ["claude", "claude-agent-acp", "codex", "codex-acp", "agy", "gemini", "opencode", "pi", "pi-acp", "cursor-agent", "commandcode", "copilot", "junie", "grok"]) {
  writeFileSync(join(tools, name), "#!/bin/sh\nexit 0\n", { mode: 0o755 });
}
if (out) mkdirSync(out, { recursive: true });

const children = [];
let failed = 0;

function check(name, ok, more = "") {
  console.log(ok ? "ok  " : "FAIL", name, ok ? "" : more);
  if (!ok) failed++;
}

const cli = (...args) => execFileSync(bin, args, { env, cwd: repo, encoding: "utf8" }).trim();
const sleep = ms => new Promise(done => setTimeout(done, ms));

/** htmx has more work some ms after a new page shows, for example the focus. */
const settled = () => sleep(250);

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
    const text = name === "Enter" ? "\r" : name.length === 1 && !(modifiers & 2) ? name : undefined;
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

const text = 'document.body?.innerText ?? ""';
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

/** An agent with its own MCP server. `call` gives the text of the reply. */
function openAgent() {
  const child = spawn(bin, ["mcp"], { env, cwd: repo, stdio: ["pipe", "pipe", "ignore"] });
  children.push(child);
  const waiting = new Map();
  let last = 0;
  let rest = "";
  child.stdout.on("data", data => {
    const lines = (rest + data).split("\n");
    rest = lines.pop();
    for (const line of lines.filter(Boolean)) {
      const reply = JSON.parse(line);
      waiting.get(reply.id)?.(reply.result?.content?.[0]?.text ?? JSON.stringify(reply.error ?? {}));
    }
  });
  const write = message => child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
  const ask = (method, params) => new Promise(done => {
    waiting.set(++last, done);
    write({ id: last, method, params });
  });
  const ready = ask("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "claude-code", version: "1.0" } })
    .then(() => write({ method: "notifications/initialized" }));
  return async (name, args) => ready.then(() => ask("tools/call", { name, arguments: args }));
}

/** The dialog of a card, the question of an agent and the review. */
async function dialogs({ js, go, size, shot, key, click, type }, url) {
  const agent = openAgent();
  const shows = part => until(async () => (await js('document.querySelector(".card-dialog")?.innerText ?? ""')).includes(part));
  const open = async (card, status) => {
    await go(`${url}/p/api/${card}`);
    await until(() => js(`document.querySelector(".card-dialog[open]")?.dataset.status === "${status}"`));
    await sleep(400); // The first change of the server.
  };
  const focus = query => js(`{ const f = document.querySelector('${query}'); f.focus(); f.setSelectionRange?.(f.value.length, f.value.length); }`);
  const dirty = () => js('document.querySelector(".card-dialog").hasAttribute("data-dirty")');
  const title = '.card-dialog [name=title]';
  await size(1400, 860);

  // A text that is not saved.
  await open(9, "todo");
  check("a card has no change at first", !(await dirty()));
  await focus(title);
  await type(" and more");
  check("a changed title can be saved", await until(dirty));
  cli("comment", "api#9", "A comment during the edit");
  check("the comment shows", await shows("A comment during the edit"));
  await settled();
  const typed = `document.querySelector('${title}').value.endsWith(" and more")`;
  check("the text and its focus stay", (await js(typed)) && (await js('document.activeElement.name === "title"')));
  await js('document.querySelector("#reply").focus()');
  await type("A reply");
  cli("comment", "api#9", "A comment during the reply");
  check("the next comment shows", await shows("A comment during the reply"));
  await settled();
  check("the reply and its focus stay", await js('document.activeElement.id === "reply" && document.activeElement.value === "A reply"'));
  await js('{ const i = document.querySelector("#reply"); i.value = ""; i.dispatchEvent(new Event("input", { bubbles: true })); i.blur() }');
  await key("Escape", 27);
  await until(() => js('!document.querySelector(".card-dialog")'));
  await open(9, "todo");
  check("the text is there when the card opens again", (await js(typed)) && (await dirty()));
  await key("Escape", 27);
  await until(() => js('!document.querySelector(".card-dialog")'));
  await open(10, "todo");
  check("another card does not get the text", !(await js(typed)) && !(await dirty()));
  await open(9, "todo");
  await focus(title);
  await key("Enter", 13);
  check("Enter saves the title", await until(() => cli("list", "-p", "api").includes("and more")));
  check("the saved card has no change", await until(async () => !(await dirty())));

  // The Markdown, the steps and the properties.
  await click('[data-run="write"]');
  await focus('.card-dialog [name=description]');
  await type("A **bold** text");
  await click('[data-run="preview"]');
  check("the preview shows the text that is not saved", await until(() => js('document.querySelector(".unsaved-preview strong")?.innerText === "bold"')));
  await click('[data-run="discard"]');
  check("Discard removes the change", await until(async () => !(await dirty())));
  await focus('.card-dialog [name=text]');
  await type("Write a test");
  await key("Enter", 13);
  check("Enter adds a step", await until(() => js('document.querySelectorAll(".card-dialog ul.steps li").length === 1')));
  check("the field of the steps is empty", await until(() => js('document.querySelector(".card-dialog [name=text]").value === ""')));
  await click('.card-dialog ul.steps [role=checkbox]');
  check("a click finishes the step", await until(() => js('!!document.querySelector(".card-dialog ul.steps li.done")')));
  check("the control with the focus is new too", await until(() => js('document.querySelector(".card-dialog ul.steps [role=checkbox] use").href.baseVal.endsWith("#square-check")')));
  await click('[popovertarget="card-priority"]');
  check("the menu of the priority opens", await until(() => js('document.querySelector("#card-priority").matches(":popover-open")')));
  await shot("card-priority");
  await click("#card-priority button:nth-of-type(2)");
  check("the card gets the priority", await until(() => js('document.querySelector("[popovertarget=card-priority]").innerText.includes("P0")')));

  // A file.
  await js(`(async () => {
    const canvas = new OffscreenCanvas(40, 30);
    canvas.getContext("2d").fillRect(0, 0, 40, 30);
    const data = new DataTransfer();
    data.items.add(new File([await canvas.convertToBlob()], "shot one.png", { type: "image/png" }));
    const reply = document.querySelector("#reply");
    reply.focus();
    reply.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  })()`);
  check("a paste attaches the image", await until(() => js('document.querySelector("#reply").value.startsWith("![shot one.png](")')), await js('document.querySelector("#reply").value'));
  await js('document.querySelector("#reply-form").requestSubmit()');
  check("the comment shows the image", await until(() => js('document.querySelector(".activity img")?.naturalWidth === 40')));
  check("the reply is empty", await until(() => js('document.querySelector("#reply").value === ""')));
  await shot("card-edit");

  // The review.
  cli("move", "api#9", "review");
  await until(() => js('document.querySelector(".card-dialog").dataset.status === "review"'));
  await js("document.activeElement.blur()");
  await key("R", 82, 8);
  check("Shift+R asks for the reason first", (await js('document.activeElement.id === "reply"')) && isIn(9, "review"));
  await type("Add a test");
  await js("document.activeElement.blur()");
  await key("R", 82, 8);
  check("Shift+R sends the card back", await until(() => isIn(9, "todo")));
  check("the agent reads the reason", (await agent("get_task", { id: "api#9" })).includes("Add a test"));
  cli("move", "api#9", "review");
  await go(`${url}/p/api?view=review`);
  await until(() => js(`document.querySelector(".reviews")?.innerText.includes("api#9")`));
  await shot("review");
  await js(`document.querySelector('.reviews li[data-card="api#9"] .cover').click()`);
  await until(() => js('document.querySelector(".card-dialog[open]")?.dataset.status === "review"'));
  await js("document.activeElement.blur()");
  await key("A", 65, 8);
  check("Shift+A approves the card", await until(() => isIn(9, "done")));
  check("the card closes and its list stays", await until(() => js('!document.querySelector(".card-dialog") && location.search === "?view=review"')), await js("location.href"));

  // A question. The agent waits until the human answers in the browser.
  await agent("update_task", { id: "api#10", status: "doing" });
  await go(`${url}/p/api?view=inbox`);
  await sleep(400);
  const answer = agent("ask_human", { id: "api#10", timeout_s: 60, questions: [
    { header: "Color", question: "Which color?", options: [{ label: "Red", description: "Warm" }, { label: "Blue", description: "Cold" }] },
    { question: "Why?" },
  ] });
  check("the question shows at once", await until(() => js('document.querySelector(".ask")?.innerText.includes("Which color?")')));
  await click('.ask input[type=radio][value="1"]');
  await focus('.ask [name="other-1"]');
  await type("It is calm");
  cli("comment", "api#10", "A comment before the answer");
  await sleep(400);
  check("a change keeps the answer", await js(`document.querySelector('.ask input[value="1"]').checked && document.querySelector('.ask [name="other-1"]').value === "It is calm"`));
  await shot("inbox");
  await size(390, 780);
  check("the question fits on a phone", await js("document.documentElement.scrollWidth === 390"), await js("document.documentElement.scrollWidth"));
  await shot("inbox-phone");
  await js('document.querySelector(".ask form").requestSubmit()');
  const got = await Promise.race([answer, sleep(8000).then(() => "no answer")]);
  check("the agent gets the answer", got.includes("Blue") && got.includes("It is calm"), got);
  check("the list is empty", await until(async () => (await js(text)).includes("All clear")));

  // The changes of an agent are new until the human opens the card.
  await agent("update_task", { id: "api#10", comment: "I use blue" });
  await size(1400, 860);
  await go(`${url}/p/api`);
  const dot = `!!document.querySelector('li[data-card="api#10"] .unread')`;
  check("a change of an agent has a mark", await until(() => js(dot)));
  await js(`document.querySelector('li[data-card="api#10"] .cover').click()`);
  check("the open card is seen", await until(() => js(`!!document.querySelector(".card-dialog[open]") && !(${dot})`)));
  await go(`${url}/p/api/1`);
}

const git = (...args) => execFileSync("git", ["-c", "user.name=Tester", "-c", "user.email=t@example.com", ...args], { cwd: repo, encoding: "utf8" });

/** The code of a card: the diff, the line notes, the rounds. */
async function code({ js, go, size, shot, key, click, type }, url) {
  const write = (name, text) => writeFileSync(join(repo, name), text);
  const commit = subject => (git("add", "-A"), git("commit", "-qm", subject));
  const lines = (count, text) => Array.from({ length: count }, (_, i) => `let ${text}${i + 1} = ${i + 1};\n`).join("");
  git("checkout", "-qb", "base");
  write("main.rs", lines(90, "a"));
  commit("First");
  git("checkout", "-qb", "feat");
  write("main.rs", lines(90, "a").replaceAll(/let a(\d) = \d;/g, "let b$1 = 7;"));
  commit("Change the first lines");
  write("new.rs", lines(70, "n"));
  for (let i = 0; i < 4; i++) write(`z${i}.txt`, "a line\n".repeat(700));
  writeFileSync(join(repo, "icon.png"), Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYPj/HwADAgH/p9wY4AAAAABJRU5ErkJggg==", "base64"));
  commit("Add files");
  const send = () => cli("code", "api#11", "--branch", "feat", "--base", "base");
  send();

  await size(1400, 860);
  const files = 'document.querySelectorAll(".file-diff").length';
  const open = async (address = `${url}/p/api/11`) => {
    await go(address);
    await until(async () => (await js(files)) > 0);
    await sleep(400); // The first change of the server.
  };
  await open();
  check("the diff shows", (await js(files)) >= 1, await js(files));
  const width = await js('document.querySelector(".file-diff td.n").getBoundingClientRect().width');
  check("the numbers are narrow", width < 60, width);
  check("the code has colors", await js('!!document.querySelector(".code-line .s-keyword")'));
  await shot("code");

  // A note, with changes of the board while the human writes.
  const line = (file, n, side = "new") => `.file-diff[data-path="${file}"] td.n[data-side=${side}][data-n="${n}"]`;
  const editor = 'document.querySelector(".diff .note-form textarea")';
  await click(line("main.rs", 5));
  check("a click on a number opens a note", await until(() => js(`!!${editor} && document.activeElement === ${editor}`)));
  await type("Why seven?");
  cli("comment", "api#11", "Another comment");
  await until(async () => (await js(text)).includes("Another comment"));
  await settled();
  check("a change keeps the note", await js(`${editor}?.value === "Why seven?" && document.activeElement === ${editor}`), await js(`${editor}?.value`));
  await open(await js("location.href"));
  check("a reload keeps the note", await until(() => js(`${editor}?.value === "Why seven?"`)), await js(`${editor}?.value`));
  write("new.rs", lines(75, "n"));
  commit("More lines");
  send();
  check("a new round is in the menu", await until(async () => (await js('document.querySelector("#code-rounds").textContent')).includes("Round 2")));
  check("the round of the note stays", await js(`document.querySelector(".code").dataset.round === "1" && ${editor}?.value === "Why seven?"`));
  await click(".note-form .primary");
  const saved = 'document.querySelector(".diff .line-note")';
  check("the editor is closed", await until(() => js(`!${editor}`)));
  check("the activity has the note", await until(async () => (await js('document.querySelector(".card-dialog > .scroll").innerText')).includes("Why seven?")));
  check("the page shows the new round", await until(() => js('document.querySelector(".code").dataset.round === "2"')), await js("location.href"));

  // The menu of the open notes goes to the round of the note.
  await js('document.querySelector("[popovertarget=open-notes]").click(); document.querySelector("[data-goto]").click()');
  check("an open note shows its round", await until(() => js(`document.querySelector(".code").dataset.round === "1" && !!${saved}?.checkVisibility()`)));
  check("the note is under its line", await until(() => js(`${saved}?.innerText.includes("Why seven?") && ${saved}.closest("tr").previousElementSibling.innerText.includes("b5 = 7")`)), await js(`${saved}?.closest("tr").previousElementSibling.innerText`));

  // Many lines.
  const select = (file, from, to) => js(`{ const code = n => document.querySelector('.file-diff[data-path="${file}"] td.n[data-side=new][data-n="' + n + '"]').parentElement.querySelector(".code-line");
    getSelection().setBaseAndExtent(code(${from}), 0, code(${to}), code(${to}).childNodes.length); }`);
  await select("new.rs", 3, 6);
  await click(line("new.rs", 6));
  check("a note for many lines", await until(async () => (await js('document.querySelector(".diff .lines-text")?.textContent')) === "Lines 3-6"), await js('document.querySelector(".diff .lines-text")?.textContent'));
  check("the lines have a mark", (await js('document.querySelectorAll(".diff .picked").length')) === 4);
  await click(".note-form [data-run=cancel-note]");
  check("Cancel closes the note", await js(`!${editor} && !document.querySelector(".picked")`));
  await select("new.rs", 1, 60);
  await js(`document.querySelector('${line("new.rs", 60)}').click()`);
  check("too many lines give a message", await until(async () => (await js('document.querySelector("#toasts").innerText')).includes("Select at most 50 lines")));
  await js("getSelection().removeAllRanges()");

  // Split, the viewed files and the next files.
  await click("[data-run=split][data-value=true]");
  check("Split shows two sides", await until(() => js('!!document.querySelector("table.split")')));
  check("the note is in Split too", await until(() => js(`!!${saved}`)));
  await shot("code-split", "light");
  await click(line("main.rs", 2, "old"));
  check("a note on the old side", await until(() => js('document.querySelector(".diff [name=side]")?.value === "old"')), await js('document.querySelector(".diff [name=side]")?.value'));
  await click(".note-form [data-run=cancel-note]");
  await click("[data-run=split][data-value='']");
  await until(() => js('document.querySelector("table") && !document.querySelector("table.split")'));
  await js(`document.querySelector('[data-viewed="main.rs"]').click()`);
  check("a viewed file folds", await js('!document.querySelector(`.file-diff[data-path="main.rs"]`).open && document.querySelector("#viewed-count").textContent === "1"'));
  cli("comment", "api#11", "One more comment");
  await until(async () => (await js(text)).includes("One more comment"));
  check("a change keeps the viewed files", await js('document.querySelector("#viewed-count").textContent === "1"'));
  await js(`document.querySelector('.code-file[data-path="new.rs"]').click()`);
  const onTop = file => js(`(() => { const f = document.querySelector('.file-diff[data-path="${file}"]'); return !!f && Math.abs(f.getBoundingClientRect().top - document.querySelector(".diff").getBoundingClientRect().top) < 60; })()`);
  check("a click on a file shows it", await until(() => onTop("new.rs")));

  check("the last files are not there", await js('!!document.querySelector(".more-files") && !document.querySelector(`.file-diff[data-path="z3.txt"]`)'));
  await js(`document.querySelector('.code-file[data-path="z3.txt"]').click()`);
  check("a click reads the files before it", await until(() => onTop("z3.txt")) && (await js(files)) === 6, await js(files));

  // An image, over the dialog.
  await js('document.querySelector(".code-file[data-layer]").click()');
  check("an image shows large", await until(() => js('document.querySelector(".large-image[open] img")?.complete')));
  await key("Escape", 27);
  check("Escape closes only the image", await until(() => js('!document.querySelector(".large-image") && !!document.querySelector(".card-dialog[open]")')));

  // The panel hides, also after a reload.
  const hidden = '!document.querySelector(".code").checkVisibility()';
  await click(".code-toggle");
  check("the button hides the code", await js(hidden));
  await go(`${url}/p/api/11`);
  check("the choice stays", await until(() => js(hidden)));
  await click(".code-toggle");
  check("the button shows the code", await until(async () => (await js(files)) > 0));

  // A phone: two tabs.
  await size(390, 780);
  await go(`${url}/p/api/11`);
  check("a phone shows the card first", await until(() => js(`${hidden} && document.querySelector("[name=title]").checkVisibility()`)));
  await click(".card-tabs [data-value=code]");
  check("a phone shows the code", await until(async () => (await js(files)) > 0));
  check("the code fits on a phone", await js("document.documentElement.scrollWidth === 390 && document.querySelector('.diff').scrollWidth <= 390"), await js("document.querySelector('.diff').scrollWidth"));
  await shot("code-phone");
  await size(1400, 860);
  await go(`${url}/p/api/1`);
}

/** Each card gets a branch from `base` with one new file, as from an agent, and goes to Review. */
function branches(...cards) {
  git("checkout", "-q", "base");
  const db = new DatabaseSync(join(env.KARTARO_HOME, "kartaro.db"));
  for (const card of cards) {
    git("checkout", "-qb", `work-${card}`);
    writeFileSync(join(repo, `work-${card}.txt`), "a line\n");
    git("add", "-A");
    git("commit", "-qm", `Work ${card}`);
    git("checkout", "-q", "base");
    db.prepare("INSERT INTO runs (task_id, rule, entry, agent, mode, prompt, state, created_at, started_at, ended_at, branch) SELECT id, 'work', 1, 'claude', 'headless', 'x', 'done', 1, 1, 1, ? FROM tasks WHERE number = ?").run(`work-${card}`, card);
    cli("move", `api#${card}`, "review");
  }
  db.close();
}

/** The merge, its check, the queue and the revert. */
async function merges({ js, go, shot, key, click, type }, url) {
  const toast = part => until(async () => (await js('document.querySelector("#toasts").innerText')).includes(part), 10000);
  const shows = part => until(async () => (await js('document.querySelector("#layer dialog")?.innerText ?? ""')).includes(part));
  const message = 'document.querySelector("#layer [name=message]")';
  const master = git("rev-parse", "base").trim();
  git("config", "user.name", "Tester");
  git("config", "user.email", "t@example.com");
  branches(12, 13, 14);

  await go(`${url}/p/api/12`);
  await settled();
  await key("A", 65, 8);
  check("the approval opens the merge", (await shows("Approve and merge")) && (await js('document.querySelector("#layer dialog").matches(":modal")')));
  await js('{ const target = document.querySelector("#layer [name=target]"); target.value = "base"; target.dispatchEvent(new Event("change", { bubbles: true })); }');
  check("the merge has no conflict", await shows("No conflict. 1 commit, 1 file"), await js('document.querySelector("#layer dialog").innerText'));
  await click("#layer .kinds .button:has([value=squash])");
  await js(`${message}.focus(); ${message}.select()`);
  await type("My message");
  const kept = `${message}.value === "My message" && document.activeElement === ${message} && document.querySelector("#layer [value=squash]").checked && document.querySelector("#layer [name=target]").value === "base"`;
  check("the choices of the merge are ready", await js(kept));

  // The branch and the target change while the dialog is open.
  writeFileSync(join(repo, "work-12.txt"), "another line\n");
  git("add", "-A");
  git("commit", "-qm", "The same file");
  cli("comment", "api#20", "A change");
  check("a new conflict shows", (await shows("Conflict with base in 1 file")) && (await shows("Ask the agent to fix")));
  check("the choices stay during a change", await js(kept));
  await shot("merge-conflict");
  git("reset", "-q", "--hard", master);
  cli("comment", "api#20", "Another change");
  check("the conflict goes away", await shows("Add to queue"));

  // The check fails, then the human merges anyway and closes the dialog.
  cli("project", "check", "api", "sleep 1.2; echo it is broken; exit 3");
  check("the dialog knows the check", await shows("The check runs before the merge, in a new folder"));
  await click("#layer footer .primary");
  check("the check shows its time", (await shows("Checking the merged code… 0 s")) && (await shows("Checking the merged code… 1 s")));
  await shot("merge-check");
  check("the failed check shows", (await shows("it is broken")) && (await shows("Merge anyway")));
  check("the message stays after the check", await js(`${message}.value === "My message"`));
  await shot("merge-failed");
  await click("#layer [value=force]");
  await shows("Stop the check");
  await key("Escape", 27);
  await key("Escape", 27);
  check("the dialogs close during the merge", await until(() => js('!document.querySelector("dialog[open]")')));
  await js("document.querySelector(\"#sidebar a[href*='view=review']\").click()");
  check("the end of the merge shows on another page", await toast("Merged api#12 into base"));
  check("the merge is in git", git("log", "-1", "--format=%s", "base").trim() === "My message" && isIn(12, "done"), git("log", "-3", "--oneline", "base"));

  // Stop.
  cli("project", "check", "api", "sleep 30");
  await go(`${url}/p/api?view=review`);
  await settled();
  await click("li[data-card='api#13'] [data-post='/do/approve']");
  await shows("The check runs before the merge, in a new folder");
  await click("#layer footer .primary");
  check("the check can stop", await shows("Stop the check"));
  await click("#layer footer [data-post='/do/stop']");
  check("the check stops", (await toast("Stopped the check. api#13 did not merge.")) && (await shows("Add to queue")) && isIn(13, "review"));
  await key("Escape", 27);
  await until(() => js('!document.querySelector("dialog")'));

  // The queue of the selected cards.
  await go(`${url}/p/api`);
  await settled();
  const merge = '!!document.querySelector("#selected-merge")?.checkVisibility()';
  const select = card => js(`document.querySelector("li[data-card='api#${card}'] .cover").dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, ctrlKey: true }))`);
  await select(20);
  check("a card with no branch cannot merge", !(await js(merge)) && (await js("document.body.classList.contains('selecting')")));
  await select(13);
  await select(14);
  check("cards with a branch can merge", await js(merge));
  await click("#selected-merge");
  check("the queue shows its cards", (await shows("Approve and merge 2 cards")) && (await shows("1 card not in Review with a branch: left out")));
  await shot("merge-queue");
  await click("#layer footer .primary");
  check("the cards go in the queue", (await toast("Added 2 cards to the merge queue")) && (await until(() => js(`!!document.querySelector("li[data-card='api#13'] [title^='Merge queue: number']")`))));
  check("the selection is empty", await until(() => js("!document.body.classList.contains('selecting')")));
  await go(`${url}/p/api/13`);
  await settled();
  await click(".card-dialog [data-post='/do/unqueue']");
  check("a card leaves the queue", await until(() => js(`!document.querySelector("[data-post='/do/unqueue']")`)));

  // The revert.
  await go(`${url}/p/api/12`);
  await settled();
  await click(".card-dialog footer [data-layer^='/layer/revert']");
  await shows("Reason (optional)");
  await js('document.querySelector("#layer [name=reason]").focus()');
  await type("It is slow");
  await shot("revert");
  await click("#layer footer .primary");
  check("the card is reverted", (await toast("Reverted api#12 in base")) && (await until(() => js('!document.querySelector("#layer dialog")'))) && git("log", "-1", "--format=%s", "base").startsWith("Revert"));
  check("the reason is on the card", await until(async () => (await js(text)).includes("It is slow")));
  cli("project", "check", "api", "");
  await go(`${url}/p/api/1`);
}

/** A program that talks ACP. The first word of the message selects what it does. It costs nothing. */
const AGENT = String.raw`
import { createInterface } from "node:readline";
const say = message => process.stdout.write(JSON.stringify({ jsonrpc: "2.0", ...message }) + "\n");
const update = value => say({ method: "session/update", params: { sessionId: "s", update: value } });
const chunk = text => update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text } });
const sleep = ms => new Promise(done => setTimeout(done, ms));
const tool = (id, status, more) => update({ sessionUpdate: "tool_call", toolCallId: id, title: "Tool " + id, kind: "read", status, ...more });
let turn = null;
const end = reason => { say({ id: turn, result: { stopReason: reason } }); turn = null; };
if (process.argv[2] === "headless") {
  console.log("\u001b[32mworks headless\u001b[0m");
  await sleep(1500);
  process.exit(0);
}
for await (const line of createInterface({ input: process.stdin })) {
  const { id, method, params, result } = JSON.parse(line);
  if (method === "initialize") say({ id, result: { protocolVersion: 1, agentCapabilities: { loadSession: true } } });
  else if (method === "session/new" || method === "session/load") {
    say({ id, result: { sessionId: "s" } });
    update({ sessionUpdate: "available_commands_update", availableCommands: [{ name: "compact", description: "Make it short" }] });
  } else if (method === "session/cancel") end("cancelled");
  else if (method === "session/prompt") {
    turn = id;
    const text = params.prompt.map(part => part.text ?? "").join(" ");
    if (text.includes("stream")) (async () => {
      for (let n = 1; n <= 60; n++) { chunk("line " + n + "\n\n"); await sleep(40); }
      end("end_turn");
    })();
    else if (text.includes("permit")) say({ id: "p1", method: "session/request_permission", params: { sessionId: "s", toolCall: { toolCallId: "t9", title: "touch <b>x</b>" }, options: [{ optionId: "yes", name: "Allow", kind: "allow_once" }, { optionId: "no", name: "Deny", kind: "reject_once" }] } });
    else if (text.includes("choose")) say({ id: "e1", method: "elicitation/create", params: { mode: "form", message: "Which color?", requestedSchema: { properties: { q0: { type: "string", title: "Color", oneOf: [{ const: "r", title: "Red" }, { const: "b", title: "Blue" }] } } } } });
    else if (text.includes("change")) (async () => {
      tool("a", "completed", {}); tool("b", "completed", {});
      const content = [{ type: "diff", path: "x.txt", oldText: "old\n", newText: "new\n" }];
      tool("c", "in_progress", { kind: "edit", content });
      await sleep(1200);
      tool("c", "completed", { kind: "edit", content });
      chunk("Changed"); end("end_turn");
    })();
    else if (text.includes("wait")) chunk("I wait");
    else { chunk("hello **human** <img src=x onerror=\"document.title='hacked'\">"); end("end_turn"); }
  } else if (id === "p1" || id === "e1") { chunk("got " + JSON.stringify(result)); end("end_turn"); }
}
`;

/** The conversations, the page "Agents" and the runs that the server starts. */
/** Adds the false agent to the config. */
function addAgents() {
  const program = join(dir, "agent.mjs");
  if (existsSync(program)) return;
  writeFileSync(program, AGENT);
  const command = JSON.stringify(`${process.execPath} ${program}`);
  const old = existsSync(join(env.KARTARO_HOME, "config.toml")) ? readFileSync(join(env.KARTARO_HOME, "config.toml"), "utf8") : "";
  // Only the conversation of `claude` can ask with a form. Its commands start the same program.
  const commands = ["fake", "claude"].map(name => `[agent_commands.${name}]\nacp = ${command}\nheadless = ${command.slice(0, -1)} headless {prompt}"\n`);
  const gui = old.includes("[gui]\n") ? old.replace("[gui]\n", '[gui]\ntalk_detail = "changes"\n') : `${old}\n[gui]\ntalk_detail = "changes"\n`;
  writeFileSync(join(env.KARTARO_HOME, "config.toml"), `custom_agent = "fake"\ndefault_agent = "fake"\n${gui}\n${commands.join("\n")}`);
}

/** The agents and their conversations. */
async function agents({ js, go, size, shot, key, click, type }, url) {
  addAgents();
  const messages = 'document.querySelector(".messages").innerText';
  const says = (part, ms = 8000) => until(async () => (await js(`document.querySelector(".messages")?.innerText ?? ""`)).includes(part), ms);
  const status = part => until(async () => (await js('document.querySelector(".talk [role=status]")?.innerText ?? ""')).includes(part), 8000);
  const field = 'document.querySelector(".message-form textarea")';
  const send = async value => {
    await until(() => js(`!!${field}`));
    await js(`${field}.focus()`);
    await type(value);
    await key("Enter", 13);
  };
  const toast = part => until(async () => (await js('document.querySelector("#toasts").innerText')).includes(part), 8000);

  await size(1400, 860);
  await go(`${url}/p/api?view=chats`);
  check("a project has no conversation", (await js(text)).includes("No conversations yet"));
  await click(".chat-list > .button");
  await until(() => js('!!document.querySelector("#layer #chat-text")'));
  await js('document.querySelector("#chat-text").focus()');
  await type("Say hello");
  check("the new conversation has the agent of the config", (await js('document.querySelector("#layer #agent").value')) === "fake", await js('document.querySelector("#layer dialog").innerText'));
  await js('{ const a = document.querySelector("#layer #agent"); a.value = "fake"; a.dispatchEvent(new Event("change", { bubbles: true })); }');
  await settled();
  check("another agent keeps the message", (await js('document.querySelector("#chat-text").value')) === "Say hello");
  await shot("chat-new");
  await click("#layer footer .primary");
  check("the conversation starts", (await says("hello human")) && (await status("Idle")), await js(text));
  check("a message of an agent has no HTML", (await js('document.title !== "hacked" && !document.querySelector(".messages img")')) && (await js(messages)).includes("<img"));
  check("the list has the conversation", await js('document.querySelectorAll(".chat-list .chat.active").length === 1'));

  // The text comes while the human types.
  await send("stream");
  await says("line 5");
  await js(`${field}.focus()`);
  await type("My next text");
  await js("window.same = document.querySelector('.messages')");
  cli("comment", "api#20", "During the text");
  check("the text comes in parts", (await js(messages)).includes("line 5") && !(await js(messages)).includes("line 60"));
  check("the end of the text shows", await says("line 60"));
  check("the field keeps its text and its focus", await js(`${field}.value === "My next text" && document.activeElement === ${field} && window.same === document.querySelector(".messages")`));
  check("the messages stay at their end", await js('(() => { const box = document.querySelector(".messages"); return box.scrollHeight - box.scrollTop - box.clientHeight < 60 && box.scrollTop > 0; })()'));
  await status("Idle");
  await shot("chat");
  await js(`${field}.value = ""; ${field}.dispatchEvent(new Event("input", { bubbles: true }))`);

  // The tool calls.
  await send("change it");
  check("the diff of a change is open", await until(() => js('document.querySelector(".tool[data-diff]")?.open && !!document.querySelector(".tool[data-diff] .tool-body").innerText.includes("new")')));
  await js('document.querySelector(".tool[data-diff] summary").click()');
  await says("Changed");
  await settled();
  check("a closed diff stays closed", await js('!document.querySelector(".tool[data-diff]").open'));
  check("the other tool calls are one line", await js('document.querySelector(".messages details.group summary").innerText.includes("2 files")'), await js(messages));
  await js('document.querySelector(".messages details.group summary").click()');
  await settled();
  check("a group opens", (await js(messages)).includes("Tool a"));

  // The requests of the agent.
  await send("permit me");
  check("a permission shows", await until(() => js('document.querySelector(".requests")?.innerText.includes("touch <b>x</b>")')));
  check("the state asks for the human", await js('document.querySelector(".talk").dataset.busy !== undefined && document.querySelectorAll(".requests button").length === 2'));
  check("the end of the messages stays above the permission", await until(() => js('(() => { const box = document.querySelector(".messages"); return box.scrollHeight - box.scrollTop - box.clientHeight < 60; })()'), 1000));
  await shot("chat-permission");
  await click(".requests .primary");
  check("the agent gets the permission", await says('"optionId":"yes"'));
  await status("Idle");
  const talk = await js('document.querySelector(".talk").dataset.talk');
  await js('post("/do/chat", { project: "api", agent: "claude", text: "choose one" })');
  await until(() => js('!!document.querySelector(".requests input[type=radio]")'));
  await js('document.querySelectorAll(".requests input[type=radio]")[1].click()');
  cli("comment", "api#20", "During the question");
  await settled();
  check("a selected answer stays", await js('document.querySelectorAll(".requests input[type=radio]")[1].checked'));
  await click(".requests .primary");
  check("the agent gets the answer", await says('"q0":"b"'), await js(messages));
  await status("Idle");
  await go(`${url}/p/api?view=chats&talk=${talk}`);
  await says("line 60");

  // The menus of the field.
  await js(`${field}.focus()`);
  await type("/com");
  check("the commands show", await until(() => js('document.querySelector("#talk-menu").matches(":popover-open") && document.querySelector("#talk-menu").innerText.includes("/compact")')));
  await shot("chat-menu");
  await key("Enter", 13);
  check("Enter uses the command", (await js(`${field}.value`)) === "/compact ", await js(`${field}.value`));
  await js(`${field}.value = "one\\nsee "; ${field}.setSelectionRange(8, 8)`);
  writeFileSync(join(repo, "read-me.md"), "");
  await type("@read");
  await until(() => js('document.querySelector("#talk-menu").matches(":popover-open")'));
  await key("Tab", 9);
  check("a file goes in its line", (await js(`${field}.value`)) === "one\nsee @read-me.md ", JSON.stringify(await js(`${field}.value`)));
  await js(`${field}.value = ""; ${field}.dispatchEvent(new Event("input", { bubbles: true }))`);

  // The end of a turn, a notification on another page, the end of the conversation.
  await send("wait for me");
  await says("I wait");
  await status("Working");
  await js('[...document.querySelectorAll(".message-form button")].find(b => b.innerText === "Stop turn").click()');
  check("the human stops the turn", await status("Idle"));
  await send("permit me again");
  await until(() => js('!!document.querySelector(".requests .primary")'));
  await click(".requests .primary");
  await status("Idle");
  await go(`${url}/p/api`);
  await settled();
  await js(`post("/do/talk-send", { talk: ${talk}, text: "permit me" })`);
  check("another page tells that the agent asks", await toast("permission"), await js('document.querySelector("#toasts").innerText'));
  check("the conversation waits for the human", await until(() => js('document.querySelector("#sidebar").innerText.includes("Agents")')));
  await go(`${url}/?view=agents`);
  check("the page of the agents shows it", await until(async () => /needs attention/i.test(await js(text))), await js(text));
  await shot("agents");
  await size(390, 780);
  await shot("agents-phone");
  await go(`${url}/p/api?view=chats&talk=${talk}`);
  await says("line 60");
  check("the conversation fits on a phone", await js("document.documentElement.scrollWidth === 390 && document.querySelector('.message-form').getBoundingClientRect().bottom <= 780"), await js("document.documentElement.scrollWidth"));
  await shot("chat-phone");
  await size(1400, 860);
  await click(".requests button:not(.primary)");
  await status("Idle");
  await js('[...document.querySelectorAll(".talk > header button")].find(b => b.innerText === "End conversation").click()');
  check("the conversation ends", await status("ended"));
  await send("hello again");
  check("a message starts it again", (await status("Idle")) && (await until(async () => (await js(messages)).split("hello human").length === 3)), await js(messages));
  await js('[...document.querySelectorAll(".talk > header button")].find(b => b.innerText === "End conversation").click()');
  await status("ended");

  // The agent of a card.
  await go(`${url}/p/api`);
  await settled();
  const item = label => `[...document.querySelectorAll("#layer .menu-item")].find(i => i.innerText.includes("${label}"))`;
  await js('document.querySelector(\'li[data-card="api#20"] [data-menu]\').click()');
  await until(() => js(`!!${item("Run agent")}`));
  await js(`${item("Run agent")}.click()`);
  await until(() => js(`!!${item("fake")}`));
  const items = await js('[...document.querySelectorAll("#layer .menu-item")].map(i => i.innerText.trim()).join()');
  check("a card has no agent in a terminal", items.includes("fake in a conversation") && !items.includes("terminal") && !items.includes("in Kartaro"), items);
  await js(`${item("fake in a conversation")}.click()`);
  check("the agent of a card opens its conversation", (await until(() => js('new URLSearchParams(location.search).has("talk")'))) && (await says("Changed")) && (await status("message")), await js(text));
  await go(`${url}/p/api/20`);
  check("the card shows its conversation", await until(() => js('document.querySelector(".card-dialog").innerText.includes("Show conversation")')), await js('document.querySelector(".card-dialog").innerText'));
  await js('[...document.querySelectorAll(".card-dialog h3")].find(h => h.innerText.match(/conversation/i)).scrollIntoView()');
  await shot("card-conversation");

  // The server starts the agents of a workflow.
  const other = join(dir, "bot");
  mkdirSync(other);
  execFileSync("git", ["init", "-q"], { cwd: other });
  execFileSync(bin, ["project", "add", "bot", "--name", "Bot"], { env, cwd: other });
  cli("add", "-p", "bot", "Work with no human");
  const db = new DatabaseSync(join(env.KARTARO_HOME, "kartaro.db"));
  const rule = { enabled: true, agent: "fake", mode: "headless" };
  db.prepare("UPDATE projects SET workflow = ? WHERE key = 'bot'").run(JSON.stringify({ work: rule }));
  db.close();
  await go(`${url}/p/bot?view=agents`);
  check("the server starts the agent of a workflow", await until(async () => (await js(text)).includes("works headless"), 15000), await js(text));
  await shot("agents-run");
  await go(`${url}/p/bot/1`);
  check("the card shows its run", await until(async () => /Workflow[\s\S]*work by/i.test(await js('document.querySelector(".card-dialog").innerText'))), await js('document.querySelector(".card-dialog").innerText'));
  await js('[...document.querySelectorAll(".card-dialog h3")].find(h => h.innerText.match(/workflow/i)).scrollIntoView()');
  await shot("card-run");
}

/** A git server with 60 issues, as the CLI of GitLab. */
const GLAB = String.raw`#!${process.execPath}
const path = process.argv.slice(2).find(part => part.includes("issues")) ?? "";
const issue = iid => ({ iid, title: "Issue " + iid + " <b>bold</b>", description: iid % 2 ? "The text of " + iid : "", web_url: "https://x/" + iid, labels: ["bug"] });
const one = path.match(/issues\/(\d+)/);
const page = Number(path.match(/[?&]page=(\d+)/)?.[1] ?? 1);
const found = Array.from({ length: 60 }, (_, i) => i + 1).filter(n => !path.includes("search=Issue%207") || n === 7);
process.stdout.write(JSON.stringify(one ? issue(Number(one[1])) : found.slice((page - 1) * 50, page * 50).map(issue)));
`;

/** Changes the data as another process does. The comment tells the server that the board changed. */
function change(sql, ...values) {
  const db = new DatabaseSync(join(env.KARTARO_HOME, "kartaro.db"));
  db.prepare(sql).run(...values);
  db.close();
  cli("comment", "api#20", "A change");
}

/** The plans, the schedules, the costs, the issues, the activity and the absence of a project. */
async function project({ js, go, size, shot, key, click, type, problems }, url) {
  const page = part => until(async () => (await js(text)).includes(part), 8000);
  const layer = query => until(() => js(`!!document.querySelector("#layer ${query}")`));
  const closed = () => until(() => js('!document.querySelector("#layer dialog")'));
  const toast = part => until(async () => (await js('document.querySelector("#toasts").innerText')).includes(part), 8000);
  const fits = () => js("document.documentElement.scrollWidth === innerWidth");
  const replace = async (query, value) => {
    await js(`{ const field = document.querySelector(${JSON.stringify(query)}); field.focus(); field.select(); }`);
    await type(value);
  };

  addAgents();

  // A plan, from its goal to its cards.
  await size(1400, 860);
  await go(`${url}/p/api?view=plans`);
  check("a project has no plan", await page("No plans yet"));
  await js('openLayer("/layer/plan?project=api")');
  await layer("#plan-goal");
  await type("Move to Postgres");
  await click("#layer footer .primary");
  check("the agent of a plan starts in its page", (await until(() => js('new URLSearchParams(location.search).has("plan")'))) && (await page("Changed")), await js(text));
  await shot("plan-agent");
  const items = [{ title: "Schema <img src=x>", description: "The **tables**" }, { title: "Backfill", waits_on: [1] }, { title: "Docs" }];
  change("UPDATE plans SET state = 'ready', revision = 1, items = ?, summary = 'Use one database'", JSON.stringify(items));
  const stages = 'document.querySelector(".stages")?.innerText ?? ""';
  check("the draft shows when it is ready", await until(async () => (await js(stages)).includes("Backfill")), await js(text));
  check("a draft of an agent has no HTML", await js('!document.querySelector(".stages img, .panel-body img")'));
  await js('[...document.querySelectorAll(".stage-card .cover")].find(a => a.innerText.includes("Backfill")).click()');
  await until(() => js('document.querySelector(".stage-card.selected")?.innerText.includes("Backfill")'));
  await js('[...document.querySelectorAll(".panel-body a")].find(a => a.innerText.includes("Edit")).click()');
  await until(() => js('!!document.querySelector("#draft-title")'));
  await replace("#draft-title", "For the second card");
  change("UPDATE plans SET revision = 2, edits = '', items = ?", JSON.stringify([items[0], { title: "Docs" }, { title: "Backfill", waits_on: [1] }]));
  check("a text gets no other card", await until(() => js('document.querySelector("#draft-title").value === "Docs"')), await js('document.querySelector("#draft-title").value'));
  check("the human gets the text back", await toast("This text was not saved. Click to copy it: For the second card"), await js('document.querySelector("#toasts").innerText'));
  await sleep(900);
  // The browser tells each refused write as an error. This one is correct.
  const refused = problems.findIndex(text => text.includes("422") && text.endsWith("/do/draft"));
  check("the server refuses the text of the old draft", refused >= 0 && problems.splice(refused, 1).length === 1);
  check("the new draft has no text of the old one", !(await js(stages)).includes("For the second card"), await js(stages));
  await js('[...document.querySelectorAll("#toasts .toast")].forEach(line => line.remove())');
  change("UPDATE plans SET revision = 3, items = ?", JSON.stringify(items));
  await until(() => js('document.querySelector("#draft-title").value === "Backfill"'));
  await js("document.activeElement.blur()");
  await replace("#draft-title", "Copy the rows");
  cli("comment", "api#20", "During the title");
  await settled();
  check("a change of the board keeps the text of a draft", await js('document.activeElement.id === "draft-title" && document.activeElement.value === "Copy the rows"'));
  check("the title saves itself", await until(async () => (await js(stages)).includes("Copy the rows")), await js(stages));
  check("the title goes to the card of the panel", await js('document.querySelectorAll(".stage")[1].innerText.includes("Copy the rows")'), await js(stages));
  check("the field keeps the focus after its save", await js('document.activeElement.id === "draft-title"'));
  await replace('[name="comment"]', "Use batches");
  check("a comment lets the human ask for changes", await until(() => js('[...document.querySelectorAll(".plan-foot button")].some(b => b.innerText.includes("Ask for changes (1)") && !b.disabled)')), await js('document.querySelector(".plan-foot").innerText'));
  await shot("plan-draft");
  await js('[...document.querySelectorAll(".stage-card")].find(c => c.innerText.includes("Docs")).querySelector("[role=checkbox]").click()');
  check("a card stays out of the plan", await until(() => js('document.querySelector(".plan-foot .primary").innerText.includes("Create 2 cards")')), await js('document.querySelector(".plan-foot").innerText'));
  await size(390, 780);
  check("a draft fits on a phone", await fits(), await js("document.documentElement.scrollWidth"));
  await shot("plan-draft-phone");
  await size(1400, 860);
  await click(".plan-foot .primary");
  check("the plan makes its cards", (await toast("Created 2 cards")) && (await page("0 of 2 done")), await js('document.querySelector("#toasts").innerText + document.querySelector("#layer").innerText'));
  await shot("plan-progress");
  await go(`${url}/p/api?view=plans&tab=timeline`);
  await shot("plan-roadmap");

  // The schedules.
  await go(`${url}/p/api?view=schedules`);
  await js('[...document.querySelectorAll(".nothing button")].find(b => b.innerText.includes("New schedule")).click()');
  await layer("#schedule-title");
  await replace("#schedule-title", "Update the packages");
  await js('document.querySelector("#layer [name=when][value=every]").click()');
  await js('document.querySelector("#layer [name=hours]").scrollIntoView({ block: "center" })');
  await replace("#layer [name=hours]", "12");
  const starts = 'document.querySelector("#layer output").innerText';
  const twelve = await until(async () => {
    const [first, second] = [...(await js(starts)).matchAll(/(\d\d):\d\d/g)].map(m => Number(m[1]));
    return second === (first + 12) % 24;
  });
  check("the dialog shows the next starts", twelve, await js(starts));
  await js('{ const agent = document.querySelector("#layer #agent"); agent.value = "fake"; agent.dispatchEvent(new Event("change", { bubbles: true })); }');
  await settled();
  check("another agent keeps the other fields", await js('document.querySelector("#schedule-title").value === "Update the packages" && document.querySelector("#layer [name=when]:checked").value === "every" && document.querySelector("#layer #agent").value === "fake"'));
  await shot("schedule");
  await click("#layer footer .primary");
  check("the schedule is in the list", (await closed()) && (await page("Every 12 hours")), await js(text));
  await click(".schedule .switch");
  check("a schedule turns off", await until(() => js('document.querySelector(".schedule .switch").ariaChecked === "false"')));
  await click(".schedule .switch");
  await until(() => js('document.querySelector(".schedule .switch").ariaChecked === "true"'));
  await go(`${url}/p/api?view=schedules&tab=month`);
  check("the month shows the starts", (await js('document.querySelectorAll(".month .day").length % 7')) === 0 && (await js('document.querySelectorAll(".month .entry").length')) > 0);
  await js('[...document.querySelectorAll(".month .day > .new:not(.all-day)")].at(-1).click()');
  await layer("#schedule-title");
  check("a click on a day starts a schedule of one time", await js('document.querySelector("#layer [name=when]:checked").value === "once" && document.querySelector("#layer [name=at]").checkVisibility()'));
  check("the text of the last schedule is gone", (await js('document.querySelector("#schedule-title").value')) === "", await js('document.querySelector("#schedule-title").value'));
  await key("Escape", 27);
  await closed();
  await go(`${url}/p/api?view=schedules&tab=week`);
  check("the week starts in the morning", await until(() => js('document.querySelector(".week").scrollTop > 100')), await js('document.querySelector(".week").scrollTop'));
  await size(390, 780);
  for (const tab of ["", "month", "week"]) {
    await go(`${url}/p/api?view=schedules&tab=${tab}`);
    check(`the schedules fit on a phone ${tab}`, await fits(), await js("document.documentElement.scrollWidth"));
  }
  await go(`${url}/p/api?view=costs&tab=all`);
  check("the costs fit on a phone", (await fits()) && /by source/i.test(await js(text)), await js(text));
  await size(1400, 860);

  // The issues of the git server.
  writeFileSync(join(tools, "glab"), GLAB, { mode: 0o755 });
  change("UPDATE projects SET forge = ? WHERE key = 'api'", JSON.stringify({ delivery: "request", kind: "gitlab", host: "git.example.com", path: "group/api", remote: "origin" }));
  const issues = 'document.querySelectorAll("#layer li").length';
  await js('openLayer("/layer/issues?project=api")');
  check("the issues of the server show", await until(async () => (await js(issues)) === 50), await js('document.querySelector("#layer")?.innerText'));
  check("an issue has no HTML", await js('!document.querySelector("#layer li b")'));
  await js('document.querySelector("#layer [name=issue-7]").click()');
  await js('document.querySelector("#layer [name=issue-9]").click()');
  await js('[...document.querySelectorAll("#layer button")].find(b => b.innerText === "Next").click()');
  await until(async () => (await js(issues)) === 10);
  await js('document.querySelector("#layer [name=issue-55]").click()');
  const button = 'document.querySelector("#layer footer .primary").innerText';
  check("the issues of each page count", await until(async () => (await js(button)).includes("3")), await js(button));
  await shot("issues");
  await replace("#layer [name=search]", "Issue 7");
  await key("Enter", 13);
  check("a search keeps the selected issues", (await until(async () => (await js(issues)) === 1)) && (await js('document.querySelector("#layer [name=issue-7]").checked')) && (await js(button)).includes("3"), await js(button));
  await click("#layer footer .primary");
  check("the issues become cards", (await toast("Created 3 cards")) && (await closed()), await js('document.querySelector("#toasts").innerText'));
  await go(`${url}/p/api`);
  await js('openLayer("/layer/issues?project=api")');
  check("an issue with a card has no new one", await until(() => js('document.querySelector("#layer [name=issue-7]")?.disabled')));
  await key("Escape", 27);
  await closed();

  // The activity.
  await js('document.querySelector(".bell").click()');
  await layer(".news");
  await key("Escape", 27);
  await until(() => js('!document.querySelector(".bell .bubble")'));
  await sleep(1100); // The time of the activity has seconds.
  change("INSERT INTO comments (task_id, author_kind, author, body, kind, created_at) SELECT id, 'agent', 'pi', 'A new note', 'comment', unixepoch() FROM tasks WHERE number = 20 AND project_id = (SELECT id FROM projects WHERE key = 'api')");
  check("the bell counts the new activity", await until(() => js('document.querySelector(".bell .bubble")?.innerText === "1"')), await js('document.querySelector(".bell").innerText'));
  await click(".bell");
  await layer(".news .dot");
  await shot("activity");
  check("the bell is empty after a look", await until(() => js('!document.querySelector(".bell .bubble")')));
  await js('document.querySelector("#layer .needs").click()');
  check("the filter hides the other items", await js('[...document.querySelectorAll("#layer [data-quiet]")].every(a => !a.checkVisibility())'));
  await key("Escape", 27);

  // An absence. The window writes the same file.
  await js("document.activeElement.blur()");
  const now = Math.floor(Date.now() / 1000);
  writeFileSync(join(env.KARTARO_HOME, "away.json"), JSON.stringify({ seen: now, period: [now - 7200, now + 5] }));
  cli("comment", "api#20", "After the absence");
  check("a line tells what the agents did", await page("While you were away"), await js(text));
  await shot("away-line");
  await go(`${url}/?view=inbox`);
  check("the digest is in Waiting for me", (await page("While you were away")) && (await js(text)).includes("Dismiss"), await js(text));
  await shot("away");
  await js('[...document.querySelectorAll("button")].find(b => b.innerText === "Dismiss").click()');
  check("the human closes the digest", await until(async () => !(await js(text)).includes("While you were away")));
}

/** The settings of Kartaro and of a project, and a new project. */
async function settings({ js, go, size, shot, key, click, type, problems }, url) {
  addAgents();
  const page = part => until(async () => (await js(text)).includes(part), 8000);
  const layer = query => until(() => js(`!!document.querySelector("#layer ${query}")`));
  const closed = () => until(() => js('!document.querySelector("#layer dialog")'));
  const toast = part => until(async () => (await js('document.querySelector("#toasts").innerText')).includes(part), 8000);
  const config = () => readFileSync(join(env.KARTARO_HOME, "config.toml"), "utf8");
  // The row or the block with this label, and a button in it.
  const row = label => `[...document.querySelectorAll(".setting")].find(row => row.querySelector("strong")?.innerText.trim() === ${JSON.stringify(label)})`;
  const press = (label, button) => js(`[...${row(label)}.querySelectorAll("button")].find(b => (b.innerText.trim() || b.title) === ${JSON.stringify(button)}).click()`);
  const replace = async (label, value) => {
    await js(`{ const field = ${row(label)}.querySelector("[name=text]"); field.focus(); field.select(); }`);
    await type(value);
  };
  const open = async tab => {
    await go(`${url}/p/api?view=settings&tab=${tab}`);
    await until(() => js(`!!document.querySelector("[id^=settings-${tab}-]")`));
  };
  await size(1400, 860);

  // The page of a project.
  await open("project");
  await replace("Name", "The public API");
  await js('[...document.querySelectorAll(".swatch")].at(3).closest("button").click()');
  check("a click saves a choice", await until(() => js('[...document.querySelectorAll(".swatch")].at(3).closest("button").getAttribute("aria-current") === "true"')));
  check("a choice does not remove a text that is not saved", await js(`${row("Name")}.querySelector("[name=text]").value === "The public API"`));
  await press("Name", "Save");
  check("the new name shows in the sidebar", await until(async () => (await js('document.querySelector(".switcher-button").innerText')).includes("The public API")));
  await replace("Instructions", "Use make <b>check</b>");
  cli("comment", "api#1", "A change during the edit");
  await sleep(600);
  check("a change of the board keeps the text", await js(`${row("Instructions")}.querySelector("textarea").value === "Use make <b>check</b>" && document.activeElement.tagName === "TEXTAREA"`));
  await press("Instructions", "Save");
  check("the instructions are saved", await toast("Saved the project instructions"));
  check("the browser only shows the commands", await js('![...document.querySelectorAll("input, textarea")].some(field => /command/i.test(field.name + field.ariaLabel))'));
  await shot("settings-project");

  // The workflow.
  await open("workflow");
  await js('[...document.querySelectorAll(".choice-card")].find(card => card.innerText.includes("Assisted")).click()');
  await layer("dialog");
  check("agents start only after a question", (await js('document.querySelector("#layer").innerText')).includes("will start agents now"), await js('document.querySelector("#layer").innerText'));
  await shot("settings-question");
  await key("Escape", 27);
  await closed();
  check("Escape starts no agent", !(await js('document.querySelector(".choice-card[aria-pressed=true]")?.innerText ?? ""')).includes("Assisted"));
  const runs = () => js(`Number(${row("Runs of a card")}.querySelector(".step").innerText)`);
  const old = await runs();
  await press("Runs of a card", "More");
  check("a step changes a limit", await until(async () => (await runs()) === old + 1), await js(`${row("Runs of a card")}.innerText`));
  await press("Agent", "Change…");
  await layer("select[name=agent]");
  const pick = value => js(`{ const field = document.querySelector("#layer select[name=agent]"); field.value = ${JSON.stringify(value)}; field.dispatchEvent(new Event("change", { bubbles: true })); }`);
  await pick("claude");
  check("the dialog shows the fields of the agent", await until(async () => (await js('document.querySelector("#layer").innerText')).includes("Effort")), await js('document.querySelector("#layer").innerText'));
  await click("#layer footer .primary");
  await closed();
  check("the stage has its agent", await until(async () => (await js(`${row("Agent")}.innerText`)).includes("Claude")), await js(`${row("Agent")}.innerText`));
  await js('[...document.querySelectorAll("button")].find(b => b.innerText.includes("Add a row")).click()');
  await layer("#route-tag");
  await js('document.querySelector("#route-tag").focus()');
  await type("backend");
  await click("#layer footer .primary");
  await closed();
  check("a tag has its agent", await page("#backend"), await js(text));
  await shot("settings-workflow");

  // The team.
  await open("team");
  await js('[...document.querySelectorAll("button")].find(b => b.innerText.includes("New member")).click()');
  await layer("#member-name");
  await type("Ana");
  await pick("claude");
  await until(async () => (await js('document.querySelector("#layer").innerText')).includes("Effort"));
  check("another agent keeps the name", await js('document.querySelector("#member-name").value === "Ana"'));
  await shot("settings-member");
  await click("#layer footer .primary");
  await closed();
  check("the team has a new member", await until(() => js(`!!${row("Ana")} || [...document.querySelectorAll(".setting strong")].some(name => name.innerText.includes("Ana"))`)));
  await js('[...document.querySelectorAll("a")].find(a => a.innerText === "Memory" && a.href.includes("item=")).click()');
  await page("Memory of Ana");
  await js('document.querySelector("#set-member-note-new textarea").focus()');
  await type("Ask before a migration");
  await js('document.activeElement.closest("form").requestSubmit()');
  check("a member has a note", await until(() => js('[...document.querySelectorAll(".memory-note .text")].some(note => note.innerText === "Ask before a migration")')));
  check("the field is empty after the save", await until(() => js('document.querySelector("#set-member-note-new textarea").value === ""')));
  await shot("settings-memory");

  // The settings of Kartaro, and a change of the window.
  await open("general");
  const saved = config();
  await open("sidebar");
  check("a page of Kartaro opens from a project", await js('document.querySelector(".switcher-button").innerText.includes("API")'));
  await go(`${url}/p/api`);
  check("the columns are the default ones", await until(() => js('!!document.querySelector("#col-review")')));
  await until(() => js("document.querySelector('#live').getAttribute('hx-trigger') !== null"));
  writeFileSync(join(env.KARTARO_HOME, "config.toml"), `${saved.replace("[gui.columns]\n", "")}\n[gui.columns]\napi = ["todo", "doing"]\n`);
  check("a change of config.toml shows in an open page", await until(() => js('!document.querySelector("#col-review .cards")'), 8000), config());
  writeFileSync(join(env.KARTARO_HOME, "config.toml"), saved);

  // Each page on a phone.
  await size(390, 780);
  for (const tab of ["project", "workflow", "team", "budget", "server", "sandbox", "memory", "columns", "general", "appearance", "notifications", "integrations", "agents", "prompts", "storage", "log", "sidebar"]) {
    await open(tab);
    const wide = await js('[...document.querySelectorAll(".settings-page *")].filter(e => e.checkVisibility() && e.getBoundingClientRect().right > innerWidth + 1 && !e.closest("pre, code, .log")).map(e => e.outerHTML.slice(0, 120)).slice(0, 3).join("\\n")');
    check(`the page ${tab} fits a phone`, (await js("document.documentElement.scrollWidth === innerWidth")) && !wide, wide);
    if (["workflow", "project"].includes(tab)) await shot(`settings-${tab}-phone`);
  }
  await size(1400, 860);

  // A new project with its folder, and its end.
  await js('openLayer("/layer/project-new")');
  await layer("#project-name");
  await type("Shop");
  await js('document.querySelector("#layer [data-layer^=\\"/layer/folders\\"]").click()');
  await until(async () => (await js('document.querySelector("#layer").innerText')).includes("projects"));
  check("the folders are only the ones of the home", !(await js('document.querySelector("#layer").innerText')).includes(".gitconfig"));
  const folder = name => js(`[...document.querySelectorAll("#layer .menu-item")].find(b => b.innerText.trim() === ${JSON.stringify(name)}).click()`);
  await folder("projects");
  await until(() => js('[...document.querySelectorAll("#layer .menu-item")].some(b => b.innerText.trim() === "shop")'));
  await folder("shop");
  await until(() => js('[...document.querySelectorAll("#layer button")].some(b => b.innerText === "Use this folder" && !b.disabled && b.dataset.layer?.includes("shop"))'));
  await shot("settings-folders");
  await js('[...document.querySelectorAll("#layer button")].find(b => b.innerText === "Use this folder").click()');
  check("the choice of a folder keeps the name", await until(() => js('document.querySelector("#project-name")?.value === "Shop"')), await js('document.querySelector("#layer").innerText'));
  await js('document.querySelector("#layer input[name=autonomy][value=Off]").click()');
  await shot("settings-new-project");
  await click("#layer footer .primary");
  check("the new project opens", await until(() => js('location.pathname === "/p/shop"')), await js("location.href + document.querySelector('#toasts').innerText"));
  await go(`${url}/p/shop?view=settings&tab=project`);
  await js('[...document.querySelectorAll("#app button")].find(b => b.innerText.startsWith("Delete")).click()');
  await layer("input[name=text]");
  await js('document.querySelector("#layer input[name=text]").focus()');
  await type("wrong");
  await js('document.querySelector("#layer form").requestSubmit()');
  check("a wrong key deletes nothing", (await toast("Type shop")) && cli("project", "list").includes("shop"));
  await js('{ const field = document.querySelector("#layer input[name=text]"); field.focus(); field.select(); }');
  await type("shop");
  await js('document.querySelector("#layer form").requestSubmit()');
  check("the key deletes the project", (await until(() => js('location.pathname === "/"'))) && !cli("project", "list").includes("shop"), await js("location.href"));
  // The wrong key, and the page of the deleted project.
  problems.splice(0, problems.length, ...problems.filter(line => !line.includes("422") && !line.includes("/p/shop")));
}

/** The board, a change of another process, the filter and the dialog of a card. */
async function board({ js, go, size, shot, key, click }, url) {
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
  await settled();
  check("the text in a field and its focus stay", await js('document.activeElement.id === "filter" && document.activeElement.value === "number 1 and more"'));
  for (let i = 0; i < 4; i++) cli("move", "api#4", i % 2 ? "todo" : "doing");
  cli("move", "api#4", "review");
  check("the last of many changes shows", await until(() => js(inColumn(4, "review"))));
  const query = value => js(`{ const i = document.querySelector("#filter"); i.focus(); i.value = ${JSON.stringify(value)}; i.dispatchEvent(new Event("input", { bubbles: true })); }`);
  await query("number 2");
  await until(() => js('new URLSearchParams(location.search).get("q") === "number 2"'));
  await sleep(200);
  await js("document.activeElement.blur(); history.back()");
  check("Back also changes the text of the filter", await until(() => js('document.querySelector("#filter").value === "number 1" && new URLSearchParams(location.search).get("q") === "number 1"')), await js('[document.querySelector("#filter").value, location.search].join()'));
  await query("number 1");
  await until(async () => (await js(cards)) === 13 && (await js("location.search")).includes("1"));
  // A click on a card before the search starts.
  await query("number 2");
  await js("document.querySelector(\"a.cover[href^='/p/api/4']\").click()");
  await until(() => js('document.querySelector("dialog")?.open'));
  await sleep(600);
  check("a late search does not close a card", await js('document.querySelector("dialog")?.matches(":modal") && location.pathname === "/p/api/4"'));
  await key("Escape", 27);
  check("the search starts after the card closes", await until(() => js('!document.querySelector("dialog") && new URLSearchParams(location.search).get("q") === "number 2"')), await js("location.href"));
  await query("number 1");
  await until(async () => (await js(cards)) === 13 && (await js("location.search")).includes("1"));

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
  const shown = path => js(`location.pathname === "${path}" && !!document.querySelector(".card-dialog[open]")?.innerText.includes("api#${path.split("/").at(-1)}")`);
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
}

/** The board on a phone. */
async function phone({ js, go, size, shot }, url) {
  await go(`${url}/p/api/1`);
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

  const parts = { board, writes, dialogs, code, merges, agents, project, settings, phone };
  const only = process.env.ONLY?.split(" ");
  for (const [name, part] of Object.entries(parts)) if (!only || only.includes(name)) await part(tab, url);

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
// A conversation continues when the server ends. The path of the folder is in the command of each false agent.
spawnSync("pkill", ["-f", dir]);
await sleep(300);
if (process.env.KEEP) console.log("the data is in", dir);
else rmSync(dir, { recursive: true, force: true });
console.log(failed ? `web-check: ${failed} failed` : "web-check: ok");
process.exit(failed ? 1 : 0);
