# Known issues

Bugs and spec deviations that are known but not fixed yet. When you fix one, add a test that
pins the corrected behaviour where possible and delete the entry here in the same commit.

Line numbers were accurate when the entry was written. Search for the quoted code if they
have drifted.

## Bluetooth / FTMS spec deviations

Spec references (§x.y) point to `docs/FTMS_v1.0.pdf`. Background is in
`.claude/rules/bluetooth.md`.

- **Not verified on a trainer.** The control point, status and Indoor Bike Data code follows the
  spec and is tested against byte fixtures and `fms/testing.rs::SimulatedTrainer`, but not
  against real hardware yet. Resistance Level is read as s16 per GSS. Check it against captured
  bytes from a trainer that sends it.
- Only the power target is checked against Feature (`0x2ACC`) and clamped to its Supported
  Range. Speed, incline, resistance and cadence targets are sent unchecked (golden rule 7).

## Async runtime / lifecycle

Details and suggested fixes in `docs/ARCHITECTURE_REVIEW.md` §3.

- **Nothing reconnects on its own.** After a link loss the Indoor Bike Data task waits for the
  next `FitnessMachineService::connect`, which only happens on the next control point command
  (e.g. the workout's next target power). Without a running workout ride data stays gone.

## Frontend

- Rejected `invoke`s (failed connect, workout start, ...) are only logged with `console.error`.
  Show them to the user, e.g. with `toaster` from `@/components/ui/toaster` like `App.tsx` does
  for `APP_ERROR`.
