---
paths:
  - "src/**/*.ts"
  - "src/**/*.tsx"
---

# Frontend conventions (src)

## Formatting & style

- Prettier (`.prettierrc`): 2 spaces, single quotes, semicolons, width 100, trailing commas es5.
- ESLint: `npm run lint`. Type-check with `npx tsc --noEmit`.
- Named exports for components (`export const DevicePage = () => ...`). Each feature folder has
  an `index.ts` barrel (`src/device/`, `src/workout/`). `App.tsx` is the one default export.
- Feature code is colocated by feature folder; model/type files use `*.models.ts`. Keep pure
  logic there and test it with Vitest in a `*.models.test.ts` beside it (`npm test`).
- No `any`. Type `invoke<T>(...)` results instead of casting `unknown`.

## Chakra UI

- Chakra UI **v3**. Don't use v2 APIs: `colorPalette` not `colorScheme`, `disabled` not
  `isDisabled`, `gap` not `spacing`, compound components (`Field.Root`, `Stat.Root`,
  `NumberInput.Root`) not `FormControl`/`StatLabel`, and `asChild` not `as={RouterLink}`.
- Use Chakra style props / layout components (`Flex`, `Grid`, `Box`) instead of new CSS files.
- Reusable Chakra snippets live in `src/components/ui/` (import as `@/components/ui/...`).

## Talking to Rust

- Commands: `invoke` from `@tauri-apps/api/core`. Wrap calls that fetch data in TanStack Query
  (`@tanstack/react-query`) instead of ad-hoc `useState` + `useEffect`.
- Command names are snake_case strings matching the Rust fn. Argument keys are camelCase.
- Events: use `useTauriEvent<Payload>('event_name', (payload) => ...)` from
  `src/useTauriEvent.ts`, or `useLatestEvent<Payload>('event_name')` for the latest payload.
  They unlisten on unmount. Don't call `listen` from `@tauri-apps/api/event` in components.
- Handle `invoke` rejections and show them to the user. Commands reject with an `AppError`
  (`{ kind, message }`, `src/errors.ts`). `showError(title, e)` logs it and shows a toast. Use
  `errorMessage(e)` for the text alone and `kind` to branch.
- Keep payload TS interfaces in sync with the Rust `Serialize` structs (camelCase fields).

## Shared building blocks

- Every page's root is `Page` (`src/layout/`: title, actions, content), so pages look alike.
- Every delete of saved data goes through `ConfirmDelete` (`src/components/`), which says what
  stays.
- A date shown to the rider is written with `formatDate`/`formatDateTime` and `useDateFormat`
  (`src/profile/`) in the profile's format, and entered with `DateField`. Only month and
  weekday names on their own (the calendar's headings) come from `toLocaleDateString`.
- UI state that should survive a restart (a chosen view) uses `useStoredState`
  (`src/useStoredState.ts`), with a `fliets.` key.

## React

- Function components + hooks only. Lists need a stable `key`.
- Don't store derived state; compute it during render or with `useMemo`.
