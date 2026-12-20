## 1. Engine

- [x] 1.1 `FirewallRunner::check` (one non-elevated read: profiles + per-profile firewall state + this program's inbound rules, `FMU_PROGRAM` env), `parse_check` with caps; keep `profiles()` for the probe log
- [x] 1.2 `Coverage` verdict (Off / Allowed / Blocked / Unknown) as a pure function; `Blocked`/`Failed` carry it; Off/Allowed log the "another reason" Console line and go Quiet
- [x] 1.3 Tests: verdict table (protocol, ports, profile mask, block rule, block-all, firewall off, default allow), hostile output, engine flow (allowed → no suggestion + Console line; unknown → suggestion)

## 2. UI

- [x] 2.1 `firewall_card` in the Activity panel (Suggestion heading, actions, Not now, busy, failure text, a11y group + polite live + busy); confirmation dialog unchanged
- [x] 2.2 Remove the Network pane banner; `jobs::panel_visible` opens once per new suggestion; indicator text "Suggestion"
- [x] 2.3 Tests + snapshots (Activity panel card dark/light; Network pane without banner); `firewall_notice.rs` updated

## 3. Docs and gate

- [x] 3.1 CHANGELOG (Changed), architecture/development notes, clippy/fmt/layers/brand
- [ ] 3.2 Windows check: on the user's PC (rules allow, Private) no suggestion and the Console line; with the app's rule disabled, the suggestion appears (user)
