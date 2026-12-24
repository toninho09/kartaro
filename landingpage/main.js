const $ = (s, root = document) => root.querySelector(s);
const $$ = (s, root = document) => [...root.querySelectorAll(s)];
const calm = matchMedia("(prefers-reduced-motion: reduce)");

/* ---------- Language ---------- */

let lang = "en";
const t = () => TEXT[lang];
const ATTRS = { i18n: null, i18nAlt: "alt", i18nAria: "aria-label" };
const english = new Map(); // element → the English text of index.html
const englishTitle = document.title;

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
  if (save) try { localStorage.setItem("lang", next); } catch {}
  for (const card of cards) draw(card);
  place();
  renderAgents();
  renderMode();
  renderSetup();
}

/* ---------- Hero: the board ---------- */

const TASKS = [
  { id: 15, who: "CC", cost: 0.41, add: 64, del: 12, en: "Use HTTP/2 for the GraphQL gateway", pt: "Usar HTTP/2 no gateway GraphQL",
    ask: { en: ["Keep HTTP/1.1 as a fallback?", "Keep it", "Drop it"], pt: ["Manter HTTP/1.1 como alternativa?", "Manter", "Remover"] } },
  { id: 6, who: "CC", cost: 0.58, add: 118, del: 4, en: "Test the payment intents endpoint", pt: "Testar o endpoint de pagamentos" },
  { id: 9, who: "CX", cost: 0.36, add: 73, del: 9, en: "Show the payment status", pt: "Mostrar o status do pagamento",
    ask: { en: ["What do we show when a payment fails?", "A retry button", "A support link"], pt: ["O que mostrar quando o pagamento falha?", "Botão de tentar de novo", "Link para o suporte"] } },
  { id: 13, who: "CC", cost: 0.29, add: 22, del: 3, en: "Fix the race in the cart merge", pt: "Corrigir a corrida no carrinho" },
  { id: 16, who: "GE", cost: 0.19, add: 41, del: 6, en: "Cache the product feed in Redis", pt: "Pôr o feed de produtos no Redis",
    ask: { en: ["How long do we keep the feed?", "5 minutes", "1 hour"], pt: ["Por quanto tempo guardar o feed?", "5 minutos", "1 hora"] } },
  { id: 14, who: "CX", cost: 0.22, add: 21, del: 0, en: "Reject coupons below zero", pt: "Recusar cupons negativos" },
  { id: 10, who: "OC", cost: 0.17, add: 96, del: 2, en: "Document the payment flow", pt: "Documentar o fluxo de pagamento" },
  { id: 7, who: "CX", cost: 0.44, add: 87, del: 11, en: "Refund a payment intent", pt: "Estornar um pagamento",
    ask: { en: ["Can support refund a part of the value?", "Yes, a part", "Only the full value"], pt: ["O suporte pode estornar só uma parte?", "Sim, uma parte", "Só o valor total"] } },
];
const OLD = [
  { id: 5, who: "CX", cost: 0.31, en: "Add the 3DS challenge", pt: "Adicionar o desafio 3DS" },
  { id: 4, who: "CC", cost: 0.27, en: "Sign Stripe webhooks", pt: "Assinar webhooks do Stripe" },
  { id: 3, who: "CC", cost: 0.38, en: "Create the intents endpoint", pt: "Criar o endpoint de intents" },
  { id: 2, who: "CX", cost: 0.33, en: "Wrap the Stripe client", pt: "Encapsular o cliente Stripe" },
];
const DONE_ROWS = 7;

const demo = $("#demo");
const slots = Object.fromEntries($$("[data-col]", demo).map((el) => [el.dataset.col, el]));
const empty = document.createElement("p");
empty.className = "empty";
let total = 0;
let next = 0;
let cards = [];

function newCard(task, col, progress = 0) {
  const el = document.createElement("article");
  const card = { task, col, progress, asked: !task.ask, el };
  el.addEventListener("click", (e) => {
    const b = e.target.closest("button");
    if (b) answer(card);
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

function answer(card) {
  if (card.col !== "you") return;
  const focused = card.el.contains(document.activeElement);
  animate(() => {
    if (need(card) === "ask") {
      card.asked = true;
      card.col = "doing";
      say(card, t().back);
    } else {
      card.col = "done";
      total += card.task.cost;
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
  mac: ["brew install toninho09/tap/kartaro"],
  linux: ["tar -xzf kartaro-*-linux-gnu.tar.gz", "mkdir -p ~/.local/bin", "mv kartaro-*-linux-gnu/kartaro ~/.local/bin/"],
  source: ["git clone https://github.com/toninho09/kartaro", "cd kartaro", "cargo install --path crates/cli"],
};
let os = /Linux/.test(navigator.userAgent) && !/Android/.test(navigator.userAgent) ? "linux" : "mac";

function renderSetup() {
  const lines = [["#", "install"], ...SETUP[os].map((l) => [l]), [""], ...AFTER];
  $("#code").innerHTML = lines.map(([a, key]) => (key ? `<span class="c"># ${t().c[key]}</span>` : a)).join("\n");
  $("#setup-note").textContent = t().os[os];
  $("#setup-code").setAttribute("aria-labelledby", $(`[data-os=${os}]`).id);
  for (const b of $$("[data-os]")) {
    b.setAttribute("aria-selected", b.dataset.os === os);
    b.tabIndex = b.dataset.os === os ? 0 : -1;
  }
}

for (const r of $$("[name=mode]")) r.addEventListener("change", renderMode);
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

$("#copy").addEventListener("click", async (e) => {
  const button = e.currentTarget;
  try {
    await navigator.clipboard.writeText($("#code").textContent);
    button.textContent = t().copied;
    setTimeout(() => (button.textContent = t().copy), 1800);
  } catch {
    // The browser gives no access to the clipboard. Select the text for a manual copy.
    getSelection().selectAllChildren($("#code"));
  }
});

/* ---------- The trip of the card ---------- */

function stage(name) {
  for (const s of $$(".lane-state")) s.classList.toggle("on", s.dataset.stage === name);
}
stage("plan");
const legs = new IntersectionObserver((entries) => {
  for (const e of entries) if (e.isIntersecting) stage(e.target.dataset.leg);
}, { rootMargin: "-35% 0px -64% 0px" });
for (const leg of $$("[data-leg]")) legs.observe(leg);

/* ---------- Start ---------- */

for (const task of OLD) {
  newCard(task, "done");
  total += task.cost;
}
newCard(TASKS[0], "you", 0.5);
newCard(TASKS[1], "doing", 0.7);
newCard(TASKS[2], "doing", 0.15);
next = 3;

let saved = null;
try { saved = localStorage.getItem("lang"); } catch {}
setLang(saved ?? (navigator.language.startsWith("pt") ? "pt" : "en"));

let timer = 0;
new IntersectionObserver(([e]) => {
  clearInterval(timer);
  if (e.isIntersecting) timer = setInterval(tick, 900);
}).observe(demo);
