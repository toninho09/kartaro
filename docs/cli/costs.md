# CLI: costs

Index: [cli.md](../cli.md).

## `costs`

`kartaro costs -p <key> [--days <n>]` prints the time, the tokens and the cost of the agents of a project (P-52). `--days` counts today. Without it, all the time. The tables are the same as the tab Costs of the GUI: the total, by source, by agent, by plan, and the 10 cards with the highest cost. The output is plain text, for a report or a script:

```text
$ kartaro costs -p checkout --days 30
total  31h 44m · 3.6M in · 1.2M out · 38M cache · $30.45+

source
  Workflow  28h 25m · 3.2M in · 1.1M out · 32M cache · $27.33+
  Plans  1h 22m · 222k in · 65k out · 2.8M cache · $1.64
  Run agent  46m · 96k in · 39k out · 1.1M cache · $0.82+
  Schedules  1h 11m · 145k in · 50k out · 1.8M cache · $0.67

agents
  claude  11h 2m · 1.2M in · 428k out · 14M cache · $18.06
  codex  9h 33m · 1.2M in · 351k out · 11M cache · $6.25
  pi  5h 56m · 626k in · 234k out · 7.3M cache · $1.62
  opencode  2h 56m · 303k in · 131k out · 3.0M cache · $4.52
  gemini  2h 16m · 283k in · 91k out · 2.6M cache

plans
  Add Stripe payment intents to the checkout  11h 34m · 1.4M in · 429k out · 13M cache · $11.72+
  Rate limiting for the public API  8h 38m · 837k in · 308k out · 8.7M cache · $7.90+
  Move the session store to Postgres row-level security  10m · 84k in · 24k out · 833k cache · $0.44
  Add a wishlist to the web app  13m · 18k in · 7.7k out · 538k cache · $0.08
  Add GraphQL subscriptions to the API  17m · 52k in · 11k out · 199k cache · $0.07

top cards
  checkout#20  Upgrade to Vite 7  2h 37m · 289k in · 126k out · 3.6M cache · $3.16
  checkout#1  Add the PaymentIntent table and migration  2h 22m · 273k in · 86k out · 2.5M cache · $2.43+
  checkout#3  Create `POST /v1/checkout/intents`  1h 20m · 197k in · 74k out · 2.3M cache · $2.32
  checkout#2  Wrap the Stripe client with retries and idempotency keys  2h 20m · 246k in · 80k out · 2.3M cache · $2.11+
  checkout#5  Add the 3DS challenge flow to the web client  2h 46m · 350k in · 99k out · 2.7M cache · $2.11
  checkout#27  Return `429` with `Retry-After`  2h 35m · 210k in · 90k out · 2.3M cache · $2.07
  checkout#26  Add a token bucket to the API gateway  2h 9m · 173k in · 71k out · 2.7M cache · $2.02
  checkout#24  Changelog draft for week 50  2h 12m · 227k in · 59k out · 3.1M cache · $1.95+
  checkout#4  Sign and verify Stripe webhooks  2h 11m · 255k in · 72k out · 2.4M cache · $1.94
  checkout#23  Changelog draft for week 49  2h 13m · 249k in · 88k out · 2.0M cache · $1.82+
```

The last section, `quality`, has one line for each agent and model that worked on approved cards (P-66, P-d20261229), for example `claude opus  9 cards · 7 of 9 approved the first time · 3 back from review · 1 failed check · $1.00 per card · $4.80/hour`. The costs have only the runs of that agent and model, with its reviews.

A `+` after a number shows that some conversations have no value (an agent CLI that gives no tokens).
