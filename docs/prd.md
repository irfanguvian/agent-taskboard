# Taskboard PRD

One local place to send, steer and read all Claude Code work. The work is plain Claude Code. The board finds the project, starts the session, watches the RAM and calls you only for an answer. Engine: one Rust binary `tb`.

```mermaid
flowchart LR
  U[You: box, button or tb go] -->|run| T[tb serve]
  U -->|ticket| M[First mate session]
  M -->|plan on one page, you approve once| U
  M -->|tb job, a part that needs its own session| T
  C[Repeat] --> T
  T -->|claude in a pane| H[herdr]
  H --> S[sessions]
  S -->|hooks, tb phase, tb waiting| T
  T -->|Agents, Board, live terminal| B[Browser or window app]
  T --> D[(SQLite)]
```

## Two kinds of work

- **Run:** one prompt from the box, a button, Repeat or `tb go`. It works in the project folder and ends with its result under Ready to Read.
- **Ticket:** planned work on the board, with its own worktree, pages and verdict.

## Rules

| Id | Rule | Done when |
|---|---|---|
| R1 | Same as Claude Code | Every session is an interactive `claude --dangerously-skip-permissions` in a herdr pane. Start, resume and copy text all use the flag. The only `claude -p` call is the small question that helps to find a project: no tools, no saved session. |
| R2 | Send without a folder | The box at the bottom of Agents, a button and `tb go` start a run. Two votes find the project: words of earlier prompts, and one small model call. Both agree: it starts, and for 4 seconds you can stop or move it. Else, or when the prompt can touch something live, the board shows three projects and waits. |
| R3 | Buttons and Repeat | A button is a prompt and a project. Repeat counts from the latest run, inside the chosen hours and days. A closed lid starts nothing, and opening it starts one run at most. Never twice at the same time. |
| R4 | Agents | Needs You (question with answers), Ready to Read (one line per result), Running (what it does, RAM, time), Reminders. |
| R5 | herdr stays the same | Sessions opened by hand in herdr show on Agents, and you can answer them from there. The board never stops, moves or closes them. |
| R6 | Ping | One notification and sound when a session needs an answer, with a number on Agents and in the tab title. It clears when you answer. A finished run makes no sound. |
| R7 | Open the real session | Click a run or a card: the live terminal of the real session (type, answer, Esc, paste). Overview is only a summary with links to its verdict, its plan and its latest page. A ticket also has copy text for `herdr agent focus` and `claude --resume`. |
| R8 | RAM queue | No limit on the number of sessions. What you start by hand needs 12% free RAM. Repeat, an audit and work started by another session also keep about 500 MB for each session that is starting, or wait as Queued and start on their own. While RAM is short, one ticket made by hand starts per minute. |
| R9 | Sleep | A finished run closes after 10 quiet minutes and keeps its conversation. Your next message wakes it. |
| R10 | Asks first | A run that started by itself asks before it pushes, merges, deploys or publishes. Any run asks before it throws away changes in a folder where another session worked in the last hour. Heavy commands wait while RAM is low, and ask after 5 minutes. |
| R11 | Prompt Audit | `/doctor prompt-audit` over the global rules and each project, two at a time. It only reports. A place changes after your yes for that place. |
| R12 | Board | Columns Backlog, Planning, Working, Reviewing, Final, Done. A card is a ticket: title, group, live state, workers. The board puts a ticket into the group of its repo folder by itself. A group holds one or more repo folders; `tb group` renames, merges and deletes them. |
| R13 | First mate | A ticket starts with a First mate. It plans on one lavish page and, after one approval, works in parallel: each part gets a subagent inside its session, at most 4 at once on the whole machine. A part that needs another repo or its own session becomes a worker. It steers the parts and writes one verdict. |
| R14 | Final and Done | Final is a lavish verdict with evidence. Done is pressed by you. Commit and push only on your word. |
| R15 | Lavish pages | A page idle for 30 minutes is saved as a copy and its live page is closed. Links open the saved copy after that. |
| R16 | History | Done sessions keep their Claude session ids. Resume brings them back with the same conversation. |
| R17 | Model | New sessions use one model and effort, changed on the board or with `tb model`. |
| R18 | Own window | A small Mac app shows the board in its own full-screen desktop. ⌥Space jumps to it and back. |
| R19 | Local | Binds 127.0.0.1 only. No login. |
| R20 | Privacy | The repo holds no machine data, settings or credentials. Tests and pictures use made-up names and paths. |
| R21 | One card per agent | Every agent has one card on the Board, in the column of its step: Backlog, Planning, Working, Reviewing or Final. The card moves by itself. Sessions opened by hand have one too. |
| R22 | Old pages | After 7 days without use a page keeps only its text, links and data, your answers and its result. `tb find` searches them. |

## Ticket phases

```mermaid
flowchart LR
  Q[Backlog / Queued] -->|RAM ok| P[Planning]
  P --> W[Working]
  W --> R[Reviewing]
  R -->|fixes| W
  R --> F[Final: verdict]
  F -->|you press Done| D[Done]
```

## Not in v2

Calendar line, headless work runs, review/QA gate engine, lanes, evals, drills, health metrics, auto deploy, sandbox, auth.
