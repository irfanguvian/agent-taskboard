# Taskboard: project rules

## UI work

Before any UI work, read design/DESIGN.md, import design/foundation.css, and match design/reference-app.html (app UI).

In this repo:
- `tb` is one Rust crate, `crates/tb` (axum, SQLite, herdr CLI). The board UI is `crates/tb/web`: React + Vite + TypeScript, built into `web/dist` and embedded in the binary. Build the UI before `cargo build --release`.
- `crates/tb/web/src/main.tsx` imports `design/foundation.css`. Edit the design copy only. Never copy tokens into app CSS.
- tb sends a CSP with `default-src 'self'`: no CDN fonts or scripts. Fonts come from the foundation's system stack.
- Build DOM with JSX only, never `innerHTML` or `dangerouslySetInnerHTML`.
- Shared parts (buttons, tabs, fields, tables, menus, sheets, toasts) live in the foundation (DESIGN.md §7). The files in `crates/tb/web/src/styles/`, one per part of the app, only place them.
- Icons are lucide paths in `crates/tb/web/src/icons.tsx`, never icon files or a CDN.
- No comments in code.

## Checks

- `cargo fmt -p tb --check`, `cargo clippy -p tb --tests -- -D warnings`, `cargo test -p tb -- --test-threads=2`
- `cd crates/tb/web && npx tsc --noEmit && npx vitest run`
