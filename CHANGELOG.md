# What changed and what got better

One row per change, newest first. **Proof** says how it was measured or tested.

## 28 December 2026

### Fixed

| Problem | Why it happened | Before | Now | Proof |
|---|---|---|---|---|
| The board got stuck with "too many open files" | A closed terminal still had output that nobody read, so macOS did not let its program end | 12 open files and 6 stuck programs left behind after 10 terminals | 0 and 0 | 10 terminals opened and closed on the old and the new program |
| Free RAM fell to 0% for a moment, and no run could start | The board had no files left to ask macOS, and showed "no answer" as 0 | jumped between the real number and 0 | keeps the last real number for up to 60 seconds | a test that takes all open files away |
| The RAM of an agent was too high | Compressed memory was counted at its full size | all programs together: 2.7 times what macOS reports | 1.3 times | all running programs added up, next to the number of macOS |
| A drag over the terminal selected nothing | herdr takes the mouse | no way to copy | drag to copy, a double click copies a word | three automatic tests |

### New

| What | Before | Now | Proof |
|---|---|---|---|
| **Files** button in the popup of an agent | copy the path from the answer and paste it | one click opens the file. MD is a readable page, PDF opens in the browser, CSV, DOCX and XLSX in their Mac app | a real agent: the button counted the new file 0.06 seconds after the answer |
| This list | read the commits | one row per change | |

## 27 December 2026

| What | Before | Now |
|---|---|---|
| One card for every agent | the Board showed only tickets | also the sessions you opened yourself, and the card moves by itself |
| Large popup with only the terminal | a small window with a text field | the cursor is already in the terminal, and Overview is a short summary with links to the verdict, the plan and the latest page |
| Old pages | piled up | after 7 days without use only the text stays, and `tb find` searches it |
| Tickets | one after the other | parts that do not touch each other run at the same time |

## 25 December 2026

| What | Before | Now |
|---|---|---|
| Send work | make a ticket and pick a folder | type what you want, the board finds the project |
| Repeated work | write the prompt again | one button, pressed by you or on Repeat |
| Finished sessions | kept their RAM | sleep after 10 quiet minutes and use about 4 MB |
| Work you start | waited until extra RAM was free | starts at 12% free RAM |
| Prompts after a model update | checked by hand | Prompt Audit reports first and changes nothing before your yes |
| The board | one more browser tab | its own full-screen window (⌥Space) |

## 22 December 2026

| What | Before | Now |
|---|---|---|
| A Done ticket | closed for good | Resume brings it back from History |
| A session opened by hand for a ticket | not linked | linked to its ticket |
| Free RAM | a rough system level | app, wired and compressed memory |

## 12 December 2026

Version 2.1: orchestrator cards, pause and resume, priority, finish time, reminders and a list of saved pages.

## 7 December 2026

Version 2: one Rust program with real Claude Code sessions replaces the Node version. The board itself went from about 58 MB to about 14 MB of RAM.
