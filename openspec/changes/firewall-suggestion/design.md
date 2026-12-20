## Context

`engine::firewall` runs detection when `NetworkFs::announcements_blocked()` turns true while a
Network pane is visible: it reads `Get-NetConnectionProfile` on a worker thread and shows a
banner per profile. It never looked at the firewall rules, so on a Private network whose rules
already allow the app (the user's PC) it still blamed the firewall.

## Goals / Non-Goals

**Goals:** suggest a firewall fix only when the firewall can be the cause; move it from the
Network pane into the Activity panel; keep the elevated actions and their safety unchanged;
say in the Console why no suggestion appears.

**Non-goals:** diagnosing Wi-Fi drivers or routers; third-party firewalls; group-policy
analysis beyond what the effective rule list shows.

## Decisions

1. **One non-elevated read.** A fixed PowerShell script uses `HNetCfg.FwPolicy2` (readable
   without administrator rights, unlike `Get-NetFirewallApplicationFilter` on the persistent
   store) and `Get-NetConnectionProfile`, and prints one JSON object: the profiles, per
   profile type `enabled` / `blockAll` / `defaultInbound`, and the inbound rules whose
   expanded `ApplicationName` equals this program (name, enabled, action, protocol,
   local ports, profile mask). The program path reaches the script through the environment
   variable `FMU_PROGRAM`, never through script text. Output capped at 64 KiB, 64 rules.
2. **Coverage verdict** (pure function, tested): for the picked network's profile,
   `Off` (firewall off, or default inbound allow), `Allowed` (an enabled allow rule with UDP
   or any protocol, port 5353/any, whose mask includes the profile, and no enabled block rule
   of this program for that profile and protocol, and not block-all), `Blocked` (otherwise),
   `Unknown` (the rule part could not be read). Only `Blocked` and `Unknown` produce a
   suggestion; `Off` and `Allowed` log the "another reason" Console line and go quiet for
   the recheck period.
3. **Which fix.** Public and Blocked: if a rule already allows Private, "Make this network
   private…" alone fixes it; otherwise still offer it first (as now), and after the change the
   next check may offer "Allow on private networks". Private and Blocked: "Allow on private
   networks". Domain: explanation only.
4. **Activity card.** `FirewallState` stays the source of truth. `fm_ui::firewall_card::show`
   draws a `Tone::Info` card headed "Suggestion" while `Firewall::shown()` is some, placed
   after updates. `jobs::panel_visible` opens the panel while a suggestion is shown for the
   first time (a session flag set on first show), like the update card; the status-bar text
   says "Suggestion" when nothing else is going on. The card is a named group with a polite
   live region and busy state, as the banner was.
5. **States unchanged** (Idle/Checking/Blocked/Confirming/Changing/Failed/Quiet/Dismissed);
   `Blocked` carries the coverage so the wording can say "may be blocking" for `Unknown`.

## Risks / Trade-offs

- FwPolicy2 shows local and group-policy rules merged; a third-party firewall is invisible →
  `Off`/`Allowed` may hide a real block. Acceptable: the app still finds hosts by direct
  questions, and the Console line names the probe.
- Rule matching by path: installs moved or run from a different path won't match → `Blocked`
  → suggestion, which is the safe direction.
