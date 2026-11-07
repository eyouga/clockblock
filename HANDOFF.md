# First task: guided walkthrough of the whole project

The owner wants a detailed explanation of everything in this repo, with
visuals, before building the v0 prototype.

1. Read everything: `README.md`, `AGENTS.md`, `CLAUDE.md`, every file in
   `docs/` (specs and all ADRs), and all code in `model/` and `core/`.
   Run `cargo test --workspace` to confirm the state.
2. Write `docs/walkthrough.md`: a guided explanation for the owner, in plain
   language, of what every part does and why. Suggested order:
   1. The big picture: server, clients, adapters, UI, sync.
   2. A day in the life: Alice's phone and laptop sharing a 1 h social budget
      (leases, offline, debt, bypass).
   3. Rules: categories, budgets, schedules, precedence with exceptions.
   4. Change requests: change vs request, policies, who can remove a rule.
   5. Permissions: circles, memberships, grants, self-grant, per-owner
      checks, presets, guardians and minor accounts, consent and leaving.
   6. Auth and devices: OIDC, device tokens, enrollment, child profiles.
   7. Versioning and the handshake.
   8. The code: what each module/function in `model/` and `core/` does,
      and which spec section it implements; what the tests prove.
   9. What is deferred and what is still open.
3. Visuals: use Mermaid diagrams in the markdown (architecture, sequence
   diagrams for sync/leases/change requests, state diagrams for memberships,
   grants and change requests, a flowchart for precedence and for "can X do
   Y"). Then render the whole walkthrough to a self-contained
   `docs/walkthrough.html` (Mermaid via a pinned CDN version) and open it.
4. While explaining, flag anything that looks contradictory or unclear,
   in a short "Questions" section at the end; don't change the design.
5. Don't commit; show the result and let the owner ask questions.
