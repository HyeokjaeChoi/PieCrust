# Performance: limits, and the numbers before and after

Run on January 2, 2027, from 21:19 to 21:28 on one machine: Apple M2 Pro (8 fast and 4 slow cores), 32 GB, macOS 27.2.1, Rust 1.100.1. "Before" is c2ce9b85, "after" is 4ddbdae9. Both were built with the profile `measure`, which optimizes as the release does, and ran in turns, three rounds each. A number is the median, with the spread of the rounds behind it. The soft limit of open files was 256, as for a program that Finder starts, unless the line says otherwise. Linux and WSL2 were not measured.

The load was 2.2 at the start and 3 to 6 later, most of it from the measured programs. Beside them, single samples showed `fseventsd` (40 and 98 % of a core), `mds_stores` (up to 24 %), a language server and OrbStack (18 % each).

What came after 4ddbdae9 was not measured again. It changes how a request waits for money ([ADR 0015](../adr/0015-cost-limit.md)), and tests.

`scripts/measure.sh` prints these lines again. They are evidence of one machine and no gate. What a pull request may not undo is held by the `budget_` tests, which count work and not time.

Some commit messages give other numbers. Those come from builds without optimization between crates and from a busier machine. Where they differ, this page counts.

## What the limits are

| Path | Limit | How it is calculated |
|---|---|---|
| A frame | 8.3 ms | One second by 120 frames. |
| What feels immediate | 100 ms | Plan, 7.4. |
| A piece of an answer | the same work in a conversation of any length | Only the open end of the conversation is new. |
| Search of 400 sessions, 119 MB | some 1 ms | Reading from the cache of the system at about 10 GB/s on each of 12 cores. This is an estimate and was not measured. |
| Hash of the program, 15 MB | 0.6 ms | One core takes 4.6 ms, so eight take an eighth. |
| git at the start of a session | one git after another where each needs the last | A git outside takes 6 to 9 ms, one in its own sandbox 29 ms. |
| The proxy's tunnel | half of loopback, 4.4 GB/s | Each byte crosses loopback twice. |
| A record before something is sent | 2.9 ms | One `F_FULLFSYNC` of this disk, median of 60, at a load of 10. |

## Streaming and scrolling

Near the limit before this work. Little was changed.

| | Before | After | Limit |
|---|---|---|---|
| GUI, a piece to its frame, 99 items | 1.07 ms (1.02 to 1.07) | 1.03 ms (1.00 to 1.04) | 8.3 ms |
| the same, 999 items | 0.99 ms (0.98 to 1.00) | 1.03 ms (1.03 to 1.03) |  |
| the same, 9,999 items | 1.00 ms (1.00 to 1.01) | 1.03 ms (0.98 to 1.03) |  |
| the same, open answer of 200 KB | 1.23 ms (1.22 to 1.32) | 1.23 ms (1.16 to 1.26) |  |
| Allocations for a piece in the GUI, 99 / 9,999 items | 1518 / 1511 | 1570 / 1563 | the same |
| GUI, a frame while scrolling, 9,999 items | 0.67 ms (0.66 to 0.68) | 0.84 ms (0.72 to 0.90) | 8.3 ms |
| GUI, a key to its frame, 9,999 items | 0.50 ms (0.50 to 0.50) | 0.51 ms (0.48 to 0.52) | 8.3 ms |
| GUI, a frame without a change | 0.0042 ms (0.0041 to 0.0043) | 0.0040 ms (0.0039 to 0.0043) |  |
| TUI, a piece to its frame, 99 items | 0.16 ms (0.16 to 0.17) | 0.16 ms (0.16 to 0.17) | 8.3 ms |
| the same, 60,000 items | 0.17 ms (0.17 to 0.17) | 0.17 ms (0.17 to 0.17) |  |
| Allocations for a piece in the TUI, 99 / 60,000 items | 11 / 11 | 11 / 11 | the same |
| TUI, page up, 60,000 items | 0.18 ms (0.18 to 0.18) | 0.17 ms (0.17 to 0.17) | 8.3 ms |
| A line of pi to an event in the UI | 0.0020 ms (0.0020 to 0.0020) | 0.0020 ms (0.0019 to 0.0020) |  |
| GUI, diff of 1 MiB: first frame | 26.4 ms (26.4 to 26.6) | 26.8 ms (26.5 to 27.2) | 100 ms |
| the same, while scrolling | 1.71 ms (1.69 to 1.71) | 1.68 ms (1.66 to 1.70) | 8.3 ms |
| TUI, diff of 1 MiB: first frame | 6.14 ms (6.04 to 6.20) | 5.94 ms (5.81 to 5.99) | 100 ms |
| the same, page down | 0.96 ms (0.94 to 0.97) | 0.97 ms (0.97 to 0.97) | 8.3 ms |
| Plain text made safe, English | 222 MB/s (221 to 223) | 710 MB/s (709 to 713) |  |
| the same, Hangul | 285 MB/s (284 to 286) | 1,322 MB/s (1,275 to 1,326) |  |
| the same, other letters | 212 MB/s (212 to 215) | 235 MB/s (235 to 235) |  |

- The work for a piece does not grow with the conversation, in time or in allocations. That held before.
- Away from the end, the TUI walked past every item before the one on the screen. Now the transcript begins at any item.
- Text from inside is made safe in each process that shows it. Plain runs are now copied as a whole.
- 1 MiB is the longest diff that a session sends.
- A frame while scrolling in the GUI got slower, by 0.2 ms at 999 and 9,999 items. The other fill of the list, below, explains a part: in one build it made 0.02 to 0.1 ms.
- Stopped because: a frame takes a part of its 8.3 ms.

### The fill of the list in the GUI

"After" fills the list with `VirtualFill::Eager`: everything near the screen is laid out at once, and not in portions over the next frames. Both fills were also measured in one build of 4ddbdae9, in turns, three rounds each, in a window of 1120 by 760. Each cell has the median, the 95th percentile (both the middle one of the rounds), the longest frame of all rounds, and how many frames took longer than 8.3 ms.

| | In portions | Eager |
|---|---|---|
| lines, 99 items: the 60 after it | 0.20 / 0.24 / 5.84 ms, 0 of 180 | 0.19 / 0.22 / 1.88 ms, 0 of 180 |
| lines, 99 items: wheel 40 a frame | 0.25 / 1.41 / 1.61 ms, 0 of 180 | 0.26 / 1.70 / 2.01 ms, 0 of 180 |
| lines, 99 items: wheel 120 a frame | 0.46 / 1.61 / 1.91 ms, 0 of 180 | 0.32 / 1.76 / 1.86 ms, 0 of 180 |
| lines, 99 items: wheel 900 a frame | 0.01 / 0.64 / 3.44 ms, 0 of 180 | 0.01 / 0.72 / 3.72 ms, 0 of 180 |
| lines, 99 items: Page Up, 8 times | 0.01 / 0.41 / 1.76 ms, 0 of 480 | 0.01 / 0.27 / 1.90 ms, 0 of 480 |
| lines, 99 items: a panel opens | 0.06 / 0.09 / 1.64 ms, 0 of 120 | 0.07 / 0.08 / 1.49 ms, 0 of 120 |
| lines, 99 items: a piece of an answer | 0.16 / 0.17 / 0.28 ms, 0 of 600 | 0.16 / 0.17 / 0.24 ms, 0 of 600 |
| lines, 9,999 items: first frame | 6.17 / 6.17 / 6.41 ms, 0 of 3 | 11.74 / 11.74 / 12.06 ms, 3 of 3 |
| lines, 9,999 items: the 60 after it | 0.19 / 0.23 / 5.84 ms, 0 of 180 | 0.19 / 0.22 / 2.14 ms, 0 of 180 |
| lines, 9,999 items: wheel 40 a frame | 0.25 / 1.41 / 1.61 ms, 0 of 180 | 0.25 / 1.71 / 2.00 ms, 0 of 180 |
| lines, 9,999 items: wheel 120 a frame | 0.43 / 1.58 / 1.78 ms, 0 of 180 | 0.26 / 1.78 / 1.84 ms, 0 of 180 |
| lines, 9,999 items: wheel 900 a frame | 3.38 / 4.44 / 4.65 ms, 0 of 180 | 3.78 / 4.71 / 5.16 ms, 0 of 180 |
| lines, 9,999 items: Page Up, 8 times | 0.01 / 0.47 / 2.00 ms, 0 of 480 | 0.01 / 0.30 / 2.36 ms, 0 of 480 |
| lines, 9,999 items: a panel opens | 0.07 / 0.09 / 0.39 ms, 0 of 120 | 0.06 / 0.07 / 0.55 ms, 0 of 120 |
| lines, 9,999 items: a piece of an answer | 0.17 / 0.18 / 0.21 ms, 0 of 600 | 0.17 / 0.18 / 0.48 ms, 0 of 600 |
| talk, 999 items: first frame | 5.76 / 5.76 / 6.05 ms, 0 of 3 | 11.18 / 11.18 / 11.51 ms, 3 of 3 |
| talk, 999 items: the 60 after it | 0.23 / 0.27 / 5.83 ms, 0 of 180 | 0.22 / 0.27 / 1.74 ms, 0 of 180 |
| talk, 999 items: wheel 40 a frame | 0.47 / 0.91 / 1.27 ms, 0 of 180 | 0.31 / 0.94 / 1.41 ms, 0 of 180 |
| talk, 999 items: wheel 120 a frame | 0.48 / 0.57 / 1.05 ms, 0 of 180 | 0.30 / 0.69 / 1.20 ms, 0 of 180 |
| talk, 999 items: wheel 900 a frame | 0.78 / 1.25 / 1.84 ms, 0 of 180 | 0.91 / 1.12 / 1.54 ms, 0 of 180 |
| talk, 999 items: Page Up, 8 times | 0.01 / 0.53 / 1.73 ms, 0 of 480 | 0.01 / 0.32 / 1.88 ms, 0 of 480 |
| talk, 999 items: a panel opens | 0.07 / 0.08 / 0.38 ms, 0 of 120 | 0.06 / 0.07 / 0.36 ms, 0 of 120 |
| talk, 999 items: a piece of an answer | 0.16 / 0.18 / 0.21 ms, 0 of 600 | 0.16 / 0.18 / 0.48 ms, 0 of 600 |
| photos, 999 items: first frame | 5.55 / 5.55 / 5.69 ms, 0 of 3 | 10.77 / 10.77 / 11.05 ms, 3 of 3 |
| photos, 999 items: the 60 after it | 0.23 / 0.26 / 5.88 ms, 0 of 180 | 0.22 / 0.25 / 1.76 ms, 0 of 180 |

- The first frame takes 5 to 6 ms more and is over 8.3 ms each time. In return, none of the 60 frames after it takes longer than 2.1 ms; before, one of them took 5.8 ms.
- No other frame was over 8.3 ms with either fill.
- Scrolling over photos was not measured. The measuring test stops before it in both fills: it drops photos into the window and expects that a prompt with files (`Command::Attach`) is sent, and none was. Why was not looked for.

## Start

| | Before | After | Limit |
|---|---|---|---|
| TUI, start to the first frame | 149 ms (148 to 149) | 15.4 ms (15.1 to 15.5) | 100 ms |
| TUI, start to a new session | 149 ms (148 to 149) | 91.7 ms (90.2 to 92.2) |  |
| TUI, start to a session that runs, 40 turns | 26.2 ms (25.7 to 26.3) | 21.4 ms (21.0 to 21.5) | 100 ms |
| TUI, start to a session that was left just now | 344 ms (25.9 to 345) | 217 ms (215 to 217) |  |
| TUI, start to the words of a session that was over | 161 ms (158 to 162) | 101 ms (101 to 103) |  |
| Enter to the end of an answer of 10 KB | 249 ms (20.9 to 250) | 122 ms (121 to 123) |  |
| GUI, first frame, 99 items | 11.3 ms (11.2 to 24.5) | 17.3 ms (17.2 to 19.3) | 100 ms |
| the same, 999 items | 5.83 ms (5.82 to 6.01) | 11.4 ms (11.3 to 11.6) |  |
| the same, 9,999 items | 6.68 ms (6.55 to 7.04) | 12.3 ms (11.3 to 12.6) |  |
| A session of 11 MB, written for a UI | 9.19 ms (8.90 to 9.20) | 8.55 ms (8.55 to 8.79) |  |
| the same, read by it | 50.9 ms (49.0 to 51.0) | 26.8 ms (26.7 to 27.0) |  |
| A git in its own sandbox, 256 open files | 50.7 ms (50.5 to 50.8) | 28.7 ms (28.7 to 28.7) |  |
| the same, limit raised in the shell | 64.0 ms (63.9 to 64.1) | 28.7 ms (28.7 to 28.7) |  |

- The TUI draws its first frame before the session is there. Nothing that guards moved for that.
- In the second of the three rounds "before", a session left just now came after 26 ms and the answer after 21 ms. Why was not looked for. In the other two rounds the numbers are as the median says.
- The GUI's first frame is slower because of the fill, above. The line for 99 items is the first window of its process and has the loading of the fonts in it.
- Git is asked side by side at the start. The check of its version stays in front of everything, and what it says counts only after the session's own git directory was made.
- When a program ends, its watcher goes by the system's table of processes and asks every pid only where the table does not tell. The end is as sure as before. If a system does not show the table inside the sandbox, the user is told.
- Before a program starts, only the descriptors that are open are marked. Before, it was every possible number, which are a million where a shell has raised the limit.
- The tree of the files is written again before a prompt only if the files changed.
- What is left: pi needs 250 to 600 ms to its first word, in a debug build beside other work. 37 ms of it are node itself. The user can type meanwhile.
- Stopped because: the rest is pi, node and the start of sandboxes, which is not ours to shorten.

## Bulk

| | Before | After | Limit |
|---|---|---|---|
| Search of 400 sessions, a word that is nowhere | 322 ms (321 to 322) | 34.1 ms (33.1 to 34.5) | 1 ms |
| the same in Hangul | 107 ms (106 to 107) | 22.0 ms (21.5 to 22.9) |  |
| the same, a word in every session | 315 ms (314 to 315) | 33.9 ms (33.9 to 34.1) |  |
| List of 400 sessions | 15.5 ms (15.3 to 15.7) | 10.6 ms (9.91 to 10.9) |  |
| Search of 2,000 sessions, a word that is nowhere | 1,618 ms (1,616 to 1,620) | 169 ms (166 to 170) | 5 ms |
| the same in Hangul | 517 ms (513 to 520) | 108 ms (108 to 109) |  |
| the same, a word in every session | 383 ms (381 to 384) | 74.5 ms (73.9 to 75.5) |  |
| List of 2,000 sessions | 82.2 ms (81.7 to 82.5) | 51.7 ms (51.1 to 53.2) |  |
| The policy on a request of 105 KB | 0.49 ms (0.49 to 0.50) | 0.31 ms (0.31 to 0.32) |  |
| the same, 1 MB | 4.94 ms (4.92 to 4.95) | 3.16 ms (3.14 to 3.22) |  |
| the same, 4.2 MB | 20.0 ms (19.8 to 20.1) | 12.7 ms (12.6 to 12.9) |  |
| Tunnel of the proxy | 2.5 GB/s (2.3 to 2.6) | 2.4 GB/s (2.3 to 2.6) | half of loopback |
| Loopback beside it | 8.6 GB/s (6.9 to 9.3) | 8.8 GB/s (7.5 to 9.3) |  |
| Terminal, lines of a build | 37.0 MiB/s (37.0 to 38.0) | 38.0 MiB/s (38.0 to 39.0) | the parser alone: 42 to 45 MiB/s |
| Terminal, `yes` | 3.00 MiB/s (3.00 to 3.00) | 3.00 MiB/s (3.00 to 3.00) | the parser alone: 3 MiB/s |
| View of 3.4 MB written | 2.73 ms (2.72 to 2.96) | 2.74 ms (2.72 to 2.75) |  |

- The policy ran eight times for each version at 1 MB and 4.2 MB.
- Each session of the search has 300 KB. Every core takes the next one, and nothing is kept between two searches. The time grows with the bytes: five times the sessions took 4.9 times as long. Only a word with many hits stops early, at the 200 that are shown. An index comes into question when the search takes longer than a person wants to wait; at this rate that is one second at some 12,000 sessions of this size.
- The search reads 3.5 GB/s over all cores and is still far from its limit. Left, because 34 ms are below what a person notices. At 2,000 sessions that is not so, and it is the next thing to improve here.
- The tunnel carries some 19 times a line of 1 Gbit/s. Left.
- The terminal is nearly as fast as its parser, `vt100`. Another parser would be a new dependency. Left.
- A record of an approval goes to the disk before anything is sent, and the undo points sync their file and its folder. These are promises and not waste. Left.

## Memory and idle

One sample of 20 seconds of an earlier build of this work, with the TUI on a session of 40 turns of 10 KB. The quiet run did not repeat it.

| | |
|---|---|
| Session process | 33 MB |
| TUI beside it | 30 MB |
| Watcher in the sandbox | 2 MB |
| pi | 186 MB |
| Wakeups in a second, each of them | 0 |
| Session of 9,999 items in the GUI: the session / the window | 5.1 / 2.0 MB (quiet run, before and after alike) |
| Search, for its time, before / after | 16 / 35 MB, build without optimization between crates |

Stopped because: no process works while nothing happens, and most of the memory is node.

## Tried and thrown away

- Asking the pids on several cores: the kernel has one lock for it, and it was not faster.
- `proc_listallpids`: the sandbox refuses it.
- A hash of our own that works on four pieces in one core: several cores were faster and the code is smaller.
- Opening the journal beside git: a refused start would have left more behind.
- A lower limit of open files for what runs inside: it broke a test of CP-04.
- A store of compiled code that all sessions share: some 65 ms less for pi, but code inside one session could reach the next.

## Open

- Decided: the GUI's list keeps `VirtualFill::Eager`, although its first frame takes 11 ms. It is what keeps the text from moving.
- Git does not notice a change of the same size in the same second with the old time put back. The undo points rely on git here, as before.
- Linux and WSL2 have no numbers.
