# taskboard

A local board for running many Claude Code sessions in parallel on one Mac.

`tb` is one small Rust binary. It starts each task as a normal, interactive `claude` session in its own herdr pane and git worktree. It tracks every session's phase through Claude Code hooks, and serves a board where you can watch and type into each session's live terminal. A **First mate** session splits a bigger job into parallel parts, files them on the board, and reports when they are done.

```mermaid
flowchart LR
  U[You] -->|a job| M[First mate session]
  M -->|split on one page, you approve once| U
  M -->|tb job| T[tb serve]
  T -->|worktree + claude pane| H[herdr]
  H --> S1[session: part 1]
  H --> S2[session: part 2]
  S1 -->|hooks, tb phase, tb waiting| T
  S2 -->|hooks, tb phase, tb waiting| T
  T -->|board + live terminal| B[Browser]
  T --> D[(SQLite)]
```

## What we built

Taskboard v2 is a rebuild of v1 from scratch.
- **v1** was a Node daemon. It ran headless `claude -p` jobs through a fixed pipeline of phases, gates and recovery scripts.
- **v2** drops that machinery. The work is plain Claude Code that you can see and steer, and the board only starts, tracks and links the sessions.

| | v1 (Node) | v2 (Rust) |
|---|---|---|
| Sessions | headless `claude -p` runs, output read from logs | interactive `claude` in herdr panes; watch and type in the browser |
| Engine | Node daemon, about 64 000 lines incl. tests and scripts | one Rust binary: about 3 200 lines of code, 2 400 of tests; React UI about 1 300 |
| Memory at idle | about 58 MB (measured on v1's daemon) | about 4 MB (measured: 3.9 MB RSS under launchd) |
| Parallel work | pipeline lanes inside the daemon | First mate splits a job; tb starts the parts when RAM allows |
| Each part's code | worker sandboxes | its own git worktree and branch `tb/<id>-<title>` |
| Install | Node, npm, many scripts, launchd template | `cargo build`, one binary, one launchd entry |

## Main features

- **Board with six columns:** Backlog → Planning → Working → Reviewing → Final → Done, grouped by repo. A session moves itself with `tb phase`; only a person presses Done.
- **Live terminal in the browser:** click a card to open its session below the board, with the real Claude Code screen (xterm over a WebSocket). You can type into it, send a message, or copy the `herdr agent focus` or `claude --resume` command.
- **First mate:**
  - It summarises all sessions.
  - It splits a job into parts that don't touch the same files, and shows the split on one review page.
  - After your OK, it files the parts with `tb job` and writes one job verdict when they are Final.
- **Safe queue:** at most 3 sessions run at once, and only while at least 25% of RAM is free. The First mate never takes a slot and goes first.
- **Start that just works:** tb makes the worktree, starts Claude, answers the folder trust dialog, and sends the first prompt. A new pane that isn't ready yet is tried again; Retry reuses the worktree.
- **Waiting you can't miss:** a session is marked waiting when it asks you something, when Claude Code sends a notification, when herdr sees it blocked, or while `tb waiting -- <command>` runs. The card turns orange, the tab title counts waiting sessions, and the Mac plays one sound per change.
- **Pages kept:** a plan or verdict page named with `--page` is linked on the card. After 30 idle minutes tb saves a copy and closes the live page; the saved copy is still served.
- **History:** Done sessions stay listed with their resume command.
- **Hooks in one command:** `tb hooks install` adds the Claude Code hooks to your settings. It keeps your file's link, key order and mode, and makes a backup.

## Improvements in this round

A real 2-part job ran through the First mate, and a fresh code review checked the whole build. What changed because of them:

- **Only this computer may use tb:**
  - tb listens on `127.0.0.1`, and refuses a peer that isn't this Mac.
  - The Host must be local, and an Origin, when sent, must be the board's own.
  - A web page on another site, a DNS rebinding trick, or a cross-site terminal connection gets `403`.
- **Nothing sensitive kept in the browser:** API answers are not cached, the board can't be framed, and it keeps nothing in browser storage or cookies.
- **Pages served safely:** a page must be a real `.html` file with no `..`, and it is served sandboxed.
- **More robust:**
  - `tb waiting` runs your command even when tb is down.
  - Retry never starts Claude twice.
  - A page that can't be saved stops after 3 tries.
  - The RAM check fails safe.
  - Notification processes are cleaned up.
- **Proof:** every rule has a test written before the fix, and each fix was broken on purpose to see its test fail (14 of 14 caught).

## Install

```sh
cd crates/tb/web && npm ci && npm run build && cd -
cargo build -p tb --release
cp target/release/tb ~/.local/bin/tb.new && mv ~/.local/bin/tb.new ~/.local/bin/tb
tb hooks install
tb serve
```

Copy to a new name, then move it into place. On macOS, copying over a running binary keeps the old code signature, and the new one gets killed. `tb serve` listens on `127.0.0.1:7777`. Set `TB_HOME` for the data folder (default `~/.taskboard2`) and `TB_URL` to reach another port.

## CLI

| Command | What it does |
|---|---|
| `tb new <title> [--repo <path>] [--prompt <text>]` | queue a session |
| `tb job --file <job.json>` | queue a job of parallel parts |
| `tb list`, `tb status` | sessions; running, queued, waiting, RAM |
| `tb phase <planning\|working\|reviewing\|final> [--page <html>]` | inside a session: move it |
| `tb waiting [--page <html>] [-- <command>]` | inside a session: mark waiting while the command runs |
| `tb send <id> <text>`, `tb read <id> [--lines N]`, `tb done <id>` | talk to, read, or close a session |
| `tb mate` | start (or show) the First mate |
| `tb open` | open the board in the browser |
| `tb group list\|rename\|merge` | groups (one per repo) |
| `tb hooks install\|uninstall` | add or remove the Claude Code hooks |

## Develop

```sh
cargo test -p tb -- --test-threads=2
cargo clippy -p tb --tests -- -D warnings
cd crates/tb/web && npx vitest run && npx tsc --noEmit
```

`scripts/leak-check` runs before every push (`scripts/install-git-hooks` puts the pre-push hook in place). The product rules are in `docs/prd.md`.
