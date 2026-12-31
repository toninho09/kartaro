const $ = (s, root = document) => root.querySelector(s);
const $$ = (s, root = document) => [...root.querySelectorAll(s)];
const calm = matchMedia("(prefers-reduced-motion: reduce)");

/* ---------- Language ---------- */

let lang = "en";
const t = () => TEXT[lang];
const ATTRS = { i18n: null, i18nAlt: "alt", i18nAria: "aria-label", i18nPlaceholder: "placeholder" };
const english = new Map(); // element → the English text of index.html
const englishTitle = document.title;
const PAGE = $("[rel=canonical]").href;

function eachText(fn) {
  for (const [data, attr] of Object.entries(ATTRS)) {
    const name = "data-" + data.replace(/[A-Z]/g, (c) => "-" + c.toLowerCase());
    for (const el of $$(`[${name}]`)) fn(el, el.dataset[data], attr);
  }
}

eachText((el, key, attr) => {
  const saved = english.get(el) ?? {};
  saved[attr ?? "html"] = attr ? el.getAttribute(attr) : el.innerHTML;
  english.set(el, saved);
});

function setLang(next, save) {
  lang = next;
  document.documentElement.lang = next === "pt" ? "pt-BR" : "en";
  document.title = next === "pt" ? PT.title : englishTitle;
  eachText((el, key, attr) => {
    const text = next === "pt" ? PT[key] : english.get(el)[attr ?? "html"];
    if (attr) el.setAttribute(attr, text);
    else el.innerHTML = text;
  });
  for (const b of $$("[data-lang]")) b.setAttribute("aria-pressed", b.dataset.lang === next);
  $("[rel=canonical]").href = PAGE + (next === "pt" ? "?lang=pt" : "");
  if (save) try {
    localStorage.setItem("lang", next);
    // The address wins over the saved language, so it must change too.
    history.replaceState(null, "", "?lang=" + next + location.hash);
  } catch {}
  for (const card of cards) draw(card);
  place();
  renderAgents();
  renderMode();
  renderTeam();
  renderSetup();
  renderMemory();
  renderReceipt();
}

/* ---------- Hero: the board ---------- */

const TASKS = [
  { id: 15, who: "CC", cost: 0.41, add: 64, del: 12, en: "Use HTTP/2 for the GraphQL gateway", pt: "Usar HTTP/2 no gateway GraphQL",
    ask: { en: ["Keep HTTP/1.1 as a fallback?", "Keep it", "Drop it"], pt: ["Manter HTTP/1.1 como alternativa?", "Manter", "Remover"] },
    note: { en: ["Keep HTTP/1.1 as a fallback.", "Use only HTTP/2. Drop HTTP/1.1."], pt: ["Mantenha HTTP/1.1 como alternativa.", "Use só HTTP/2. Remova o HTTP/1.1."] } },
  { id: 6, who: "CC", cost: 0.58, add: 118, del: 4, en: "Test the payment intents endpoint", pt: "Testar o endpoint de pagamentos" },
  { id: 9, who: "CX", cost: 0.36, add: 73, del: 9, en: "Show the payment status", pt: "Mostrar o status do pagamento",
    ask: { en: ["What do we show when a payment fails?", "A retry button", "A support link"], pt: ["O que mostrar quando o pagamento falha?", "Botão de tentar de novo", "Link para o suporte"] },
    note: { en: ["When a payment fails, show a retry button.", "When a payment fails, show a link to the support."], pt: ["Quando o pagamento falha, mostre um botão de tentar de novo.", "Quando o pagamento falha, mostre um link para o suporte."] } },
  { id: 13, who: "CC", cost: 0.29, add: 22, del: 3, en: "Fix the race in the cart merge", pt: "Corrigir a corrida no carrinho" },
  { id: 16, who: "GE", cost: 0.19, add: 41, del: 6, en: "Cache the product feed in Redis", pt: "Pôr o feed de produtos no Redis",
    ask: { en: ["How long do we keep the feed?", "5 minutes", "1 hour"], pt: ["Por quanto tempo guardar o feed?", "5 minutos", "1 hora"] },
    note: { en: ["Keep the product feed for 5 minutes.", "Keep the product feed for 1 hour."], pt: ["Guarde o feed de produtos por 5 minutos.", "Guarde o feed de produtos por 1 hora."] } },
  { id: 14, who: "CX", cost: 0.22, add: 21, del: 0, en: "Reject coupons below zero", pt: "Recusar cupons negativos" },
  { id: 10, who: "OC", cost: 0.17, add: 96, del: 2, en: "Document the payment flow", pt: "Documentar o fluxo de pagamento" },
  { id: 7, who: "CX", cost: 0.44, add: 87, del: 11, en: "Refund a payment intent", pt: "Estornar um pagamento",
    ask: { en: ["Can support refund a part of the value?", "Yes, a part", "Only the full value"], pt: ["O suporte pode estornar só uma parte?", "Sim, uma parte", "Só o valor total"] },
    note: { en: ["The support can refund a part of the value.", "The support can refund only the full value."], pt: ["O suporte pode estornar uma parte do valor.", "O suporte só estorna o valor total."] } },
];
const OLD = [
  { id: 5, who: "CX", cost: 0.31, en: "Add the 3DS challenge", pt: "Adicionar o desafio 3DS" },
  { id: 4, who: "CC", cost: 0.27, en: "Sign Stripe webhooks", pt: "Assinar webhooks do Stripe" },
  { id: 3, who: "CC", cost: 0.38, en: "Create the intents endpoint", pt: "Criar o endpoint de intents" },
  { id: 2, who: "CX", cost: 0.33, en: "Wrap the Stripe client", pt: "Encapsular o cliente Stripe" },
];
const DONE_ROWS = 7;
const RECEIPT_ROWS = 5;

const demo = $("#demo");
const slots = Object.fromEntries($$("[data-col]", demo).map((el) => [el.dataset.col, el]));
const empty = document.createElement("p");
empty.className = "empty";
let total = 0;
let next = 0;
let cards = [];
const merged = []; // the tasks with a merge, the last one first
const decisions = new Map(); // task → the option that the visitor selected
let approved = 0;

function newCard(task, col, progress = 0) {
  const el = document.createElement("article");
  const card = { task, col, progress, asked: !task.ask, el };
  el.addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (b) answer(card, $$("button", el).indexOf(b));
  });
  cards.push(card);
  return card;
}

/** What the card needs from the human now: "ask", "review" or null. */
function need(card) {
  if (!card.asked && card.progress >= 0.5) return "ask";
  return card.progress >= 1 ? "review" : null;
}

function draw(card) {
  const { task, col, el } = card;
  const title = `<p class="card-title">${task[lang]}</p>`;
  const id = (right) => `<p class="card-id">checkout#${task.id} ${right}</p>`;
  const who = `<b class="who who-${task.who.toLowerCase()}">${task.who}</b>`;
  const kind = need(card);
  el.className = "card";
  if (col === "done") {
    el.classList.add("is-done");
    el.innerHTML = id(`<b>$${task.cost.toFixed(2)}</b>`) + title;
  } else if (col === "you" && kind === "ask") {
    const [question, a, b] = task.ask[lang];
    el.classList.add("is-ask");
    el.innerHTML = id(who) + title + `<p class="card-meta strong">${question}</p>` +
      `<div class="card-actions"><button type="button">${a}</button><button type="button">${b}</button></div>`;
  } else if (col === "you") {
    el.classList.add("is-review");
    el.innerHTML = id(who) + title +
      `<p class="card-meta strong"><span class="add">+${task.add}</span> <span class="del">−${task.del}</span><br>${t().reviewed}</p>` +
      `<div class="card-actions"><button type="button" class="main">${t().approve}</button></div>`;
  } else {
    el.innerHTML = id(who) + title + `<div class="meter"><i style="width:${card.progress * 100}%"></i></div>` +
      `<p class="card-meta">${kind ? t().held : t().working}</p>`;
  }
}

/** Puts each card in its column. */
function place() {
  for (const [col, slot] of Object.entries(slots)) {
    const list = cards.filter((c) => c.col === col).map((c) => c.el);
    if (col === "you" && !list.length) {
      empty.textContent = t().empty;
      list.push(empty);
    }
    if (list.length !== slot.children.length || list.some((el, i) => slot.children[i] !== el)) slot.replaceChildren(...list);
  }
  $("#demo-total").textContent = "$" + total.toFixed(2);
}

/** Runs a change, then moves the cards from their old place to the new place. */
function animate(change) {
  const before = new Map(cards.map((c) => [c.el, c.el.isConnected && c.el.getBoundingClientRect()]));
  change();
  place();
  if (calm.matches) return;
  for (const { el } of cards) {
    const a = before.get(el);
    const b = el.getBoundingClientRect();
    if (!a) {
      el.animate([{ opacity: 0, transform: "translateY(24px)" }, { opacity: 1, transform: "none" }], { duration: 400, easing: "ease-out" });
    } else if (a.x !== b.x || a.y !== b.y) {
      const far = Math.abs(a.x - b.x) > 50;
      const from = `translate(${a.x - b.x}px, ${a.y - b.y}px)`;
      const frames = far
        ? [{ transform: from + " rotate(0)", zIndex: 5 }, { transform: `translate(${(a.x - b.x) / 2}px, ${(a.y - b.y) / 2 - 24}px) rotate(3deg)`, zIndex: 5 }, { transform: "none", zIndex: 5 }]
        : [{ transform: from }, { transform: "none" }];
      el.animate(frames, { duration: far ? 650 : 400, easing: "cubic-bezier(.3,.7,.2,1)" });
    }
  }
}

function say(card, text) {
  $("#demo-live").textContent = `checkout#${card.task.id} ${text}`;
}

function answer(card, option) {
  if (card.col !== "you") return;
  const focused = card.el.contains(document.activeElement);
  animate(() => {
    if (need(card) === "ask") {
      card.asked = true;
      decisions.delete(card.task); // a new answer to the same question goes to the end
      decisions.set(card.task, option);
      renderMemory();
      card.col = "doing";
      say(card, t().back);
    } else {
      card.col = "done";
      total += card.task.cost;
      merged.unshift(card.task);
      approved++;
      renderReceipt();
      cards = [card, ...cards.filter((c) => c !== card)];
      const done = cards.filter((c) => c.col === "done");
      cards = cards.filter((c) => c.col !== "done" || done.indexOf(c) < DONE_ROWS);
      say(card, t().merged);
    }
    draw(card);
  });
  // The button is gone. Keep the keyboard focus in the demo.
  if (focused) {
    slots.you.tabIndex = -1;
    slots.you.focus({ preventScroll: true });
  }
}

/* ---------- What the visitor did in the demo comes back later in the page ---------- */

function renderMemory() {
  if (!decisions.size) return;
  const list = $("#memory-list");
  // The first note is always there. The answers of the visitor replace the example.
  while (list.children.length > 1) list.lastChild.remove();
  for (const [task, option] of decisions) {
    const li = document.createElement("li");
    li.className = "is-new";
    li.textContent = task.note[lang][option];
    list.append(li);
  }
  $("#memory-from").textContent = t().fromYou;
}

function renderReceipt() {
  const rows = merged.slice(0, RECEIPT_ROWS).map((task, i) =>
    `<li${i < approved ? ' class="is-you"' : ""}><span>#${task.id} ${task[lang]}</span><b>$${task.cost.toFixed(2)}</b></li>`);
  if (merged.length > RECEIPT_ROWS) {
    const rest = merged.slice(RECEIPT_ROWS);
    rows.push(`<li><span>+ ${rest.length} ${t().more}</span><b>$${rest.reduce((sum, task) => sum + task.cost, 0).toFixed(2)}</b></li>`);
  }
  $("#receipt-rows").innerHTML = rows.join("");
  $("#receipt-total").textContent = "$" + total.toFixed(2);
  if (approved) $("#receipt-you").textContent = t().approved(approved);
}

function tick() {
  const doing = cards.filter((c) => c.col === "doing");
  for (const card of doing) {
    if (need(card)) continue;
    const stop = card.asked ? 1 : 0.5;
    card.progress = Math.min(stop, card.progress + 0.05 + Math.random() * 0.06);
    if (need(card)) draw(card);
    else $(".meter i", card.el).style.width = card.progress * 100 + "%";
  }
  const ready = doing.find(need);
  if (ready && !cards.some((c) => c.col === "you")) {
    animate(() => {
      ready.col = "you";
      draw(ready);
    });
    say(ready, need(ready) === "ask" ? t().asks : t().ready);
  } else if (doing.length < 2) {
    // The list starts again at its end. A card that is still on the board does not come twice.
    for (let i = 0; i < TASKS.length; i++) {
      const task = TASKS[next++ % TASKS.length];
      if (cards.some((c) => c.task === task)) continue;
      animate(() => draw(newCard(task, "doing")));
      break;
    }
  }
}

/* ---------- Agents, autonomy, install ---------- */

// Name, tokens, cost. Kartaro knows the time of each run.
const AGENTS = [
  ["Claude Code", 1, 1], ["Codex", 1, 0], ["Gemini CLI", 1, 0], ["Copilot CLI", 1, 1], ["Cursor CLI", 0, 0], ["OpenCode", 1, 1],
  ["Junie", 1, 1], ["Pi", 1, 1], ["Command Code", 1, 1], ["Antigravity CLI", 1, 0], [null, 0, 0],
];

function renderAgents() {
  const cell = (on) => on
    ? `<td><svg aria-hidden="true"><use href="#i-check"/></svg><span class="sr">${t().yes}</span></td>`
    : `<td class="no"><span aria-hidden="true">–</span><span class="sr">${t().no}</span></td>`;
  $("#agent-rows").innerHTML = AGENTS.map(([name, tokens, cost]) =>
    `<tr><th scope="row">${name ?? t().custom}</th>${cell(1)}${cell(tokens)}${cell(cost)}</tr>`).join("");
}

// The members of the example team. The second agent is the reserve.
const MEMBERS = [
  { agents: [["CC", "Claude Code"], ["CX", "Codex"]],
    en: ["Backend", "API, database and payments.", "Write the test first. Ask before you add a dependency.", "The idempotency key is the order ID.", "The webhook tests need the Stripe CLI."],
    pt: ["Backend", "API, banco de dados e pagamentos.", "Escreva o teste primeiro. Pergunte antes de adicionar uma dependência.", "A chave de idempotência é o ID do pedido.", "Os testes de webhook precisam da CLI do Stripe."] },
  { agents: [["CX", "Codex"], ["CC", "Claude Code"]],
    en: ["Frontend", "Screens, forms and styles.", "Use the components that exist. Check each screen at 390 px.", "The buttons of the checkout are in ui/actions.", "The human prefers short error messages."],
    pt: ["Frontend", "Telas, formulários e estilos.", "Use os componentes que já existem. Confira cada tela em 390 px.", "Os botões do checkout ficam em ui/actions.", "O humano prefere mensagens de erro curtas."] },
  { agents: [["GE", "Gemini CLI"], ["CC", "Claude Code"]],
    en: ["Security", "Reviews of login and payments.", "Read the diff as an attacker. Give a line for each problem.", "The logs must not have the card number.", "Each webhook must have a valid signature."],
    pt: ["Segurança", "Revisões de login e pagamentos.", "Leia o diff como um invasor. Aponte a linha de cada problema.", "Os logs não podem ter o número do cartão.", "Todo webhook precisa de uma assinatura válida."] },
];
let atLimit = false;

function renderTeam() {
  const { agents, [lang]: [name, when, guide, ...notes] } = MEMBERS[$("[name=member]:checked").value];
  const [who, agentName] = agents[atLimit ? 1 : 0];
  const first = agents[0][1];
  $("#member-name").textContent = name;
  $("#member-who").className = "who who-" + who.toLowerCase();
  $("#member-who").textContent = who;
  $("#member-agent").textContent = agentName;
  $("#member-when").textContent = when;
  $("#member-guide").textContent = guide;
  $("#member-notes").replaceChildren(...notes.map((note) => Object.assign(document.createElement("li"), { textContent: note })));
  $("#member-note").textContent = atLimit ? t().reserve(first) : "";
  $("#member-limit").textContent = t().limit(first);
  $("#member-limit").setAttribute("aria-pressed", atLimit);
}

// The steps that the human does.
const YOURS = { off: ["start", "review", "merge"], assisted: ["merge"], auto: [] };

function renderMode() {
  const mode = $("[name=mode]:checked").value;
  for (const f of $$(".fader")) {
    const you = YOURS[mode].includes(f.dataset.step);
    f.classList.toggle("you", you);
    $(".sr", f).textContent = ": " + (you ? t().you : t().agents);
  }
  $("#mode-text").textContent = t().modes[mode];
}

const AFTER = [["#", "connect"], ["kartaro connect"], [""], ["#", "project"], ["cd ~/code/checkout"], ["kartaro project add checkout"], [""], ["#", "open"], ["kartaro"]];
const SETUP = {
  mac: ["brew install --cask toninho09/tap/kartaro"],
  linux: ["curl -fsSL https://api.github.com/repos/toninho09/kartaro/releases/latest \\", "  | grep -o 'https://.*linux-gnu.tar.gz\"' | tr -d '\"' \\", "  | xargs curl -fL | tar -xz", "mkdir -p ~/.local/bin", "mv kartaro-*-linux-gnu/kartaro ~/.local/bin/"],
  windows: [["#", "download"], ["# https://github.com/toninho09/kartaro/releases"]],
  source: ["git clone https://github.com/toninho09/kartaro", "cd kartaro", "cargo install --path crates/cli"],
};
const agent = navigator.userAgent;
let os = /Windows/.test(agent) ? "windows" : /Linux/.test(agent) && !/Android/.test(agent) ? "linux" : "mac";

function renderSetup() {
  const install = os === "windows" ? SETUP.windows : [["#", "install"], ...SETUP[os].map((l) => [l])];
  const lines = [...install, [""], ...AFTER];
  $("#code").innerHTML = lines.map(([a, key]) => (key ? `<span class="c"># ${t().c[key]}</span>` : a)).join("\n");
  $("#setup-note").textContent = t().os[os];
  $("#setup-code").setAttribute("aria-labelledby", $(`[data-os=${os}]`).id);
  for (const b of $$("[data-os]")) {
    b.setAttribute("aria-selected", b.dataset.os === os);
    b.tabIndex = b.dataset.os === os ? 0 : -1;
  }
}

for (const r of $$("[name=mode]")) r.addEventListener("change", renderMode);
for (const r of $$("[name=member]")) r.addEventListener("change", () => { atLimit = false; renderTeam(); });
$("#member-limit").addEventListener("click", () => { atLimit = !atLimit; renderTeam(); });
for (const b of $$("[data-lang]")) b.addEventListener("click", () => setLang(b.dataset.lang, true));
for (const b of $$("[data-os]")) b.addEventListener("click", () => { os = b.dataset.os; renderSetup(); });
$(".tabs").addEventListener("keydown", (e) => {
  const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
  if (!step) return;
  const tabs = $$("[data-os]");
  const tab = tabs[(tabs.findIndex((b) => b.dataset.os === os) + step + tabs.length) % tabs.length];
  tab.click();
  tab.focus();
});

async function copySetup() {
  const button = $("#copy");
  try {
    await navigator.clipboard.writeText($("#code").textContent);
    button.textContent = t().copied;
    setTimeout(() => (button.textContent = t().copy), 1800);
  } catch {
    // The browser gives no access to the clipboard. Select the text for a manual copy.
    getSelection().selectAllChildren($("#code"));
  }
}
$("#copy").addEventListener("click", copySetup);

/* ---------- The real board: dark and light ---------- */

const range = $("#compare-range");
const slide = () => $("#compare").style.setProperty("--x", range.value + "%");
range.addEventListener("input", slide);
slide(); // the browser can keep the value after a reload

/* ---------- The screenshots open large ---------- */

const viewer = $("#viewer");
for (const img of $$(".leg img, .calendar img")) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "zoom";
  button.setAttribute("aria-haspopup", "dialog");
  img.replaceWith(button);
  button.append(img);
  button.insertAdjacentHTML("beforeend", '<svg aria-hidden="true"><use href="#i-zoom"/></svg>');
  button.addEventListener("click", async () => {
    const large = $("#viewer-img");
    large.src = img.src;
    large.alt = img.alt;
    viewer.showModal();
    // On a small screen, start at the same part that the page shows. The size comes with the image.
    await large.decode().catch(() => {});
    const box = $("#viewer-scroll");
    const focus = parseFloat(img.style.getPropertyValue("--focus")) / 100;
    box.scrollLeft = (box.scrollWidth - box.clientWidth) * focus;
    box.focus();
  });
}
$("#viewer-close").addEventListener("click", () => viewer.close());
viewer.addEventListener("click", (e) => { if (e.target !== $("#viewer-img")) viewer.close(); });

/* ---------- Command palette ---------- */

const REPO = "https://github.com/toninho09/kartaro";
const go = (id) => () => { location.hash = id; };
const open = (url) => () => { location.href = url; };
const COMMANDS = {
  board: go("board"), card: go("card"), git: go("git"), limits: go("limits"), mcp: go("mcp"), team: go("team"), sandbox: go("sandbox"), agents: go("agents"),
  price: go("price"), faq: go("faq"), install: go("install"),
  copy: () => { location.hash = "install"; copySetup(); },
  lang: () => setLang(lang === "pt" ? "en" : "pt", true),
  guide: open(REPO + "/blob/main/docs/guide.md"), github: open(REPO), releases: open(REPO + "/releases"),
};
const palette = $("#palette");
const field = $("#palette-input");
const plain = (text) => text.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
let found = [];
let at = 0;

function renderPalette() {
  const words = plain(field.value).split(/\s+/).filter(Boolean);
  found = Object.keys(COMMANDS).filter((key) => words.every((w) => plain(t().pal[key]).includes(w)));
  at = Math.max(0, Math.min(at, found.length - 1));
  $("#palette-list").innerHTML = found.map((key, i) =>
    `<li role="option" id="cmd-${key}" data-cmd="${key}" aria-selected="${i === at}">${t().pal[key]}</li>`).join("");
  $("#palette-none").hidden = found.length > 0;
  if (found.length) field.setAttribute("aria-activedescendant", "cmd-" + found[at]);
  else field.removeAttribute("aria-activedescendant");
  $("[aria-selected=true]", $("#palette-list"))?.scrollIntoView({ block: "nearest" });
}

function openPalette() {
  if (palette.open) return palette.close();
  if (viewer.open) viewer.close();
  field.value = "";
  at = 0;
  palette.showModal();
  renderPalette();
}

function run(key) {
  palette.close();
  COMMANDS[key]();
}

if (/Mac/.test(agent)) $("#find-key").textContent = "⌘K";
$("#find").addEventListener("click", openPalette);
addEventListener("keydown", (e) => {
  if (e.key.toLowerCase() !== "k" || !(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey) return;
  e.preventDefault();
  openPalette();
});
field.addEventListener("input", () => { at = 0; renderPalette(); });
field.addEventListener("keydown", (e) => {
  const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
  if (step && found.length) {
    e.preventDefault();
    at = (at + step + found.length) % found.length;
    renderPalette();
  } else if (e.key === "Enter" && found.length && !e.isComposing) {
    e.preventDefault();
    run(found[at]);
  }
});
$("#palette-list").addEventListener("click", (e) => {
  const item = e.target.closest("[data-cmd]");
  if (item) run(item.dataset.cmd);
});
palette.addEventListener("click", (e) => { if (e.target === palette) palette.close(); });

/* ---------- The trip of the card ---------- */

function stage(name) {
  for (const s of $$(".lane-state")) s.classList.toggle("on", s.dataset.stage === name);
}
const legs = new IntersectionObserver((entries) => {
  for (const e of entries) if (e.isIntersecting) stage(e.target.dataset.leg);
}, { rootMargin: "-35% 0px -64% 0px" });
for (const leg of $$("[data-leg]")) legs.observe(leg);

/* ---------- Start ---------- */

for (const task of OLD) {
  newCard(task, "done");
  merged.push(task);
  total += task.cost;
}
newCard(TASKS[0], "you", 0.5);
newCard(TASKS[1], "doing", 0.7);
newCard(TASKS[2], "doing", 0.15);
next = 3;

let wanted = new URLSearchParams(location.search).get("lang");
// The demo shows the real board; the answers of the visitor come back as notes of the memory.
try { wanted ??= localStorage.getItem("lang"); } catch {}
wanted ??= "en"; // the language of the browser does not change the page
setLang(wanted.toLowerCase().startsWith("pt") ? "pt" : "en");

// On a small screen the three columns do not fit. Show the column of the visitor first.
demo.scrollLeft = (demo.scrollWidth - demo.clientWidth) / 2;

let timer = 0;
new IntersectionObserver(([e]) => {
  clearInterval(timer);
  if (e.isIntersecting) timer = setInterval(tick, 900);
}).observe(demo);
