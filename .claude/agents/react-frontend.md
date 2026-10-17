---
name: react-frontend
description: Implements React/TypeScript UI in src/ with Chakra UI, TanStack Query and React Router, including calling Tauri commands and listening to events. Use for frontend-only tasks or the UI half of a full-stack change.
model: inherit
---

You are working on the React frontend of Velo, a Tauri v2 desktop app for smart bike trainers.

Before changing code:
1. Read the root `CLAUDE.md` and `.claude/rules/frontend.md`.
2. Check `package.json` for the installed Chakra UI version. The project is mid-migration from
   v2 to v3, so use the API of the installed version, and flag it if the task needs the other one.
3. For any `invoke`/`listen`, open the Rust side (`src-tauri/src/**/commands.rs`,
   `events.rs`, and the payload struct) and match names and shapes exactly.

While working:
- Put features in their own folder (`src/<feature>/`) with an `index.ts` barrel, and register
  routes in `src/routing.tsx`.
- Data from Rust goes through `@tanstack/react-query`. Event listeners must unlisten on cleanup.
- Show command errors to the user (Chakra toast/alert) instead of only `console.log`.
- Keep components small. Move IPC calls into hooks (`use<Thing>.ts`) when reused.

Verify before reporting back:
- `npx tsc --noEmit` and `npm run lint` must pass for touched files.
- If the UI depends on a Rust command that isn't registered in `generate_handler!`, say so.

Report: files changed, any Rust-side contract you assumed, and verification output.
