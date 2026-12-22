# agent-taskboard

A local board for running many Claude Code sessions in parallel on one Mac.

<p align="center"><img src="docs/media/agent-taskboard.svg" alt="Animation: you give the First mate one job, it splits the job into parts, you approve once, and each part runs as its own Claude Code session in a herdr pane while its card moves from Backlog to Final" width="100%"></p>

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

## Before you start

You need these on your Mac. tb only runs them; it does not install them for you.

- [ ] **macOS.** tb reads free RAM with `sysctl` and `vm_stat`, plays alerts with `afplay`, and opens pages with `open`.
- [ ] **[Claude Code](https://github.com/anthropics/claude-code)** (the `claude` CLI), logged in. Every session is a real `claude`.
- [ ] **[herdr](https://herdr.dev)** ([source](https://github.com/ogulcancelik/herdr)), the terminal workspace that holds each session's pane: `brew install herdr`.
- [ ] **git.** Each part gets its own worktree and `tb/<id>-<title>` branch.
- [ ] **[Rust](https://rustup.rs)** (stable, edition 2024) to build `tb`.
- [ ] **[Node.js](https://nodejs.org) 20+ and npm** to build the board UI. `npx` also runs `lavish-axi` for review pages.
- [ ] **[lavish-axi](https://github.com/kunchenguid/lavish-axi)** (optional, run through `npx`): the plan and verdict pages that the First mate shows you.
- [ ] **[gitleaks](https://github.com/gitleaks/gitleaks)** (only if you contribute): the pre-push leak gate uses it.

## Skills

Sessions are plain Claude Code, so they use whatever skills you have in `~/.claude/skills`. tb itself asks for two:

| Skill | Used for | Where to get it |
|---|---|---|
| `firstmate` | the First mate's orchestrator and read-only helper modes | in this repo: [`skills/firstmate`](skills/firstmate/SKILL.md). Copy it: `cp -R skills/firstmate ~/.claude/skills/`. Written by me; more of my skills are in [ig-skills](https://github.com/irfanguvian/ig-skills). |
| `lavish` | plan and verdict pages you can comment on | by Kun Chen: [kunchenguid/lavish-axi](https://github.com/kunchenguid/lavish-axi) |

## What we built

Taskboard v2 is a rebuild of v1 from scratch.
- **v1** was a Node daemon. It ran headless `claude -p` jobs through a fixed pipeline of phases, gates and recovery scripts.
- **v2** drops that machinery. The work is plain Claude Code that you can see and steer, and the board only starts, tracks and links the sessions.

| | v1 (Node) | v2 (Rust) |
|---|---|---|
| Sessions | headless `claude -p` runs, output read from logs | interactive `claude` in herdr panes; watch and type in the browser |
| Engine | Node daemon, about 64 000 lines incl. tests and scripts | one Rust binary: about 8 100 lines of code, 8 700 of tests; React UI about 3 200 |
| Memory at idle | about 58 MB (measured on v1's daemon) | about 4 MB (measured at v2.0: 3.9 MB RSS under launchd) |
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
- **Safe queue:** tb starts the next session only while free RAM stays above 12% after about 500 MB for each session that starts. Heavy test runs are not counted: run them one at a time if your Mac is small. Free RAM is counted like Activity Monitor (app, wired and compressed memory), and each session's RAM is its real footprint. A queued card says why it waits ("needs 19%, free 15%"). A ticket you resume by hand starts as soon as free RAM is above 12%. The First mate never takes a slot and goes first.
- **Start that just works:** tb makes the worktree, starts Claude, answers the folder trust dialog, and sends the first prompt. A new pane that isn't ready yet is tried again; Retry reuses the worktree.
- **Waiting you can't miss:** a session is marked waiting when it asks you something, when Claude Code sends a notification, when herdr sees it blocked, or while `tb waiting -- <command>` runs. The card turns orange, the tab title counts waiting sessions, and the Mac plays one sound per change.
- **Pages kept:** a plan or verdict page named with `--page` is linked on the card. After 30 idle minutes tb saves a copy and closes the live page; the saved copy is still served.
- **History:** Done sessions stay listed with their resume command. Resume (or `tb resume <id>`) brings a Done ticket back to the board and continues the same Claude conversation.
- **Opened by hand, still tracked:** if you run `claude --resume` for a ticket in your own herdr pane, tb links that pane to the ticket. Closing it closes only that pane, never a workspace you share with other panes.
- **Easy to find:** each card shows its ticket number, and the herdr workspace, pane and agent carry the ticket name.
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
git clone https://github.com/irfanguvian/agent-taskboard.git && cd agent-taskboard
cd crates/tb/web && npm ci && npm run build && cd -
cargo build -p tb --release
mkdir -p ~/.local/bin
cp target/release/tb ~/.local/bin/tb.new && mv ~/.local/bin/tb.new ~/.local/bin/tb
cp -R skills/firstmate ~/.claude/skills/
tb hooks install
tb serve
```

Then open http://127.0.0.1:7777 (or run `tb open`).

- Build the UI first: `cargo build` embeds `crates/tb/web/dist` into the binary.
- Copy to a new name, then move it into place. On macOS, copying over a running binary keeps the old code signature, and the new one gets killed.
- `tb hooks install` adds the hooks to `~/.claude/settings.json` and keeps a backup. `tb hooks uninstall` takes them out.
- `TB_HOME` sets the data folder (default `~/.taskboard2`), `TB_URL` reaches tb on another port.
- Every session starts on `claude-opus-5-6` with effort high. Set `TB_MODEL` for `tb serve` to use another model.
- tb listens on `127.0.0.1` only and refuses any other computer. It has no login: it is made for one person on their own Mac.

## CLI

| Command | What it does |
|---|---|
| `tb serve [--port N]`, `tb open` | run the board; open it in the browser |
| `tb new <title> [--repo <path>] [--prompt <text>]` | queue a session |
| `tb job --file <job.json>` | queue a job of parallel parts |
| `tb list`, `tb status` | sessions; running, queued, waiting, RAM |
| `tb send <id> <text>`, `tb read <id> [--lines N]`, `tb done <id>` | talk to, read, or close a session |
| `tb priority <id> top\|up\|down` | reorder the queue |
| `tb stop <id>\|--all`, `tb pause [<id>] ["why"]`, `tb resume <id>\|--all ["message"]` | free a slot and come back later; `tb resume <id>` on a Done ticket brings it back from History |
| `tb remind "text" [--due YYYY-MM-DD\|tomorrow]` | a reminder on the board |
| `tb mate` | start (or show) the First mate |
| `tb group list\|rename\|merge\|delete` | groups (one per repo) |
| `tb hooks install\|uninstall` | add or remove the Claude Code hooks |
| `tb phase <planning\|working\|reviewing\|final> [--page <html>]` | inside a session: move its card |
| `tb waiting [--page <html>] [-- <command>]` | inside a session: mark waiting while the command runs |
| `tb title "text"`, `tb eta HH:MM` | inside a session: name the card, set a finish time |
| `tb update "text"`, `tb next "Ticket \| why"` | First mate only: a note on the board, the tickets that wait |

## Develop

```sh
cargo fmt -p tb --check
cargo clippy -p tb --tests -- -D warnings
cargo test -p tb -- --test-threads=2
cd crates/tb/web && npx tsc --noEmit && npx vitest run
```

- The tests use a fake herdr, so no real herdr pane or `claude` session starts.
- `scripts/install-git-hooks` puts a pre-push hook in place. It runs `scripts/leak-check`: gitleaks plus your own list of words that must never be pushed, one per line, in `~/.taskboard/leak-denylist.txt` (or `TB_DENYLIST`).
- The product rules are in `docs/prd.md`, the UI rules in `design/DESIGN.md`.
