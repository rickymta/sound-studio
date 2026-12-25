# karaoke-routing hand-over (Task 5)

Branch `claude/routing-bc7c91`, only `crates/karaoke-routing/**`.

Interface change: `Endpoints` also has `is_cable(&self, id) -> bool` (a corrupt state file no longer
says which device the cable is). Extras: `WindowsEndpoints::find_cable()`, module `guard`.

For Task 9 (app side):
- `take` error: roles are already rolled back. Call `restore`, then `disarm_runonce`, and end the guard.
- `restore` error keeps route.json: leave RunOnce armed and call `restore` again later.
- After `take`, check that the guard child is still running. It leaves at once if the app's process
  start time is later than its own (PID reuse check); a system clock set back in between looks the same.
- A guard can retry for up to 30 s after its app died. If a new app takes the speaker within that time
  while the restore keeps failing, the old guard may give it back; `is_ours()` shows it.
- The guard also deletes the RunOnce value after a successful `--pid` restore.
- `UserChanged` is returned if either role was changed; the other role is still given back.
- `route.lock` stays beside `route.json`; it is only a lock.
- `karaoke-guard.exe` must be able to run alone: check the VC++ runtime when bundling.

Real-machine tests (warn the user; music moves to CABLE for a few seconds, FxSound may react):
    cargo test -p karaoke-routing --test real_machine -- --exact take_and_restore --ignored
    cargo test -p karaoke-routing --test real_machine -- --exact guard_restores_after_the_app_is_killed --ignored
If a test is cut short: target\debug\karaoke-guard.exe --restore
