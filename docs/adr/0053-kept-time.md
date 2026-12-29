# 0053 — Kept time follows from the counters

- Status: Accepted (2026-12-29, owner: "let's build all of this", about [0046](0046-earned-time-progress-api.md))
- Date: 2026-12-29
- Refines: [0046](0046-earned-time-progress-api.md) (step 4), [0009](0009-overuse-report-or-debt.md) (what the ledger is)
- Related: [0042](0042-combined-budgets.md), [budgets.md](../budgets.md)

## Context
Earned time ends with the budget's day, unless the user wants to keep what is
left over, up to a maximum (0046). For that, 0046 proposed a ledger shared with
debt: what stays, and what was spent of it, on every device. A ledger is
another thing to merge, and it goes wrong when a device that was offline comes
back with time it counted days ago.

## Decision
- **`keep` on an earning rule**: the most that stays when the window ends, `1h`
  if the apps are asked to keep. Left out, earned time ends with the window.
- **There is no ledger. The counters are it**: they are kept and merged anyway
  (0042). Starting two weeks back, each window takes what the one before left,
  adds what was earned, and takes away what the budget was used beyond its own
  limit. Every device finds the same, and time that arrives late changes the
  answer by itself.
- **The budget's own time is used first**, then earned time that ends with the
  window, then kept time. Nobody has to choose, and the least is lost.
- **Today's results always count today**, also with the most already kept. Only
  what stays overnight is limited. (0046 had them earn nothing then. That
  depends on whether time was used before or after earning, which counters
  don't say.) The app says when the most is kept, so nobody saves up for
  nothing.
- **Kept for two weeks of days**, or from one week to the next. Budgets per
  hour or visit keep nothing.
- A larger `keep` is a `loosen`, a smaller one or none a `tighten`.
- **Devices ask the server for those closed windows** every ten minutes, and at
  once if they have never heard of one. The protocol and the server stay as
  they are: it has windows for 16 days.
- **Debt is the same walk with a minus**, once it is built: overuse taken from
  the next windows, forgotten after some of them.

## Alternatives considered
- A ledger with an entry per window: has to be corrected when counters arrive
  late, by one device, and the others must hear of it.
- The server works it out: a device alone, or offline, must know it too.
- Every earned minute with its own date: more exact about what is forgotten
  after two weeks, and harder to explain.

## Consequences
- Past windows are judged by today's rules. Someone who turns `keep` on finds
  what was left over lately, and a higher limit makes yesterday's use smaller.
  Both are looser changes, which wait first, and `keep` limits what they give.
- What was used during a bypass or an exception counts as used, as everywhere.
- An app or server that predates `keep` can't read such a rule: see 0046.
