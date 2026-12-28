# agent-taskboard

**One place to send all your Claude Code work.** Type what you want, or press a button. The board finds the project, starts a real Claude Code session, and calls you only when it needs an answer. Your attention stays on your own work.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/taskboard-dark.svg">
    <img src="docs/media/taskboard-light.svg" width="100%" alt="Animation: you type a prompt without a folder and press Run, the board finds the project and starts it. A button starts a second run. One run asks a question, you answer Yes with one click. On the Board its card moves from Working to Final by itself. You open another card, its real terminal comes up, and you type one more wish. Both results land under Ready to Read, and quiet runs go to sleep and give the RAM back.">
  </picture>
</p>

`tb` is one small Rust program that runs on your own Mac. Every run is a normal Claude Code session in a terminal you can open, read and type into. The terminal way of working stays: you can still open sessions yourself, and the board shows them too.

## What is new

| Before | Now |
|---|---|
| Make a ticket and pick a folder | Type what you want. The board finds the project |
| Write the same prompt again each time | One button, pressed by you or on Repeat |
| Work you start waits in the queue until extra RAM is free | It starts at 12% free RAM. Only automatic work waits longer |
| Your own terminal sessions are a plain list | You see their question and result, and answer from the board |
| Open each session to find its result | Needs You and Ready to Read, on one page |
| The Board shows only tickets | Every agent has one card, also the sessions you opened yourself. The card moves by itself |
| A session opens in a small window with a text field | One large popup with only the terminal. The cursor is already in it |
| Copy the path of a file an agent made, and paste it | The Files button lists them, one click opens each |
| Plan and verdict pages pile up | After 7 days without use only the text stays, and `tb find` searches it |
| Finished sessions keep their RAM | They sleep after 10 quiet minutes and use about 4 MB |
| Free RAM on the screen can be old | It updates by itself every few seconds |
| The model is fixed in the program | Pick model and effort on the board, or with `tb model` |
| Check your prompts by hand after a model update | Prompt Audit reports per project and changes nothing before your yes |
| One more browser tab | Its own full-screen window, with one shortcut (⌥Space) |

Every change with its before, after and proof is in the [changelog](CHANGELOG.md).

## What you can do

### Send work without picking a folder

The line at the bottom of the first screen is always there. Write the prompt and press Run (⌘↵). Two votes look for the project: the words of your earlier prompts, and one short question to Claude Haiku.

- **Both agree:** the run starts. For 4 seconds you can still stop it or pick another project.
- **They don't agree, or the prompt can touch something live:** the board shows the three most likely projects and waits for your pick.

From a terminal it is `tb go "the login page is broken after the update"`.

### Put repeated work on a button

A button is a saved prompt with its project. Press it when you need it, or let it repeat: every few hours or once a day, between two times, on the days you choose.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/repeat-dark.webp">
    <img src="docs/media/repeat-light.webp" width="520" alt="The sheet of the button Shop Report: it runs in Web Shop, repeats every 3 hours from 10:00 until 22:00, Monday to Friday">
  </picture>
</p>

- The next run counts from the latest one, also when you pressed the button yourself.
- Lid closed: nothing starts. Open it, and one run starts, not all the missed ones.
- A button never runs twice at the same time.

### Answer and read in one place

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/home-dark.webp">
  <img src="docs/media/home-light.webp" width="100%" alt="The screen Agents: four agents that need you, most of them with answer buttons, two results, four running agents, two that wait for RAM and one reminder. At the bottom the command line with five buttons">
</picture>

- **Needs You** shows each question. Click an answer or write your own. The Mac plays one sound when something needs you, and no sound for the rest.
- **Ready to Read** shows each finished run with its result in one line. If the run changed code, one click tells it to commit and push.
- **Running** shows what each session does now, its RAM and its time. Sessions you opened yourself in herdr are in the list. The board never stops or moves them.
- **Keys:** `N` opens the next one that needs you, `B` the Board, `/` the command line. In the popup `T` switches Overview and Terminal.

### See every agent on the Board

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/board-dark.webp">
  <img src="docs/media/board-light.webp" width="100%" alt="The Board with the columns Backlog, Planning, Working, Reviewing and Final and one card for each agent. Two cards wait for RAM, four need you, one ticket has three workers, three are finished">
</picture>

Each agent has one card, in the column of its step. The card moves by itself.

| Column | What is in it |
|---|---|
| Backlog | It waits for RAM or for its turn |
| Planning | It asks you or shows a page, and it has changed no project file yet |
| Working | It works |
| Reviewing | A review helper runs, or a page waits for you after changes |
| Final | It is finished and ready to read |

### Open the real session

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/terminal-dark.webp">
  <img src="docs/media/terminal-light.webp" width="100%" alt="The popup of a session with only its live terminal: Claude Code fixed the login page, ran the tests and asks to push">
</picture>

Click a run or a card. A large popup opens with only the terminal, and you can type at once. `Esc` closes it. After you typed or clicked in the terminal, `Esc` goes to Claude, and `Shift Esc` closes the popup.

The second tab, Overview, is the short version: what the agent does or did, with links to its verdict, its plan and its latest page.

**Files** lists the MD, PDF, CSV, DOCX and XLSX files the agent wrote or named in its answer, newest first. MD opens as a readable page and PDF in the browser. The other three open in their Mac app.

You can also open the same session in [herdr](https://herdr.dev). It is one session everywhere, so you can start on the board and go on in your terminal.

### Find old plans and results

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/pages-dark.webp">
  <img src="docs/media/pages-light.webp" width="100%" alt="The screen Pages: a list of plans and verdicts by project, some with only their text left, and one open verdict that is kept for good">
</picture>

**Pages** lists the plan and verdict pages of your sessions. After 7 days without a change or a look, the page file goes. Its text, links and data, your answers and the result stay in the database.

- `tb find "words"` finds them, also when the page is gone.
- **Keep** holds a page for good.
- The first cleanup runs one day after the first start of this version.
- **History** keeps every row. Only the last terminal screen goes after 7 days.

### Check your prompts when a new model comes out

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/audit-dark.webp">
  <img src="docs/media/audit-light.webp" width="100%" alt="The report of a prompt audit: three changes with file and line, nothing is changed yet, and a button to approve">
</picture>

Prompt Audit checks your global rules, and the rules and skills of every project, with Claude Code's `/doctor prompt-audit`. It only reports first. A place changes after you press Approve for that place, and never before.

### Keep it in its own full screen

`mac/install.sh` builds a small window app for the board. It opens in its own full-screen desktop, and ⌥Space jumps to it from any app and back.

## How it works

```mermaid
flowchart LR
  U[You: box, button or tb go] --> T[tb on your Mac]
  C[Repeat] --> T
  T -->|project found, enough RAM| S[Claude Code session in herdr]
  S -->|question| N[Needs You, one sound]
  N -->|your answer| S
  S -->|finished| R[Ready to Read]
  R -->|10 quiet minutes| Z[Asleep, the RAM is free again]
  Z -->|your next message| S
```

- **RAM decides, not a fixed number.** What you start yourself begins while 12% of the RAM is free. Repeats and other automatic work keep more room and wait in a queue. Free RAM is counted the way Activity Monitor does it, every few seconds.
- **Quiet runs sleep.** Ten minutes after a run finished, its Claude closes and gives the RAM back. The conversation is kept, and your next message wakes it.
- **tb learns your projects by itself.** It reads the folders from Claude Code's own history on your Mac. You don't fill in a list.
- **Hooks keep it in step.** `tb hooks install` adds Claude Code hooks, so the board knows when a session works, asks or finishes.

## Rules that keep you safe

- **Only this Mac.** tb listens on `127.0.0.1` and refuses other computers and other websites. It has no login: it is made for one person on their own Mac.
- **A run that started by itself asks first** before it pushes, merges, deploys or publishes.
- **No lost work.** A run asks before it throws away changes in a folder where another session worked in the last hour.
- **Heavy commands wait** while RAM is low. After five minutes the run asks you.
- **Know this before you start:** tb starts Claude Code with `--dangerously-skip-permissions`, so it does not ask for each command. Use it only for projects you trust.

## Before you start

You need these on your Mac. tb uses them, it does not install them for you.

- [ ] **macOS** (13 or newer for the window app), with the Xcode Command Line Tools: `xcode-select --install`.
- [ ] **[Claude Code](https://github.com/anthropics/claude-code)** (the `claude` command), logged in.
- [ ] **[herdr](https://herdr.dev)** ([source](https://github.com/ogulcancelik/herdr)), the terminal workspace that holds each session: `brew install herdr`.
- [ ] **git**.
- [ ] **[Rust](https://rustup.rs)** (stable, edition 2024) to build `tb`.
- [ ] **[Node.js](https://nodejs.org) 20+ and npm** to build the screens. `npx` also runs `lavish-axi` for review pages.
- [ ] **[gitleaks](https://github.com/gitleaks/gitleaks)**, only if you contribute: the check before each push uses it.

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

Then open http://127.0.0.1:7777 (or run `tb open`). For the full-screen window, run `sh mac/install.sh` and open `~/Applications/Taskboard.app`.

- Build the screens first: `cargo build` puts `crates/tb/web/dist` into the program.
- Copy to a new name, then move it into place. On macOS, copying over a running program keeps the old code signature, and the new one gets killed.
- `tb hooks install` adds the hooks to `~/.claude/settings.json` and keeps a backup. `tb hooks uninstall` takes them out.
- Sessions start on Opus 5.6 with effort high. Change it at the bottom left of the board, or with `tb model`.
- `TB_HOME` sets the data folder (default `~/.taskboard2`), `TB_URL` reaches tb on another port.

## Bigger jobs: tickets and the First mate

A run is one prompt. For work that needs a plan, press New on the Board. A ticket moves its own card with `tb phase`. Only you press Done, and then you find it under History.

- **The First mate** plans the ticket on one page and waits for your approval. Then it works in parallel: each part that doesn't touch the files of another part gets its own helper inside the session, at most 4 at once.
- **A part that needs another repo** gets its own session, with its own git worktree and branch `tb/<id>-<title>`.
- **Plan and verdict pages** are linked on the card. After 30 quiet minutes tb keeps a copy and closes the live page.
- **History** keeps every finished session. Resume brings it back with the same conversation.

## Commands

| Command | What it does |
|---|---|
| `tb serve [--port N]`, `tb open` | run the board; open it in the browser |
| `tb go [--in <project>] [--force] <prompt>` | send a run, like the command line on Agents. `--force` starts it although RAM is low |
| `tb model [<model>] [<effort>]` | show or change the model of new sessions |
| `tb new <title> [--repo <path>] [--prompt <text>]` | make a ticket |
| `tb job --file <job.json>` | make a job of parallel parts |
| `tb list`, `tb status` | sessions; running, queued, waiting, RAM |
| `tb send <id> <text>`, `tb read <id> [--lines N]`, `tb done <id>` | talk to, read, or close a session |
| `tb find <words>` | search results, answers and the text of pages, also of pages that are gone |
| `tb priority <id> top\|up\|down` | change the order of the queue |
| `tb stop <id>\|--all`, `tb pause [<id>] ["why"]`, `tb resume <id>\|--all ["message"]` | free the RAM and go on later; `tb resume <id>` on a Done ticket brings it back from History |
| `tb remind "text" [--due YYYY-MM-DD\|tomorrow]` | a reminder on Agents |
| `tb mate` | start (or show) the read-only helper that answers questions about your sessions |
| `tb group list\|rename\|merge\|delete` | groups of repos |
| `tb hooks install\|uninstall` | add or remove the Claude Code hooks |
| `tb phase <planning\|working\|reviewing\|final> [--page <html>]` | inside a session: move its card |
| `tb waiting [--page <html>] [-- <command>]` | inside a session: mark it waiting while the command runs |
| `tb title "text"`, `tb eta HH:MM` | inside a session: name the card, set a finish time |
| `tb update "text"`, `tb next "Ticket \| why"` | First mate only: a note on the card, the tickets that wait |

## Skills

Sessions are plain Claude Code, so they use the skills you have in `~/.claude/skills`. tb itself asks for two, and only for tickets:

| Skill | Used for | Where to get it |
|---|---|---|
| `firstmate` | planning a ticket, splitting it and steering the parts | in this repo: [`skills/firstmate`](skills/firstmate/SKILL.md). Written by me; more of my skills are in [ig-skills](https://github.com/irfanguvian/ig-skills) |
| `lavish` | plan and verdict pages you can comment on | by Kun Chen: [kunchenguid/lavish-axi](https://github.com/kunchenguid/lavish-axi) |

## From v1 to v2

| | v1 (Node) | v2 (Rust) |
|---|---|---|
| Sessions | headless `claude -p` runs, output read from logs | real Claude Code sessions you can watch and type into |
| Engine | a daemon with fixed phases and gates, about 64,000 lines with tests and scripts | one program: about 18,400 lines of Rust and 6,700 of React, with 19,500 lines of tests |
| RAM of the board | about 58 MB | about 14 MB |
| How work starts | write a ticket | type, press a button, or let it repeat |

## Develop

```sh
cargo fmt -p tb --check
cargo clippy -p tb --tests -- -D warnings
cargo test -p tb -- --test-threads=2
cd crates/tb/web && npx tsc --noEmit && npx vitest run
```

- The tests use a fake herdr, so no real terminal and no `claude` session starts.
- Tests are written first and fail before the code is there. The code was also broken on purpose in 160 places: the tests catch all 160.
- `scripts/install-git-hooks` adds a check before each push. It runs `scripts/leak-check`: gitleaks plus your own list of words that must never be pushed, one per line, in `~/.taskboard/leak-denylist.txt` (or `TB_DENYLIST`).
- The product rules are in `docs/prd.md`, the look in `design/DESIGN.md`.
- Every project, name and number in the pictures is made up.
