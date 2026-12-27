# DESIGN.md

How agent-taskboard looks, moves and talks. Read it before any change to the UI or to a text in the UI. Where it disagrees with your habits, follow this file.

**The idea in one sentence:** a quiet tool made of text, lines and one color. The color is orange and it means one thing: an agent waits for you.

- Tokens and shared parts are in `design/foundation.css`. Import it, never copy values out of it.
- `design/reference-app.html` shows every screen with made-up data. Match it.
- Use the tokens, sizes and parts below. Never invent a color, a font size, a radius or a shadow.
- Go through the checklist at the end before you call a screen done.

---

## 1. Principles

1. **The agents are the content.** Side bar, lines and buttons are thin and grey. The loudest thing on a screen is what an agent says.
2. **Orange is your turn.** Nothing else is orange: no brand area, no link, no hover, no chart.
3. **State has a shape, a word and a color.** Never color alone.
4. **One list, one height.** Everything that runs is a row of 34 px. A row that asks you something is 42 px, so it stands out by size before color.
5. **The terminal is the truth.** The popup shows the real terminal and nothing below it. You type to Claude there, not into a second field.
6. **Every agent has a place.** What you started, what you opened yourself and every ticket is on the Board one time, in the column of its step.
7. **Speed is part of the look.** A change that makes a screen slower to open or to redraw does not go in. Measure before and after.
8. **Take away first.** One filled button per view. If removing a thing loses nothing, remove it.

---

## 2. Color

Real greys, one ink, one orange, green and red for results. Each token has a light and a dark value, dark mode is drawn, not inverted.

| Token | Light | Dark | Use |
|---|---|---|---|
| `--canvas` | #f3f3f2 | #0c0c0c | side bar, frame |
| `--surface` | #ffffff | #131313 | work area, cards, fields |
| `--surface-raised` | #ffffff | #1c1c1c | menus and sheets |
| `--hover` | #f6f6f5 | #1b1b1b | row or button under the pointer |
| `--fill` | #e8e8e6 | #2a2a2a | chosen row, chosen tab |
| `--line` | #e8e8e6 | #242424 | hairlines between things |
| `--line-strong` | #d2d2cf | #3b3b3b | edge of a control or a card |
| `--fg` | #151515 | #ededec | text |
| `--fg-muted` | #565654 | #a6a6a3 | second text |
| `--fg-subtle` | #6e6e6b | #8c8c89 | quiet text, numbers, times |
| `--ink`, `--on-ink` | #151515, #ffffff | #ededec, #131313 | the one filled button, toasts |
| `--turn` | #ee5a00 | #ff7d26 | your turn, as a shape |
| `--turn-fg` | #b04100 | #ff9c57 | your turn, as text |
| `--ok` | #147a3c | #54c481 | PASS and DONE |
| `--danger` | #bf2a1e | #ff8074 | FAIL, BLOCKED, errors, delete |

- Every text color has at least 4.5:1 on every background it is used on, also on a chosen row.
- Regions are separated by background first, then by a line. Never a line and a shadow on the same box.
- The user's choice of light or dark (`data-theme` on `<html>`) wins over the system.

---

## 3. Type

The system font of the Mac, no download. The mono font only for what comes from a terminal: live lines, ids, files, commands, and the name of the product.

| Size, line, weight | Class | Use |
|---|---|---|
| 16 / 24, 400 | command line | the words for an agent |
| 15 / 20, 600 | `.t-title`, `.sheet-title` | screen title, popup title, sheet title |
| 13 / 18, 600 | `.t-headline` | group and column names |
| 13 / 18, 500 | buttons, tabs, row titles | anything you press |
| 13 / 18, 400 | default | everything you read |
| 12 / 16, 400 | `.t-small` | second line of a card, side bar notes |
| 12 / 18, 400 mono | `.mono`, `code` | live lines, ids |

- Weights are 400, 500 and 600. Order comes from weight and grey, not from size.
- Numbers that change or stand in a column use `.num`.
- Text that can be long is cut in one line with `.cut` and has its full text as `title`. A question is never cut in the popup.

---

## 4. Space and shape

- Steps of space: 4, 8, 12, 20.
- Heights: 28 px for controls (`--ctl`), 34 px for rows (`--row`), 42 px for a row that asks, 52 px for the head of a screen or the popup.
- Corners: 6 px for controls and rows (`--r-sm`), 8 px for cards, menus and the popup (`--r-md`), 12 px for small sheets (`--r-lg`). No capsules.
- Shadows only on what floats: menu, small sheet, popup.
- On a touch screen controls are 40 px and rows 44 px, the tokens do it.
- On a wide screen lists and tables stop at 1400 px and sit in the middle (`--side` in `shell.css`). Board and Pages use the full width.

---

## 5. Mark, states and icons

**Mark:** three bars that hang from one line, a small board. The middle bar turns orange while somebody waits for you (`Mark` in `icons.tsx`). The app icon is the same mark on ink.

**States** (`Glyph`), all made of blocks on a 16 px grid:

| Look | Shape | Meaning |
|---|---|---|
| needs | speech block, orange | it asks you, or it could not go on without you |
| working | the three bars of the mark | works now; the bars step once per real action, never by a timer |
| ready | tick, green | finished, not read yet |
| failed | cross, red | FAIL, BLOCKED, or it did not start |
| queued | three short bars, grey | waits for RAM or for its turn |
| paused | two bars, grey | you paused it |
| stopped | block, grey | you stopped it |
| asleep, idle | one flat line, grey | finished or quiet, its RAM is free again |

**Steps** (`PhaseBar`): four small blocks, planning, working, reviewing, final. Passed is grey, now is ink, waits for you is orange, finished is green.

**Icons:** lucide paths in `icons.tsx`, stroke 1.9 at 16 px with square ends, so they match the blocks. Only in the side bar and on tools. Not on every button, never in a colored circle.

---

## 6. Screens

```mermaid
flowchart LR
  subgraph Board
    B[Backlog<br>waits for RAM or its turn] --> W[Working]
    W -- asks or shows a page,<br>no project file changed yet --> P[Planning]
    P -- you answer --> W
    W -- a reviewer starts, or a page<br>waits after the changes --> R[Reviewing]
    R --> F[Final<br>finished, ready to read]
    W --> F
  end
  C[Command line] -- Run --> W
  F -- Done --> H[History]
  F -- you write again --> W
  H -- after 7 days --> T[Context only]
```

- **Side bar, 220 px:** mark and name, "2 need you, 4 running" (press it for the next one), the screens, the projects with a number when something happens there, RAM as 20 blocks, the model, light or dark.
- **Agents, the first screen:** one list in groups: Needs You, Ready to Read, Running, Queued, Reminders. A group without rows is not there. An answer is given on the row. The command line stays at the bottom edge with the saved prompts under it, and the list scrolls above it. What the command line has to say, and its list of commands, opens upward, so the line never moves while you type.
- **Board:** five columns, one card per agent. Inside a column the one that needs you is first.
- **Popup:** comes from the bottom, 1280 px wide, 90% high. Head of 52 px with state, title, tabs and tools. Below it only the terminal, with the cursor in it. Parts of a ticket are a thin row above the terminal; on Overview they are a list at the left. Overview is only a summary: the result or the goal, and at the right the links to the newest verdict, the newest plan and the latest page. RAM and start time of a ticket are in Details.
- **Pages:** a list and the page. After 7 days without use a page goes and its text stays: say so in the row and before it happens, and offer Keep.
- **History:** Last 7 Days, then Older, Context Only.
- **Projects, Prompt Audit:** one table each.

**Keys:** `N` next agent that needs you, `B` Board, `/` command line, `T` Overview and Terminal in the popup, `⌘↵` run, `Esc` close. In the terminal every key belongs to Claude: `Esc` closes the popup only until you typed or clicked there, `⇧Esc` always closes it.

---

## 7. Parts

All in `design/foundation.css`. A screen's own CSS only places them (`crates/tb/web/src/styles/`, one file per part of the app).

| Part | Class | Rule |
|---|---|---|
| Button | `.btn` | outline, Title Case, says what happens |
| Main button | `.btn-primary` | ink, one per view |
| Quiet button | `.btn-quiet` | no edge, for the least important action |
| Delete | `.btn-danger` | red words, asks once before it deletes |
| Tool | `.icon-btn` | icon with `aria-label` and `title` |
| Key | `kbd` | on the button it presses |
| Tabs | `.tabs` | `aria-selected` or `aria-pressed` marks the chosen one |
| Field | `.input`, `.field` | label above, one red line below when it is wrong |
| Switch, check box | `.switch`, `.check` | on is ink |
| State in a table | `.state[data-state]` | small block and a word |
| Result word | `.word[data-word]` | PASS, DONE, FAIL, BLOCKED |
| Table | `.table` | header in quiet text, hairlines, no box around it |
| Menu | `.menu`, `.menu-item` | 28 px rows |
| Small sheet | `.sheet` | 460 px, for one question or one form |
| Toast | `.toast` | at most five words, 2 seconds, never for an error |
| Empty | `.empty` | one sentence: what will be here |
| Loading | `.skel`, `.spin` | grey blocks the first time, a small ring later |

---

## 8. Motion

- The popup moves up 24 px in 160 ms. A switch slides in 120 ms. Nothing else moves by itself.
- The working bars step when the agent did something. No pulse, no shimmer, no counting numbers, no hover lift.
- With reduced motion everything stands still.

---

## 9. Words

- Short and plain. Say what happened and what to do: "Could not load the pages. Try again."
- Buttons, tabs, groups and column heads in Title Case. Everything that is a sentence in sentence case with a period.
- Talk to the person: "3 need you", not "3 items pending".
- Buttons are verbs: "Delete 2", "Start Again", "Open in herdr". Never "Yes" and "No" from the board itself. The words of an agent stay as they are.
- No exclamation marks, no emoji, no "please" or "oops", no dash as punctuation, no advertising words.
- Made-up data in tests, pictures and examples: shop, harbor, northwind.

---

## 10. For everyone

- Everything works with the keyboard in a sensible order, the focus ring is always visible.
- A popup keeps the focus inside, `Esc` closes it and the focus goes back to where it was.
- Icons that are a button and shapes that are a state have a name for screen readers.
- `prefers-reduced-motion`, `prefers-contrast` and a coarse pointer are handled in the foundation. Keep it that way.

---

## 11. Never

- A second accent, a gradient, a glow, glass, a colored background behind a section.
- Pills, capsules, badges, icons in circles, cards inside cards, a shadow on a card.
- A wall of numbers. A number stands next to the thing it counts.
- Capital letters for a whole label, weights above 600, a font from the network.
- A state shown only by color. Orange for anything but "your turn".
- A second place to type to an agent while its terminal is open.
- `innerHTML`, styles or scripts from another host: the page has a strict content policy.

---

## 12. Before you ship

1. Half close your eyes: what needs you is the first thing you see.
2. Count the filled buttons: one per view.
3. Only tokens: no own color, size, radius or shadow.
4. Every state is there: loading, empty, error, long text, a very long title.
5. Light and dark, 1680 px and 2560 px wide, and a window of 900 px.
6. Keyboard only: reach it, use it, leave it.
7. Measure: time to open, time to redraw, size of the JavaScript and the CSS. Not worse than before.
8. Take one thing away. If nothing is lost, leave it out.
