#!/usr/bin/env python3
"""Puts a team of agents at work in the board of the documentation.

Usage: docs-team-seed.py <KARTARO_HOME> <repo>

The script writes directly in `kartaro.db`, after `docs-shots.sh` made the database with the
binary. It adds the project `checkout` with cards in each column, runs of the workflow, plans,
schedules, memory and 30 days of conversations with tokens and cost. The time of many rows is
in the past, so the Costs page and the Agents view show a real history.
"""

import json
import random
import sqlite3
import subprocess
import sys
import time
from datetime import datetime, timedelta
from pathlib import Path

HOME = Path(sys.argv[1])
REPO = Path(sys.argv[2])
NOW = int(time.time())
random.seed(7)
conn = sqlite3.connect(HOME / "kartaro.db")
cur = conn.cursor()


def ago(minutes=0, hours=0, days=0):
    return NOW - int(minutes * 60 + hours * 3600 + days * 86400)


def git(*args):
    return subprocess.run(["git", "-C", str(REPO), *args], check=True, capture_output=True, text=True).stdout


def project_id(key):
    return cur.execute("SELECT id FROM projects WHERE key = ?", (key,)).fetchone()[0]


def choice(agent, model="", effort="high"):
    return {"agent": agent, "model": model, "effort": effort, "profile": ""}


# The project is the first one, so the screenshot targets that take "the first project" use it.
cur.execute("UPDATE projects SET position = position + 1")
cur.execute(
    "INSERT INTO projects (key, name, position, agents_can_finish, next_number, workflow, icon, color) \
     VALUES ('checkout', 'Checkout', 0, 0, 40, '{}', 'credit-card', 'green')"
)
P = project_id("checkout")
cur.execute("INSERT INTO project_checks (project_id, position, command, timeout_s) VALUES (?, 0, 'cargo test', 300)", (P,))
remote = git("remote", "get-url", "origin").strip()
cur.execute("INSERT INTO project_repos (project_id, remote, path) VALUES (?, ?, ?)", (P, remote, str(REPO)))

# The workflow: three rules, worktrees, budgets and two routes.
workflow = {
    "work": {"enabled": True, **choice("claude", "sonnet"), "headless": True, "prompt": ""},
    "changes": {"enabled": True, **choice("claude", "sonnet"), "headless": True, "prompt": ""},
    "review": {"enabled": True, **choice("codex", "gpt-5"), "headless": True, "prompt": ""},
    "concurrency": "worktree",
    "max_parallel": 3,
    "max_runs": 5,
    "review_rounds": 2,
    "card_cost_cents": 500,
    "card_tokens": 2000000,
    "day_cost_cents": 2500,
    "day_tokens": 10000000,
    "max_minutes": 30,
    "review_since": ago(days=3),
    "base_branch": "main",
    "routes": [
        {"tag": "frontend", "priority": None, "choice": choice("codex", "gpt-5", "medium")},
        {"tag": "", "priority": 0, "choice": choice("claude", "opus")},
    ],
}
cur.execute("UPDATE projects SET workflow = ? WHERE id = ?", (json.dumps(workflow), P))

# The plans. A card of a draft has the fields of `PlanItem`. `waits_on` has positions from 1.


def item(title, waits=(), tags=(), priority=None, steps=(), description="", **extra):
    return {"title": title, "description": description, "tags": list(tags), "priority": priority, "steps": list(steps), "waits_on": list(waits), **extra}


PLAN_A_GOAL = "Add Stripe payment intents to the checkout"
PLAN_A_ITEMS = [
    item("Add the PaymentIntent table and migration", tags=["payments"], steps=["Write the migration", "Add the model", "Update the schema test"], description="The table `payment_intents` has the order, the Stripe ID, the amount, the currency and the status."),
    item("Wrap the Stripe client with retries and idempotency keys", tags=["payments"], description="Retry a network error two times. The idempotency key is the order ID."),
    item("Create `POST /v1/checkout/intents`", [1, 2], ["payments", "api"], priority=1, steps=["Validate the request", "Call Stripe", "Store the intent", "Return the client secret"]),
    item("Sign and verify Stripe webhooks", [2], ["payments", "security"], priority=1, steps=["Verify the signature", "Handle `payment_intent.succeeded`", "Replay old events in tests"]),
    item("Add the 3DS challenge flow to the web client", [3], ["frontend", "payments"], steps=["Add the challenge modal", "Handle the redirect back", "Test on Safari"]),
    item("Write the integration tests of the intents endpoint", [3, 4], ["payments", "tests"], steps=["Test the happy path", "Test a declined card", "Test a duplicate idempotency key", "Test an expired webhook signature"]),
    item("Refund a payment intent", [3], ["payments"], description="`POST /v1/checkout/intents/{id}/refund` calls Stripe and stores the refund."),
    item("Cancel expired intents with a nightly job", [3], ["payments", "infra"]),
    item("Show the payment status on the order page", [5], ["frontend"], steps=["Poll the intent", "Show the 3DS challenge", "Show the failure with a retry"],
         description="The order page polls the intent each 2 seconds while the status is `processing`.\n\nWhen Stripe asks for 3DS, the page shows the challenge modal of `usePaymentIntent`."),
    item("Document the payment flow", [3, 4], ["docs"], description="Write the page in `docs/payments.md`:\n\n- the sequence of a payment,\n- the webhook events that we use,\n- how to test with the Stripe test cards."),
    item("Load test the checkout with 500 concurrent intents", [6, 7], ["infra"], priority=2),
    item("Roll out behind the `payments_v2` flag", [10, 11], ["payments"], priority=2),
]
PLAN_A_SUMMARY = (
    "- Use Stripe PaymentIntents. We do not use Checkout Sessions, because the web client owns the form.\n"
    "- The idempotency key is the order ID.\n"
    "- Webhooks are the only source of the final status. The client polls only to show progress."
)

PLAN_B_GOAL = "Move the session store to Postgres row-level security"
# The draft before the last one: the agent added the runbook and changed the first and the sixth card.
def previous_of(it):
    old = {k: v for k, v in it.items() if k != "was"}
    if it["title"].startswith("Add `tenant_id`"):
        old["description"] = "Add the column `tenant_id` to `sessions`. It is not nullable."
    if it["title"].startswith("Update the Terraform"):
        old["title"] = "Update the Terraform of the RDS instance"
        old["description"] = "RLS needs `ALTER ROLE ... SET app.tenant_id`."
    return old


PLAN_B_ITEMS = [
    item("Add `tenant_id` to the `sessions` table", description="Backfill `tenant_id` from the owners of the tokens. The column is nullable in this release.", was=1),
    item("Write the RLS policies for `sessions` and `tokens`", [1], tags=["auth"], description="One policy per table: `tenant_id = current_setting('app.tenant_id')::uuid`.", was=2),
    item("Replace the Redis session middleware", [2], tags=["auth"], description="The middleware reads the session from Postgres with the RLS policy of the tenant.", was=3),
    item("Migrate the 1.2M active sessions with a backfill job", [1], description="The job reads Redis in batches of 10 000 and writes Postgres. It runs in the background for two days.", was=4),
    item("Add the `sessions_rls` flag and a rollback path", [3], description="The flag selects the store at the start. The rollback sets the flag to `redis` and restarts.", was=5),
    item("Update the Terraform of the RDS instance and the PgBouncer pool", description="RLS needs `ALTER ROLE ... SET app.tenant_id`. PgBouncer keeps the setting in transaction mode.", was=6),
    item("Delete the Redis cluster", [3, 5], description="Only after one week with the flag on.", was=7),
    item("Load test the login endpoint", [3, 5], tags=["tests"], description="500 logins a second for 10 minutes, with 50 000 tenants.", was=8),
    item("Write the runbook for the migration", [3, 5], tags=["docs"], description="The steps of the migration night, with the rollback."),
]
# The numbers of the cards: the comments of the reviewer use them.
for n, it in enumerate(PLAN_B_ITEMS, 1):
    it["id"] = n
PLAN_B_PREVIOUS = [previous_of(it) for it in PLAN_B_ITEMS[:8]]
PLAN_B_HUMAN_CARD = item("Tell the support team about the change", tags=["docs"], priority=1, description="A short page in the support guide: what changes for the user, and what to do when a session ends.")
PLAN_B_EDITS = {
    "revision": 2,
    "items": [
        {**it, "origin": i + 1, "skip": i == 6, "comment": "Keep the job idempotent. It can run two times." if i == 3 else ""}
        for i, it in enumerate(PLAN_B_ITEMS)
    ] + [{**PLAN_B_HUMAN_CARD, "origin": None, "skip": False, "comment": ""}],
    "notes": "One release for the migration and the flag. The support team needs the guide before the load test.",
    "summary": "",
}

PLAN_C_GOAL = "Rate limiting for the public API"
PLAN_C_ITEMS = [
    item("Add a token bucket to the API gateway"),
    item("Return `429` with `Retry-After`", [1]),
    item("Add the `X-RateLimit-*` headers", [1]),
    item("Document the limits in the API reference", [2, 3], tags=["docs"]),
]
PLAN_D_GOAL = "Add a wishlist to the web app"
PLAN_D_ITEMS = [
    item("Add the `wishlists` table", tags=["web"]),
    item("Add the heart button on the product page", [1], tags=["frontend"]),
    item("Show the wishlist in the account menu", [1], tags=["frontend"]),
    item("Send an email when a product of the wishlist is on sale", [1], tags=["email"]),
    item("Add the wishlist to the mobile app", [2, 3], tags=["mobile"]),
    item("Write the tests of the wishlist API", [1], tags=["tests"]),
    item("Document the wishlist", [4], tags=["docs"]),
]
PLAN_E_GOAL = "Add GraphQL subscriptions to the API"
PLAN_E_ITEMS = [
    item("Add the `graphql-ws` transport to the API", tags=["api"]),
    item("Publish the events of the carts on Redis", [1]),
    item("Add the `cartUpdated` subscription", [1, 2]),
    item("Limit the subscriptions per API key", [1], tags=["api"]),
    item("Write the tests of the subscriptions", [3], tags=["tests"]),
]


def change_card(title, waits=(), tags=(), priority=None, steps=(), description=""):
    # A card of a proposal. A wait is a card reference or an int: the position of a new card, from 1.
    return {"title": title, "description": description, "steps": list(steps), "tags": list(tags),
            "priority": priority, "waits_on": [{"card": w} if isinstance(w, str) else {"new": w} for w in waits],
            "member": None, "reviewers": None}


def insert_plan(project, goal, items, agent, state, created, updated, *, summary="", revision=1, edits=None, previous=()):
    cur.execute(
        "INSERT INTO plans (project_id, goal, agent, state, items, revision, created_at, updated_at, summary, edits, previous, model, effort) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        (project, goal, agent, state, json.dumps(items), revision, created, updated, summary,
         json.dumps(edits) if edits else "", json.dumps(list(previous)), "sonnet" if agent == "claude" else "glm-5.4" if agent == "pi" else "gpt-5", "high"),
    )
    return cur.lastrowid


PLAN_A = insert_plan(P, PLAN_A_GOAL, PLAN_A_ITEMS, "claude", "approved", ago(days=2, hours=3), ago(days=2, hours=3), summary=PLAN_A_SUMMARY, revision=2)
PLAN_B = insert_plan(P, PLAN_B_GOAL, PLAN_B_ITEMS, "codex", "ready", ago(hours=5), ago(hours=4, minutes=50), revision=2, edits=PLAN_B_EDITS, previous=PLAN_B_PREVIOUS)
PLAN_C = insert_plan(P, PLAN_C_GOAL, PLAN_C_ITEMS, "claude", "approved", ago(days=12), ago(days=12), summary="- The limit is per API key, not per IP.\n- Free keys: 60 requests a minute. Paid keys: 600.")
# An agent reviewed the draft of plan B and asks for changes.
PLAN_B_POINTS = [
    {"card": 1, "comment": "The backfill needs an index on `tokens.owner_id`. Without it, the job reads the full table."},
    {"card": 4, "comment": "Tell what the job does with a session that ends during the backfill."},
]
cur.execute("INSERT INTO draft_reviews (plan_id, revision, round, manual, reviewer, state, verdict, comment, points) \
             VALUES (?, 2, 1, 0, ?, 'done', 'changes', ?, ?)",
            (PLAN_B, json.dumps({"project": [0], "members": []}),
             "The order of the cards is right. Two cards do not have all that an agent needs.", json.dumps(PLAN_B_POINTS)))
# The plan with the change proposal. Its ID is before the ID of plan D: `plan-change` opens the first proposal and
# `plan-change-error` the last one.
PLAN_F_ITEMS = [
    item("Show the tip button", tags=["payments"]),
    item("Charge the tip with the intent", [1], ["payments"]),
    item("Show the tips in the monthly report", [2], ["payments"]),
]
PLAN_F = insert_plan(P, "Add tips to the checkout page", PLAN_F_ITEMS, "claude", "approved", ago(days=1), ago(hours=2),
                     summary="- The tip joins the intent total.")
PLAN_D = insert_plan(project_id("web"), PLAN_D_GOAL, PLAN_D_ITEMS, "pi", "approved", ago(days=5), ago(days=5))
PLAN_E = insert_plan(project_id("api"), PLAN_E_GOAL, PLAN_E_ITEMS, "pi", "ready", ago(hours=1, minutes=20), ago(hours=1, minutes=10), summary="- Subscriptions use the `graphql-transport-ws` protocol only.\n- A subscription ends after 1 hour. The client connects again.")

# The target branch of the draft and of the approved plan (P-d20261230).
git("branch", "feat/checkout-v2", "main")
cur.execute("UPDATE plans SET target_branch = 'feat/checkout-v2' WHERE id IN (?, ?)", (PLAN_A, PLAN_B))
# A budget with some use on the progress page.
cur.execute("UPDATE plans SET cost_limit_cents = 1500, token_limit = 3000000 WHERE id = ?", (PLAN_A,))

# The cards. `number` is the number on the board.
T = {}


def card(project, number, title, status, *, owner=None, created_by="human", priority=None, tags=(), steps=(), description="",
         plan=None, status_at=None, created=None, updated=None, human_only=False, deps=(), lease=None, seen=True):
    created = created or ago(days=2, hours=3)
    updated = updated or (status_at or created)
    cur.execute(
        "INSERT INTO tasks (project_id, number, title, description, status, position, priority, human_only, owner, created_by, \
         created_at, updated_at, status_at, steps, lease_at, seen_at, plan_id, plan_item) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        (project, number, title, description, status, float(number), priority, int(human_only), owner, created_by, created, updated,
         status_at or created, json.dumps([{"text": s, "done": d} for s, d in steps]), lease, updated if seen else None,
         plan[0] if plan else None, plan[1] if plan else None),
    )
    tid = cur.lastrowid
    for tag in tags:
        cur.execute("INSERT INTO task_tags (task_id, tag) VALUES (?, ?)", (tid, tag))
    for d in deps:
        cur.execute("INSERT INTO task_deps (task_id, waits_on_id) VALUES (?, ?)", (tid, T[d]))
    return tid


# Plan A: the cards of the stages. The first five are done, two are in progress.
for n, (status, owner, when) in {1: ("done", "claude-code", ago(days=1, hours=22)), 2: ("done", "codex", ago(days=1, hours=20)),
                                 3: ("done", "claude-code", ago(days=1, hours=14)), 4: ("done", "claude-code", ago(days=1, hours=9)),
                                 5: ("done", "codex", ago(hours=7))}.items():
    it = PLAN_A_ITEMS[n - 1]
    T[n] = card(P, n, it["title"], status, owner=owner, priority=it["priority"], tags=it["tags"], plan=(PLAN_A, n), status_at=when,
                steps=[(s, True) for s in it["steps"]])
T[6] = card(P, 6, PLAN_A_ITEMS[5]["title"], "doing", owner="claude-code", tags=["payments", "tests"], plan=(PLAN_A, 6),
            steps=[("Test the happy path", True), ("Test a declined card", True), ("Test a duplicate idempotency key", False), ("Test an expired webhook signature", False)],
            description=PLAN_A_ITEMS[5]["description"], status_at=ago(minutes=14), updated=ago(minutes=2), seen=False, lease=ago(minutes=1))
T[7] = card(P, 7, PLAN_A_ITEMS[6]["title"], "todo", owner="codex", tags=["payments"], plan=(PLAN_A, 7), description=PLAN_A_ITEMS[6]["description"], status_at=ago(hours=14))
T[8] = card(P, 8, PLAN_A_ITEMS[7]["title"], "todo", owner="claude-code", tags=["payments", "infra"], plan=(PLAN_A, 8), status_at=ago(hours=14))
T[9] = card(P, 9, PLAN_A_ITEMS[8]["title"], "doing", owner="codex", tags=["frontend"], plan=(PLAN_A, 9),
            steps=[("Poll the intent", True), ("Show the 3DS challenge", True), ("Show the failure with a retry", False)],
            description=PLAN_A_ITEMS[8]["description"], status_at=ago(minutes=6), updated=ago(minutes=1), seen=False, lease=ago(minutes=1))
T[10] = card(P, 10, PLAN_A_ITEMS[9]["title"], "todo", owner="codex", tags=["docs"], plan=(PLAN_A, 10), description=PLAN_A_ITEMS[9]["description"], status_at=ago(hours=14))
T[11] = card(P, 11, PLAN_A_ITEMS[10]["title"], "backlog", priority=2, tags=["infra"], plan=(PLAN_A, 11))
T[12] = card(P, 12, PLAN_A_ITEMS[11]["title"], "backlog", priority=2, tags=["payments"], plan=(PLAN_A, 12))
for n, deps in {3: [1, 2], 4: [2], 5: [3], 6: [3, 4], 7: [3], 8: [3], 9: [5], 10: [3, 4], 11: [6, 7], 12: [10, 11]}.items():
    for d in deps:
        cur.execute("INSERT INTO task_deps (task_id, waits_on_id) VALUES (?, ?)", (T[n], T[d]))

def history(n, *moves):
    """The status changes of the card `n` from `todo`: each move is (status, time)."""
    old = "todo"
    for status, at in moves:
        cur.execute("INSERT INTO task_changes (task_id, field, old_value, new_value, actor_kind, actor_name, created_at) \
                     VALUES (?, 'status', ?, ?, 'agent', 'claude-code', ?)", (T[n], old, status, at))
        old = status


# The phases of plan A, for the chart "Timeline". The last move of a card is its `status_at`.
# Card 4 was done and then reopened. Cards 10 to 12 did not start.
history(1, ("doing", ago(days=2, hours=2)), ("review", ago(days=1, hours=23)), ("done", ago(days=1, hours=22)))
history(2, ("doing", ago(days=2, hours=2)), ("review", ago(days=1, hours=21)), ("done", ago(days=1, hours=20)))
history(3, ("doing", ago(days=1, hours=20)), ("awaiting_human", ago(days=1, hours=18)), ("doing", ago(days=1, hours=16)),
        ("review", ago(days=1, hours=15)), ("done", ago(days=1, hours=14)))
history(4, ("doing", ago(days=1, hours=19)), ("review", ago(days=1, hours=16)), ("done", ago(days=1, hours=15)),
        ("doing", ago(days=1, hours=12)), ("review", ago(days=1, hours=10)), ("done", ago(days=1, hours=9)))
history(5, ("doing", ago(hours=13)), ("review", ago(hours=9)), ("done", ago(hours=7)))
history(6, ("doing", ago(hours=8)), ("review", ago(hours=6)), ("doing", ago(minutes=14)))
history(9, ("doing", ago(minutes=6)))

# Plan C: finished 12 days ago. Plan D: in progress in the project "web".
for i, it in enumerate(PLAN_C_ITEMS, 1):
    T[25 + i] = card(P, 25 + i, it["title"], "done", owner="claude-code" if i % 2 else "codex", tags=it["tags"], plan=(PLAN_C, i), created=ago(days=12), status_at=ago(days=11, hours=20 - i * 2))
    history(25 + i, ("doing", ago(days=11, hours=26 - i * 2)), ("review", ago(days=11, hours=22 - i * 2)), ("done", ago(days=11, hours=20 - i * 2)))

# An archived plan, for the chart of all the plans. Its second card was dropped with no `done`.
ARCHIVED_ITEMS = [item("Add the coupon table"), item("Import the coupons of the old shop")]
ARCHIVED = insert_plan(P, "Move the coupons out of the old shop", ARCHIVED_ITEMS, "codex", "approved", ago(days=7), ago(days=7))
cur.execute("UPDATE plans SET archived_at = ? WHERE id = ?", (ago(days=4), ARCHIVED))
for i, it in enumerate(ARCHIVED_ITEMS, 1):
    T[30 + i] = card(P, 30 + i, it["title"], "archived", owner="codex", plan=(ARCHIVED, i), created=ago(days=7), status_at=ago(days=4))
history(31, ("doing", ago(days=6, hours=20)), ("review", ago(days=6, hours=6)), ("done", ago(days=6)), ("archived", ago(days=4)))
history(32, ("doing", ago(days=6)), ("archived", ago(days=4)))
WEB = project_id("web")
for i, it in enumerate(PLAN_D_ITEMS, 1):
    status = "done" if i <= 3 else "todo" if i <= 5 else "backlog"
    card(WEB, 3 + i, it["title"], status, owner="pi" if i <= 3 else None, created_by="human", tags=it["tags"], plan=(PLAN_D, i), created=ago(days=5),
         status_at=ago(days=4, hours=3 * i) if status == "done" else None)

# The change proposals of the approved plans (P-c150). One waits in checkout; the one in web changes a done card.
F = {i: card(P, 32 + i, it["title"], "backlog", tags=it["tags"], plan=(PLAN_F, i), created=ago(days=1)) for i, it in enumerate(PLAN_F_ITEMS, 1)}
cur.executemany("INSERT INTO task_deps (task_id, waits_on_id) VALUES (?, ?)", [(F[2], F[1]), (F[3], F[2])])
before_f = {
    "checkout#34": change_card(PLAN_F_ITEMS[1]["title"], ["checkout#33"], ["payments"]),
    "checkout#35": change_card(PLAN_F_ITEMS[2]["title"], ["checkout#34"], ["payments"]),
}
ops_f = [
    {"op": "create", "card": change_card("Refund the tip with the payment", ["checkout#34"], ["payments"], None,
                                          ["Add the tip to the refund total", "Test a partial refund"],
                                          "A full refund includes the tip. A partial refund keeps it.")},
    {"op": "change", "reference": "checkout#34", "card": change_card("Charge the tip in the same intent", ["checkout#33"], ["payments"], 1,
                                                                       ["Add the tip to the total", "Store the tip in its own column"],
                                                                       "The customer sees one charge on the bank statement.")},
    {"op": "remove", "reference": "checkout#35"},
]
cur.execute("INSERT INTO plan_changes (plan_id, revision, author, source_id, source, reason, operations, before, state, comment) "
            "VALUES (?, 1, 'claude-code', NULL, NULL, ?, ?, ?, 'pending', '')",
            (PLAN_F, "A refund must include the tip, and the monthly report leaves this plan.",
             json.dumps(ops_f), json.dumps(before_f)))
cur.execute("INSERT INTO plan_change_cards (plan_id, task_id, reference, stale) VALUES (?, ?, 'checkout#34', 0), (?, ?, 'checkout#35', 0)",
            (PLAN_F, F[2], PLAN_F, F[3]))
# A request in progress in plan C.
cur.execute("INSERT INTO plan_change_requests (plan_id, text, refusal, state, error, claimed_at) VALUES (?, ?, '', 'running', '', ?)",
            (PLAN_C, "The settlement report needs a card for the monthly close.", ago(minutes=3)))
# A proposal in web changes a done card. The approval fails with the card reference and the reason.
web6 = PLAN_D_ITEMS[2]
cur.execute("SELECT id FROM tasks WHERE project_id = ? AND number = 6", (WEB,))
web6_id = cur.fetchone()[0]
before_d = {"web#6": change_card(web6["title"], ["web#4"], web6["tags"], web6["priority"], web6["steps"], web6["description"])}
ops_d = [{"op": "change", "reference": "web#6",
          "card": change_card("Show the wishlist in the account menu and the checkout", ["web#4"], web6["tags"], web6["priority"], web6["steps"], web6["description"])}]
cur.execute("INSERT INTO plan_changes (plan_id, revision, author, source_id, source, reason, operations, before, state, comment) "
            "VALUES (?, 1, 'pi', NULL, NULL, ?, ?, ?, 'pending', '')",
            (PLAN_D, "The customers also need the wishlist at the checkout.", json.dumps(ops_d), json.dumps(before_d)))
cur.execute("INSERT INTO plan_change_cards (plan_id, task_id, reference, stale) VALUES (?, ?, 'web#6', 0)",
            (PLAN_D, web6_id))
# The cards that are not from a plan.
T[13] = card(P, 13, "Fix the race in the cart merge", "review", owner="claude-code", created_by="support", priority=1, tags=["cart", "bug"],
             description="Two tabs that add the same item at the same time make a cart with the item two times.\n\nThe support team sees it on `cart.merge` of the web client.", status_at=ago(minutes=41))
T[14] = card(P, 14, "Reject coupons below zero", "review", owner="codex", created_by="support", tags=["cart", "bug"],
             description="A coupon with `-10` makes the total negative. Reject it with `400`.", status_at=ago(minutes=23))
T[15] = card(P, 15, "Use HTTP/2 for the GraphQL gateway", "awaiting_human", owner="claude-code", created_by="claude-code", tags=["infra", "gateway"],
             steps=[("Measure the latency of HTTP/1.1", True), ("Turn on HTTP/2 in the gateway", False), ("Compare the latency", False)],
             description="The gateway serves HTTP/1.1 only. The mobile apps can use HTTP/2.\n\nMeasure first, then turn it on for one client.", status_at=ago(minutes=3), lease=ago(minutes=3))
T[16] = card(P, 16, "Cache the product feed in Redis", "doing", owner="gemini", created_by="gemini", tags=["feed", "performance"],
             description="The feed of the home page takes 900 ms. Cache it for 60 seconds.", status_at=ago(minutes=12), lease=ago(minutes=2))
T[17] = card(P, 17, "Cache the product feed in Redis", "doing", owner="claude-code", created_by="human", tags=["feed", "performance"],
             description="The feed of the home page takes 900 ms. Cache it for 60 seconds.\n\nInvalidate the cache when a product changes.", status_at=ago(minutes=48), lease=ago(minutes=48))
T[18] = card(P, 18, "Passkeys login", "todo", human_only=True, priority=1, tags=["auth"])
T[19] = card(P, 19, "Draft the pricing page copy", "backlog", human_only=True, tags=["marketing"])
T[20] = card(P, 20, "Upgrade to Vite 7", "done", owner="codex", created_by="human", tags=["frontend"], status_at=ago(hours=2, minutes=10))
T[21] = card(P, 21, "Move the session store to Postgres", "doing", owner="claude-code", created_by="human", tags=["auth", "infra"],
             steps=[("Add `tenant_id` to `sessions`", True), ("Write the RLS policies", False)], description="The first step of the plan of Codex, before the approval of the plan.", status_at=ago(minutes=9), lease=ago(minutes=9))
T[22] = card(P, 22, "Plan the capacity for Black Friday", "backlog", human_only=True, priority=2)
for i, week in enumerate((49, 50, 51)):
    T[23 + i] = card(P, 23 + i, f"Changelog draft for week {week}", "done", owner="codex", created_by="human", tags=["docs"], created=ago(days=7 * (3 - i)), status_at=ago(days=7 * (3 - i), hours=-1))
T[30] = card(P, 30, "Upgrade `ring` to 0.17.12 (RUSTSEC-2025-0041)", "todo", owner="codex", created_by="codex", priority=1, tags=["security"],
             description="The nightly audit found the vulnerability in `ring` 0.17.8.\n\nRun `cargo update -p ring` and check the `rustls` features.", status_at=ago(hours=6, minutes=30))

# The runs of the workflow. One log file per headless run.
(HOME / "runs").mkdir(exist_ok=True)
LOGS = {
    "running-tests": "\n".join([
        "● Write the integration tests of the intents endpoint",
        "  ⎿  Read tests/webhooks_test.rs (210 lines)",
        "  ⎿  Wrote tests/intents_test.rs (184 lines)",
        "  ⎿  Ran cargo test -p checkout --test intents_test (9 passed, 0 failed)",
        "● The duplicate idempotency key returns the first intent. I add the test.",
    ]),
    "running-status": "\n".join([
        "● Show the payment status on the order page",
        "  ⎿  Read web/src/orders/OrderPage.tsx (96 lines)",
        "  ⎿  Wrote web/src/payments/usePaymentIntent.ts (64 lines)",
        "  ⎿  Edited web/src/orders/OrderPage.tsx (+38 −12)",
        "✻ The challenge modal needs the client secret from the poll. I check the types.",
    ]),
    "failed": "\n".join([
        "● Move the session store to Postgres",
        "  ⎿  Read src/session/mod.rs (420 lines)",
        "  ⎿  Wrote migrations/0042_tenant_id.sql (18 lines)",
        "  ⎿  Ran cargo test -p checkout session (error)",
        "error[E0507]: cannot move out of `tenant` because it is borrowed",
        "  --> src/session/mod.rs:88:30",
        "exit code 1",
    ]),
    "waiting": "\n".join([
        "● Use HTTP/2 for the GraphQL gateway",
        "  ⎿  Ran wrk -t4 -c100 -d30s http://staging.acme.dev/graphql (p99 410 ms)",
        "  ⎿  I need the decision of the human before I change the gateway.",
        "? checkout#15 asks you 2 questions",
    ]),
    "done-webhooks": "● Sign and verify Stripe webhooks\n  ⎿  Wrote src/payments/webhooks.rs (142 lines)\n  ⎿  Ran cargo test -p checkout webhooks (7 passed)\n✓ Done. checkout#4 is in review.",
}
MODELS = {"claude": ("sonnet", "high"), "codex": ("gpt-5", "medium"), "pi": ("glm-5.4", "medium"), "opencode": ("sonnet", "medium"), "gemini": ("gemini-3-flash", "medium")}


def run(task, rule, agent, state, created, *, effort=None, entry=1, ended=None, reason="", mode="headless", branch=None, log=None, verdict=None, project=None):
    model, default_effort = MODELS[agent]
    cur.execute(
        "INSERT INTO runs (task_id, rule, entry, agent, model, mode, prompt, state, reason, folder, branch, verdict, created_at, started_at, ended_at, effort, profile) \
         VALUES (?, ?, ?, ?, ?, ?, '', ?, ?, ?, ?, ?, ?, ?, ?, ?, '')",
        (T[task], rule, entry, agent, model, mode, state, reason,
         str(HOME / "worktrees" / f"checkout-{task}") if branch else str(REPO), branch, verdict, created, created, ended, effort or default_effort),
    )
    rid = cur.lastrowid
    if log:
        (HOME / "runs" / f"run-{rid}.log").write_text(log + "\n")
    return rid


RUNS = {}
RUNS[6] = run(6, "work", "claude", "running", ago(minutes=14), branch="kartaro/checkout-6", log=LOGS["running-tests"])
RUNS[9] = run(9, "work", "codex", "running", ago(minutes=6), branch="kartaro/checkout-9", log=LOGS["running-status"])
RUNS[21] = run(21, "work", "claude", "failed", ago(minutes=11), ended=ago(minutes=9), reason="exited with code 1", branch="kartaro/checkout-21", log=LOGS["failed"])
RUNS[15] = run(15, "work", "claude", "waiting", ago(minutes=5), branch="kartaro/checkout-15", log=LOGS["waiting"])
RUNS[7] = run(7, "work", "codex", "queued", ago(minutes=13), reason="waits for a free slot")
RUNS[14] = run(14, "review", "codex", "queued", ago(minutes=22), reason="waits for a free slot")
for task, agent, hours in [(1, "claude", 26), (2, "codex", 24), (3, "claude", 20), (4, "claude", 15), (5, "codex", 9), (20, "codex", 3)]:
    RUNS[task] = run(task, "work", agent, "done", ago(hours=hours), ended=ago(hours=hours, minutes=-40), branch=f"kartaro/checkout-{task}", log=LOGS["done-webhooks"] if task == 4 else None)
    run(task, "review", "codex", "done", ago(hours=hours, minutes=-35), ended=ago(hours=hours, minutes=-30), verdict="approve", entry=2)
# The seed fills no task_changes, so the last status change of a card is 0. Entry 0 makes the
# approval of the reviewer count on the board (G-138).
RUNS[13] = run(13, "review", "codex", "done", ago(minutes=38), ended=ago(minutes=31), log="● Review checkout#13\n  ⎿  Read src/cart/merge.rs\n  ⎿  3 minor notes. The fix and test are correct.\n✓ Done.", entry=0, verdict="approve")

# Code rounds of the cards in review: a branch with commits after `main`.


def code_round(task, author, branch, created, patch, files, added, removed, check_secs=None, commits=()):
    cur.execute(
        "INSERT INTO code_rounds (task_id, round, author_kind, author, branch, base, files, added, removed, patch, created_at, check_secs) \
         VALUES (?, 1, 'agent', ?, ?, 'main', ?, ?, ?, ?, ?, ?)",
        (T[task], author, branch, json.dumps([{"path": f, "added": a, "removed": r, "shown": True} for f, a, r in files]), added, removed, patch, created, check_secs),
    )
    rid = cur.lastrowid
    for i, (sha, subject) in enumerate(commits):
        cur.execute(
            "INSERT INTO code_commits (round_id, ord, sha, subject, author, committed_at, patch) VALUES (?, ?, ?, ?, ?, ?, ?)",
            (rid, i, sha, subject, author, created - 600 * (len(commits) - i), patch if i == 0 else ""),
        )
    return rid


ROUND_13 = code_round(13, "claude-code", "fix/cart-merge-race", ago(minutes=42), git("diff", "main...fix/cart-merge-race"),
                      [("src/cart/merge.rs", 8, 3), ("tests/cart_test.rs", 14, 0)], 22, 3, 42,
                      [("a1e9c0f", "Lock the cart row before the merge"), ("7d2b4ea", "Test two tabs that add the same item")])
ROUND_14 = code_round(14, "codex", "fix/coupon-below-zero", ago(minutes=24), git("diff", "main...fix/coupon-below-zero"),
                      [("src/coupons/apply.rs", 15, 0), ("tests/coupons_test.rs", 6, 0)], 21, 0, commits=[("c3f10ab", "Reject a coupon below zero")])

# Line notes of the reviewer, comments and the question of checkout#15. The last value of a note is
# its severity (P-c139). The approved review of checkout#13 has only minor points (P-c140).
# The notes of checkout#14 are from an older review and have none.
NOTES = [
    (13, ROUND_13, "src/cart/merge.rs", 18, "    sqlx::query(\"SELECT id FROM carts WHERE id = $1 FOR UPDATE\").bind(cart.id).execute(&mut *tx).await?;",
     "Add a comment to explain why this query locks the cart row.", None, None, "minor"),
    (13, ROUND_13, "tests/cart_test.rs", 12, "fn two_tabs_add_the_same_item() {",
     "Name the product ID so the two inputs show that they use the same product.", None, None, "minor"),
    (13, ROUND_13, "src/cart/merge.rs", 24, "    tx.commit().await?;",
     "Add a blank line before the commit to separate it from the merge operations.", ago(minutes=31), ago(minutes=20), "minor"),
    (14, ROUND_14, "src/coupons/apply.rs", 6, "    if coupon.value < 0 {",
     "`Coupon.value` is `u8`, so this check is never true. Parse the value with `i16` before you call `apply`."),
    (14, ROUND_14, "src/coupons/apply.rs", 18, "        let coupon = Coupon { code: \"BUG\".into(), value: 0 };",
     "The test does not test a negative value. Change `Coupon.value` to `i16` in the model, or reject the value in the parser."),
]


def note(task, round_id, path, line, code, body, created=None, resolved=None, severity=None):
    cur.execute(
        "INSERT INTO comments (task_id, author_kind, author, kind, body, data, created_at, round_id, path, line, side, code, resolved_at, resolved_by) \
         VALUES (?, 'agent', 'codex', 'note', ?, ?, ?, ?, ?, ?, 'new', ?, ?, ?)",
        (T[task], body, json.dumps({"severity": severity}) if severity else None, created or ago(minutes=31), round_id, path, line, code,
         resolved, "codex" if resolved else None),
    )


for n in NOTES:
    note(*n)


def comment(task, kind, author, body, created, data=None, author_kind="agent"):
    cur.execute(
        "INSERT INTO comments (task_id, author_kind, author, kind, body, data, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
        (T[task], author_kind, author, kind, body, data, created),
    )


comment(13, "note", "codex", "The fix is correct. I left two notes: the lock needs an order, and the test needs the case of an item two times.", ago(minutes=31))
comment(13, "note", "human", "Good catch. The lock was the cause of the second bug of last week.", ago(minutes=25), author_kind="human")
comment(14, "note", "codex", "I changed the check. `apply.rs` now rejects a value below zero and a value of 100 % or more.", ago(minutes=24))
comment(15, "question", "claude-code", "Which latency is the target for the gateway?\nCan I turn on HTTP/2 for all the clients at the same time?", ago(minutes=3),
        json.dumps([
            {"header": "Target", "question": "Which latency is the target for the gateway?", "multi_select": False,
             "options": [{"label": "p99 below 200 ms", "description": "The current p99 is 410 ms."}, {"label": "p99 below 300 ms", "description": "Safer. One week of work."}]},
            {"header": "Clients", "question": "Can I turn on HTTP/2 for all the clients at the same time?", "multi_select": False,
             "options": [{"label": "All the clients", "description": "The mobile apps use HTTP/2 already."}, {"label": "Only the web client", "description": "The old Android app (v2) does not support HTTP/2."}]},
        ]))
for task, author, body, created in [
    (6, "claude-code", "The happy path and the declined card pass. The duplicate key returns a `500`: the unique index of the intents is missing.", ago(minutes=3)),
    (9, "codex", "The poll is in `usePaymentIntent`. The challenge modal opens on `requires_action`.", ago(minutes=2)),
    (16, "gemini", "Cache the feed in Redis with the key `feed:v2:<locale>`. The invalidation is in the product save.", ago(minutes=4)),
    (21, "claude-code", "`cargo test` fails in `src/session/mod.rs:88`: a borrow error.", ago(minutes=9)),
]:
    cur.execute("INSERT INTO work_log (task_id, author_kind, author, body, created_at) VALUES (?, 'agent', ?, ?, ?)", (T[task], author, body, created))

# Memory of the project.
for body, author, pending, created in [
    ("Use `api.acme.dev` for the tests. Never run the tests against production.", "human", 0, ago(days=20)),
    ("The `payments_v2` flag is in `src/config/flags.rs`. Ask before you change it.", "human", 0, ago(days=2, hours=2)),
    ("Stripe webhooks need the raw body for the signature. Read `src/payments/webhooks.rs` before you change the handler.", "codex", 1, ago(minutes=35)),
]:
    cur.execute("INSERT INTO project_notes (project_id, body, author, pending, created_at) VALUES (?, ?, ?, ?, ?)", (P, body, author, pending, created))

# Schedules.


def local(hour, minute, weekday=None, days_from_now=0):
    d = datetime.now().replace(hour=hour, minute=minute, second=0, microsecond=0) + timedelta(days=days_from_now)
    if weekday is not None and d.weekday() != weekday:
        d += timedelta(days=(weekday - d.weekday()) % 7)
    return int(d.timestamp())


def at(days_ago, hour, minute):
    return int((datetime.now().replace(hour=hour, minute=minute, second=0, microsecond=0) - timedelta(days=days_ago)).timestamp())


def schedule(name, action, timing, next_at, created, enabled=1):
    cur.execute(
        "INSERT INTO schedules (project_id, name, enabled, action, timing, catch_up, overlap, next_at, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, 0, 0, ?, ?, ?)",
        (P, name, enabled, json.dumps(action), json.dumps(timing), next_at, created, created),
    )
    return cur.lastrowid


def schedule_run(schedule_id, due, state, *, agent="", prompt="", task=None, ended=None, reason="", started=None):
    cur.execute(
        "INSERT INTO schedule_runs (schedule_id, due_at, state, reason, task_id, agent, prompt, folder, created_at, started_at, ended_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        (schedule_id, due, state, reason, T[task] if task else None, agent, prompt, str(REPO), due, started or due, ended),
    )
    return cur.lastrowid


AUDIT_PROMPT = "Run `cargo audit` and `npm audit` in the repository. Create a card for each vulnerability with the tag `security`. If there is no vulnerability, add a log to the card `checkout#30` and stop."
SMOKE_PROMPT = "Run `scripts/smoke.sh staging`. If a test fails, create a card with the tag `smoke` and the output of the test."
S1 = schedule("Nightly dependency audit", {"agent": {"choice": choice("codex", "gpt-5", "medium"), "prompt": AUDIT_PROMPT}},
              {"weekly": {"days": [0, 1, 2, 3, 4, 5, 6], "hour": 2, "minute": 30}}, local(2, 30, days_from_now=1), ago(days=21))
S2 = schedule("Weekly changelog draft", {"card": {"title": "Changelog draft", "description": "Write the draft of the changelog of the week from the cards in Done.", "tags": ["docs"], "priority": None, "backlog": False, "choice": choice("codex", "gpt-5", "medium")}},
              {"weekly": {"days": [1], "hour": 9, "minute": 0}}, local(9, 0, weekday=0), ago(days=21))
S3 = schedule("Staging smoke test", {"agent": {"choice": choice("pi", "glm-5.4", "medium"), "prompt": SMOKE_PROMPT}},
              {"every": {"hours": 6, "start": ago(days=2, hours=3)}}, local(datetime.now().hour, 0) + 6 * 3600, ago(days=2, hours=3))
schedule("Release notes of the week", {"card": {"title": "Release notes", "description": "Write the release notes from the cards in Done this week.", "tags": ["docs"], "priority": None, "backlog": True, "choice": choice("claude", "sonnet", "medium")}},
         {"weekly": {"days": [5], "hour": 17, "minute": 0}}, local(17, 0, weekday=4), ago(days=30), enabled=0)
AUDIT_RUNS = [schedule_run(S1, at(d, 2, 30), "failed" if d == 3 else "done", agent="codex", prompt=AUDIT_PROMPT, task=30 if d == 1 else None,
                           ended=at(d, 2, 30) + 180, reason="exited with code 2" if d == 3 else "", started=at(d, 2, 30) + 2) for d in range(7, 0, -1)]
for d, task in ((21, 23), (14, 24), (7, 25)):
    schedule_run(S2, at(d, 9, 0), "done", agent="codex", task=task, ended=at(d, 9, 0) + 540, started=at(d, 9, 0) + 1)
SMOKE_RUNS = [schedule_run(S3, ago(hours=6 * i + 1, minutes=37), "failed" if i == 0 else "done", agent="pi", prompt=SMOKE_PROMPT,
                           ended=ago(hours=6 * i + 1, minutes=37) + 95, reason="exit code 1" if i == 0 else "", started=ago(hours=6 * i + 1, minutes=37) + 1)
              for i in range(8)]

# Conversations of 30 days: tokens and cost per agent CLI (USD per 1M tokens: in, out, cache read, cache write).
PRICE = {"claude": (3, 15, 0.3, 3.75), "codex": (1.25, 10, 0.125, 0), "pi": (0.6, 2.2, 0.11, 0), "opencode": (3, 15, 0.3, 3.75), "gemini": (None, None, None, None)}


def session(agent, created, *, run_id=None, plan_id=None, task_id=None, schedule_run_id=None, size=1.0):
    price = PRICE[agent]
    cache_read = int(random.uniform(80_000, 400_000) * size)
    cache_write = int(random.uniform(0, 40_000) * size)
    inp = int(random.uniform(8_000, 40_000) * size)
    out = int(random.uniform(2_000, 16_000) * size)
    secs = int(random.uniform(120, 1500) * size)
    cost = None if price[0] is None else round((inp * price[0] + out * price[1] + cache_read * price[2] + cache_write * price[3]) / 1e6, 4)
    kind = "run" if run_id else "plan" if plan_id else "task" if task_id else "schedule"
    cur.execute(
        "INSERT INTO agent_sessions (project_id, kind, run_id, plan_id, task_id, schedule_run_id, agent, session, folder, closed, created_at, started_at, ended_at, work_secs, input, output, cache_read, cache_write, cost) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        (P, kind, run_id, plan_id, task_id, schedule_run_id, agent, f"{agent}-{random.randint(10**9, 10**10)}", str(REPO), created, created, created + secs, secs, inp, out, cache_read, cache_write, cost),
    )


for rid in [r for r in cur.execute("SELECT id, agent, started_at, rule, ended_at FROM runs WHERE state = 'done' ORDER BY id")]:
    session(rid[1], rid[2], run_id=rid[0], size=1.3 if rid[4] - rid[2] > 1500 else 0.5)
for rid in [RUNS[13]]:
    session("codex", ago(minutes=38), run_id=rid, size=0.9)
session("claude", ago(days=2, hours=3), plan_id=PLAN_A, size=2.2)
session("claude", ago(days=2, hours=2, minutes=50), plan_id=PLAN_A, size=1.1)
session("codex", ago(hours=5), plan_id=PLAN_B, size=1.8)
session("codex", ago(hours=4, minutes=55), plan_id=PLAN_B, size=1.2)
session("claude", ago(days=12), plan_id=PLAN_C, size=1.5)
session("pi", ago(days=5), plan_id=PLAN_D, size=1.4)
session("pi", ago(hours=1, minutes=20), plan_id=PLAN_E, size=1.3)
for r in AUDIT_RUNS:
    session("codex", cur.execute("SELECT due_at FROM schedule_runs WHERE id = ?", (r,)).fetchone()[0], schedule_run_id=r, size=0.5)
for r in SMOKE_RUNS:
    session("pi", cur.execute("SELECT due_at FROM schedule_runs WHERE id = ?", (r,)).fetchone()[0], schedule_run_id=r, size=0.3)
for task, agent, hours in [(20, "pi", 2.5), (16, "gemini", 0.2), (17, "claude", 0.8), (22, "claude", 30), (19, "opencode", 50)]:
    session(agent, ago(hours=hours), task_id=T[task], size=0.7)
# The three weeks before the plans: the work of the team on the cards that are done.
DONE = [1, 2, 3, 4, 5, 20, 26, 27, 28, 29, 23, 24, 25]
for day in range(3, 30):
    for agent, count in random.sample([("claude", 3), ("codex", 3), ("pi", 2), ("opencode", 1), ("gemini", 1)], k=random.randint(2, 4)):
        for _ in range(count):
            task = random.choice(DONE)
            rule = "review" if random.random() < 0.3 else random.choice(["work", "changes"])
            created = ago(days=day, hours=random.uniform(0, 10))
            size = random.uniform(0.3, 1.2)
            rid = run(task, rule, agent, "done", created, ended=created + int(900 * size), entry=random.randint(2, 4),
                      verdict="approve" if rule == "review" and random.random() < 0.7 else None)
            session(agent, created, run_id=rid, size=size)
session("gemini", ago(days=1, hours=2), task_id=T[16], size=0.6)

# One open conversation of the project, with the commands of its agent (`--open talk-commands`).
cur.execute(
    "INSERT INTO agent_sessions (project_id, kind, agent, session, folder, created_at, started_at, acp, turn, title) \
     VALUES (?, 'chat', 'claude', 'claude-commands', ?, ?, ?, 1, 'idle', 'Explain the checkout flow')",
    (P, str(REPO), ago(minutes=12), ago(minutes=12)),
)
COMMANDS = [
    ("compact", "Clear the history but keep a summary in the context"),
    ("context", "Show the use of the context"),
    ("cost", "Show the cost and the time of the session"),
    ("init", "Make a CLAUDE.md file with the documentation of the code base"),
    ("review", "Review a pull request"),
    ("security-review", "Review the pending changes for security problems"),
]
EVENTS = [
    {"kind": "user", "text": "How does the checkout apply a coupon?"},
    {"kind": "update", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "`apply` takes the value of the coupon from the total of the cart."}}},
    {"kind": "update", "update": {"sessionUpdate": "available_commands_update", "availableCommands": [{"name": n, "description": d} for n, d in COMMANDS]}},
]
(HOME / "runs" / f"acp-{cur.lastrowid}.jsonl").write_text("".join(json.dumps(e) + "\n" for e in EVENTS))

# The team of "checkout": the members get the runs of their agent. The approval of checkout#13 keeps
# the reviewer of the workflow, else it does not count on the board.
def member(name, use_for, agent, model, guideline, runs, notes=()):
    cur.execute(
        "INSERT INTO team_members (project_id, name, use_for, agent, model, effort, profile, guideline, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, '', '', ?, ?, ?)",
        (P, name, use_for, agent, model, guideline, ago(days=30), ago(days=30)),
    )
    mid = cur.lastrowid
    for author, body, created in notes:
        cur.execute("INSERT INTO member_notes (member_id, body, author, created_at, updated_at) VALUES (?, ?, ?, ?, ?)",
                    (mid, body, author, created, created))
    cur.execute(f"UPDATE runs SET member_id = ? WHERE task_id IN (SELECT id FROM tasks WHERE project_id = ?) AND task_id != ? AND {runs}",
                (mid, P, T[13]))
    cur.execute("UPDATE agent_sessions SET member_id = ? WHERE run_id IN (SELECT id FROM runs WHERE member_id = ?)", (mid, mid))
    return mid


ANA = member("Ana", "Payments and webhooks", "claude", "sonnet",
             "Write the test first. Keep the amounts in cents.", "rule = 'work' AND agent = 'claude'", [
                 ("Ana", "Stripe sends the same webhook more than one time: use the event ID as the key.", ago(days=6)),
                 ("human", "Ask before you change the public API of the checkout.", ago(days=3)),
             ])
member("Bruno", "The cart, the prices and the taxes", "codex", "gpt-5", "", "rule = 'work' AND agent = 'codex'", [
    ("Bruno", "The tax tables are in `config/taxes.toml`.", ago(days=4)),
])
member("Carla", "Reviews", "codex", "gpt-5", "Look for errors in the rounding of money.", "rule = 'review'")
cur.execute("UPDATE agent_sessions SET member_id = ? WHERE session = 'claude-commands'", (ANA,))

cur.execute("UPDATE projects SET next_number = (SELECT max(number) + 1 FROM tasks WHERE tasks.project_id = projects.id)")
conn.commit()
print(f"checkout: {cur.execute('SELECT count(*) FROM tasks WHERE project_id = ?', (P,)).fetchone()[0]} cards, "
      f"{cur.execute('SELECT count(*) FROM runs').fetchone()[0]} runs, "
      f"{cur.execute('SELECT count(*) FROM agent_sessions').fetchone()[0]} conversations, "
      f"${cur.execute('SELECT round(sum(cost), 2) FROM agent_sessions').fetchone()[0]} in 30 days")
