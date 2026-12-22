# Taskboard v2 PRD

One local board for many parallel Claude Code sessions. The work is plain Claude Code. The board starts, tracks and links the sessions; a first mate agent splits work and reports status. Engine: one Rust binary `tb`.

```mermaid
flowchart LR
  U[You] -->|job| M[First mate session]
  M -->|split on a lavish page, you approve once| U
  M -->|tb new per part| T[tb serve]
  T -->|worktree + claude pane| H[herdr]
  H --> S1[session part 1]
  H --> S2[session part 2]
  S1 -->|hooks, tb phase, tb waiting| T
  S2 -->|hooks, tb phase, tb waiting| T
  T -->|board, live terminal| B[Browser]
  T --> D[(SQLite)]
```

## Rules

| Id | Rule | Done when |
|---|---|---|
| R1 | Same as Claude Code | Every session is an interactive `claude --dangerously-skip-permissions` in a herdr pane. Start, resume and copy text all use the flag. No `-p`. |
| R2 | One flow for all work | No ticket kinds. Only the scope differs. |
| R3 | Board | Columns Backlog, Planning, Working, Reviewing, Final, Done. A card is a session: title, group, live state, job. |
| R4 | Detail below the board | Click a card: an interactive terminal of the real session (type, answer, Esc, paste), phase steps, session id, branch, scope, page links, copy text for `herdr agent focus` and `claude --resume`. |
| R5 | First mate | A button starts the orchestrator session. It summarises all sessions, splits a job into scoped parts on one lavish page, and after one approval starts one session per part. |
| R6 | First mate manages | Sends messages into sessions, reports parts that reach Final, writes one job verdict. |
| R7 | Ping | A session waiting on you (blocked in herdr, or `tb waiting`) gives a Mac notification and sound, an orange card and group, and a count in the tab title. It clears when you answer. |
| R8 | History | Done sessions keep their Claude session ids and resume text. |
| R9 | Local | Binds 127.0.0.1 only. No login. |
| R10 | Rust | `tb serve`: HTTP, SSE, WebSocket terminal, SQLite, herdr adapter, hook intake. Idle RAM under 10 MB. |
| R11 | Groups | Left rail of groups (a name and one or more repo folders, one per repo by default) with running and waiting counts. Rename and merge. |
| R12 | Final and Done | Final is a lavish verdict with verification evidence. Done is pressed by you. Commit and push only on your word. |
| R13 | Lavish pages | Plan and verdict pages are lavish. A page idle for 30 minutes is exported to a saved copy and its lavish session is ended. Links open the saved copy after that. |
| R14 | Privacy | The repo holds no machine data, settings or credentials. Tests use made-up paths. |
| R15 | RAM queue | A session starts only when free memory stays at least 12% after about 500 MB for the new session. There is no limit on the number of sessions. Otherwise it waits as Queued and starts on its own when memory frees. |

## Session phases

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

Reminders, calendar line, headless runs, review/QA gate engine, lanes, evals, drills, health metrics, auto deploy, sandbox, guard hooks, auth.
