# Glossary

| Term | Meaning |
|---|---|
| **Adapter** | Platform-specific implementation of a core interface (`ActivitySource`, `Enforcer`, `Notifier`, `PushTransport`) |
| **Admin** | Instance administrator, decided by an OIDC claim |
| **Aggregate** | Server-computed usage total for a user/category/window, sent to clients |
| **Budget** | Rule limiting time spent on a target set within a window |
| **Away** | Nobody at the device: locked, screen off, or 3 minutes without input and without sound that can be seen ([ADR 0055](adr/0055-away-log.md)) |
| **Bypass (emergency)** | User-initiated temporary lifting of blocks, always available, logged |
| **Capability** | What an adapter declares it can observe or enforce |
| **Category** | Named set of targets, the cross-platform unit rules apply to |
| **Combined budget** | Budget spent across several devices of the same user |
| **Core** | Shared Rust client library/daemon holding all client logic |
| **Debt** | Overuse carried into the next window(s) as reduced budget |
| **DesiredState** | Declarative list of (target, level) the enforcer must realise |
| **Dev mode** | Device switch for alpha testing, in developer builds only: changes apply at once, usage can be reset, longer test blocks ([ADR 0036](adr/0036-dev-mode.md)) |
| **Device** | An enrolled client installation, owned by one user |
| **Exception** | Rule type that can override a block/budget, ordered by priority |
| **Friction** | Soft-block step requiring deliberate user action to continue |
| **Change request** | A mutation of rules, policies or settings: a *change* (requester holds the permission, owner's policy applies) or a *request* (needs approval) |
| **Lineage** | Stable identity of a rule across edits; counters and debt follow it |
| **Change policy** | How a change request is applied: immediate, delayed, approval, delayed unless vetoed |
| **Circle** | Named group of users (family, couple, friends, class). Owns rules and grants |
| **Grant** | Grantee holds permissions over a subject (user, device, circle), given in a circle |
| **Guardian** | Holder of the `guardian` permission over a child, effective in a circle where the child is locked |
| **Minor** | Account flag giving protective defaults (caps everywhere); a minor with at least one guardian is `managed` (derived, never stored) |
| **Incoming cap** | Maximum permissions others can get over a minor outside managing circles |
| **Managing circle** | Circle where a managed user's membership is locked |
| **Membership** | A user's place in a circle; `open` (can leave) or `locked` (set by a guardian) |
| **Lease** | Slice of remaining budget reserved by a device for local spending |
| **Level** | Enforcement level: Allow, Warn, Friction, Block |
| **Managed user** | `managed` account (typically a child) whose oversight is set by guardians |
| **Matcher** | Platform-specific pattern mapping concrete apps/domains/titles to a category |
| **Offline allowance** | How much budget a disconnected device may spend |
| **Preset** | Former name of a category template (`preset:` in bundles reads as a copy) |
| **Section** | A path of a site that rules can tell apart (`instagram.com/direct`) |
| **Template** | Community-maintained category list shipped with clockblock, copied into an editable category |
| **Rollup** | Precomputed counter (user, device, category, period) |
| **Rule window** | Time span a budget resets over (day, week, month, custom, trimester…) |
| **Owner** | Scope that owns a rule: instance, circle, or a user's personal scope |
| **Personal scope** | A user's own scope: personal rules and the self-grant |
| **Scope** | Level used for settings resolution: instance, circle, personal, device |
| **Self-grant** | A user's grant over themselves; can be reduced |
| **Subject** | Who a rule or grant applies to: user, device, or all circle members |
| **Target** | Concrete thing observed/enforced: app, domain, category |
