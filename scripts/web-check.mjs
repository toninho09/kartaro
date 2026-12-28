// Checks the web interface in a real Chrome with a temporary data folder:
// node scripts/web-check.mjs <kartaro binary> [folder for the screenshots]
// It needs Node 22 and Chrome or Chromium. CHROME gives another program.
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
  let last = 0;
  socket.onmessage = message => {
    const data = JSON.parse(message.data);
    if (data.id) return waiting.get(data.id)(data);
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
  const key = async (name, code) => {
    for (const type of ["keyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key: name, code: name, windowsVirtualKeyCode: code });
  };
  const go = async address => {
    await js("window.old = true");
    await send("Page.navigate", { url: address });
    await until(() => js('!window.old && document.readyState === "complete"'));
  };
  return { send, js, size, shot, key, go, problems };
}

const text = 'document.body.innerText';
const cards = 'document.querySelectorAll(".card").length';
const inColumn = (number, status) => `!!document.querySelector("#col-${status} a[href^='/p/api/${number}']")`;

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
  const { js, go, size, shot, key, problems } = tab;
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
  await js("history.back()");
  check("Back opens it again", await until(() => js('document.querySelector("dialog")?.matches(":modal") && location.pathname === "/p/api/4"')));
  await go(`${url}/p/api/1`);
  check("the text of a card is only text", (await js("document.title")).startsWith("api#1") && (await js('!document.querySelector("dialog img, dialog script, dialog b")')) && (await js(text)).includes("<script>"));
  check("an address opens its card", await js('document.querySelector("dialog").matches(":modal")'));
  await shot("card");

  // A phone.
  await size(390, 780);
  await shot("card-phone");
  await go(`${url}/p/api`);
  check("a phone shows one column", await js('document.querySelector("#col-todo").getBoundingClientRect().width === 390 && document.documentElement.scrollWidth === 390'));
  await js("document.querySelector('.tabs a[data-column=col-review]').click()");
  check("a tab goes to its column", await until(() => js('Math.abs(document.querySelector("#col-review").getBoundingClientRect().left) < 2 && document.querySelector(".tabs .active").dataset.column === "col-review"')));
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
rmSync(dir, { recursive: true, force: true });
console.log(failed ? `web-check: ${failed} failed` : "web-check: ok");
process.exit(failed ? 1 : 0);
