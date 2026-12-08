# Contributing

Bug reports, hardware test results and pull requests are welcome in
[GitHub issues](https://github.com/lyynsch/fiets/issues). Fiets is early, so reports from real
trainers and heart rate straps help the most.

## Reporting a problem

- Say which trainer or heart rate monitor it is (make and model), and on which platform you ran
  Fiets (Linux distribution, Android phone and version).
- Include the log if you can: `npm run tauri dev` prints it in the terminal, and on Android
  `adb logcat` shows it (see [`DEVELOPMENT.md`](DEVELOPMENT.md#android)).
- Check [`KNOWN_ISSUES.md`](../KNOWN_ISSUES.md) and [`LIMITATIONS.md`](../LIMITATIONS.md)
  first: it may already be known, or not built yet.

## Testing on real hardware

The Bluetooth code is tested against simulated devices. If you have a trainer, a session with
[`HARDWARE_TEST.md`](HARDWARE_TEST.md) checks it step by step, and its results table is a good
thing to attach to an issue.

## Sending a change

1. Set up the build as described in [`DEVELOPMENT.md`](DEVELOPMENT.md).
2. Keep to the conventions in [`.claude/rules/`](../.claude/rules) and the layering described
   in [`ARCHITECTURE.md`](ARCHITECTURE.md): only the app's command and app layers use Tauri,
   and the crates in `crates/` don't.
3. Before opening the pull request, run what CI runs: `npm run lint`, `npm test`,
   `npm run build`, `devtools/verify_backend.sh` and `npm run test:e2e`.
4. Say in the pull request what you tested and how. A change to Bluetooth behaviour can't be
   checked without a real device: say whether you tried it on one.
5. If the change fixes a known issue or lifts a limitation, remove its entry from
   `KNOWN_ISSUES.md` or `LIMITATIONS.md` in the same pull request, and add one for anything
   you found but didn't fix. If it changes what Fiets stores or sends, update
   [`PRIVACY.md`](../PRIVACY.md) too.

By contributing you agree that your contribution is released under the project's
[MIT License](../LICENSE).
