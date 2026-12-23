# Approval Queue Design

## Goal

- Fewer prompts reach the owner. Each one that does shows the reason that its
  session gives.
- A judge gives each permission prompt a verdict after it checked the reason
  and the ownership of the touched paths with the session that asked.
- The list is the first page of the command center. It shows available actions,
  countdowns and verdict details (float-in notifications and timed decline
  fills are planned).

## Backend And Clients

The three launchers in `approval-queue` connect the Rust libraries:

- `command_center_backend`: the socket service, private queue, review rules,
  window workers and notifier. The socket accepts requests from sessions.
  Only local clients can open a window or submit an owner decision.
- `command_center_api`: owned snapshots, events, commands and results. The
  native window and tray crates each depend on this API. A client needs no
  knowledge of the queue files or the connector protocol.
- `command_center_rune`: native Rune window, layout, input, drafts, selection,
  accessibility tree and syntax-highlighted detail view.
- `command_center_tray`: desktop events, the menu, icon, generic client window
  activation and sound playback. `approval-queue-notify` passes the client
  captions and start commands so the tray crate knows neither window titles nor
  program names. The backend schedules pings, stores settings and checks for an
  open window before requesting focus or launch.

`connector.rs` maps version 1 requests to review capabilities. One-time
approval and timed decline are independent. `review_policy.rs` uses the same
rules for the service and for each snapshot. An unknown connector gets
neither automatic action. The service trusts the judge of one connection.
It cannot verify native execution or identify a connector by its name alone.

### Window Contract

`CommandCenter::open_window` starts a local worker and takes one list lease.
The tray takes none. `receive` returns the initial snapshot before `submit`
accepts work. A failed scan keeps the previous view, marks it stale and
disables commands until the client receives a fresh snapshot.

- A gesture targets a prompt ID and a revision of the form, review phase,
  verdict, verdict time and judgment read status. A title, progress message
  or elapsed delay cannot cancel a valid decline. An interrupted scan or
  changed target cancels a held decision even if the next snapshot restores
  the old values. An answer must use a target from the same window.
- The backend checks the target, action and time again before recording a
  decision. It validates messages and converts selections to the requested
  answer format. A dismissal names the notification and its incident.
- `submit` reserves space for the command and its result. A window accepts up
  to 32 outstanding or unread results. Results arrive in sequence. A recorded
  decision means the answer link won. The list shows the decision only after
  that confirmation. Native settlement happens separately.
- A newer snapshot can replace an unread one. Results, changes of target,
  departure verdicts and approval notices accumulate until delivery. Each
  window remembers the approval IDs it saw, also across failed reads and
  worker restarts. The backend delivers those approval notices in
  `Update.notices` for planned float-in rendering.
- `close` stops admission, drains accepted work up to its timeout and releases
  the lease. A timeout or worker failure leaves unresolved results
  indeterminate. The worker never replays them. After a failure an open
  window keeps its lease and sequence and receives a full snapshot again.

### Decision Lock

Admission publishes `decisions/<id>` by hard link before the entry. Only the
service creates that lock. Its lifetime lock on `entries/<id>.json` stays
separate. Each writer opens the decision lock, waits until the lock is free and
checks that the path still names the locked file. The wait has no time limit,
because each holder does only a few file operations and the kernel releases the
lock of a process that exits. A holder that is paused, such as by `SIGSTOP`,
keeps the writers waiting until it continues or exits. A window that waits for
such a holder also shows no updates of other prompts, because one worker runs
its commands and its refresh. The writer checks for a live entry under that
lock. Judgment publication, answer validation and linking, and retirement use
this protocol. The first hard link to `answers/<id>.json` wins. Retirement
removes the entry before the answer and the decision lock last. If the service
exits before the retirement, a later scan finishes it after it takes the lock
and checks liveness again. That scan does not wait: while the lock is taken, it
leaves the retirement to a later scan. The scan lists a live prompt also while
its lock is taken.

New prompt IDs append `-2` to the timestamp and process ID. A scan removes the
entry of a stopped service that has no decision lock only when its ID has the
legacy form. After preparing the temporary answer, the writer rechecks the
request, judgment, time and both lock identities before linking.

## Place Of The Judge

- The hook starts the judge for a permission prompt. The service cannot run a
  model: it has no network and no home folder (`approval-queue@.service`).
- The judge ends with the connection. A stop of the queue stops
  `approval-queue@*.service`, so it also ends the judge, see
  [Stop And Start](readme.md#stop-and-start).

## Protocol

### Hook To Service

Lines after the request line, see [Requests](readme.md#requests):

| Line                                                                    | Meaning                                  |
| ----------------------------------------------------------------------- | ---------------------------------------- |
| `{"judge":"started"}`                                                   | the hook asks for a judge for the prompt |
| `{"judge":"message"}`                                                   | one message of the conversation: a flash |
| `{"judge":"verdict","verdict":"capped","reason":"...","summary":"..."}` | the verdict                              |
| `{"judge":"failed"}`                                                    | no verdict                               |
| `{"title_call":"pending"}`                                              | the title call started                   |
| `{"title_call":"failed"}`                                               | the title call failed                    |

- `verdict`: `safe`, `capped`, `suspicious` (the judge is unsure) or `dangerous`.
- `reason`: at most 200 characters.
- `summary`: the explanation of the session in short, shown to the owner, at
  most 400 characters.
- The title update line stays. The new title lines have a key of their own:
  `{"title":"pending"}` would parse as a title in every service version.

### Service To Hook

Lines before the answer line:

| Line                      | Meaning                                                 |
| ------------------------- | ------------------------------------------------------- |
| `{"judge":"accepted"}`    | reply to `started`, at once: the list shows a review    |
| `{"judge":"go"}`          | a judge slot is free: the judge starts its 90 s         |
| `{"judge":"skip"}`        | no slot within 30 s: the prompt is not judged           |
| `{"judge":"auto_answer"}` | the next answer line comes from a deadline of the judge |
| `{"title_call":"wanted"}` | request a [title](#title) after the review              |

- The service sends these lines only to a hook that sent `started`. An old hook
  still reads its first line as the answer.
- For OpenCode, `go` includes `manual_decline: true`. See
  [Deadlines Of The Judge](#deadlines-of-the-judge).
- For a [delegated shell request](readme.md#judge), the service can add a
  random 128-bit `safe_approval` token to `go`. Only `safe` echoes the
  token. It binds the verdict to this connection after `go`. It does not
  authenticate the sender. The service discards it before storage.
- The service checks the review and request limits after reading the line.
  It tries `QueueFolder::decide` once. The first link wins. On success the
  answer file contains a plain allow. The service sends `{"judge":"approved"}`
  alone so a partial reply cannot look like the owner's approval.

### Line Checks

`judge_lines.rs`, separate from `check_title`:

- No character of the Unicode categories Cc and Cf, through a `\p{Cc}\p{Cf}`
  class of `regex-automata`.
- The character limits of `reason` and `summary`. The byte limit of a later
  line, see [Requests](readme.md#requests).
- A refused judge line ends the review as `not judged`: the state is final, the
  slot is free. A refused title line stays ignored.
- The kind of a line comes from its keys: a line with the key `judge` is a
  judge line, else a line with the key `title_call` in a form of the table is a
  title call line, else it is a title line. A line that is no JSON object is a
  title line, which the service ignores, as it ignores a `title_call` line of
  another form: `TitleUpdate` refuses both.
- A line that is not UTF-8 counts as a refused judge line. It ends a review as
  `not judged`. In the other states it changes nothing.
- The service keeps the pending state of a title call in the side folder
  `title-calls/<id>`: it stores `pending` at `{"title_call":"pending"}` and
  removes the file at `{"title_call":"failed"}` and after it stored a title.
  The window shows `Title pending` while the file says `pending`.
- A title line of a hook before PR 3 can have the key `risk`. `TitleUpdate`
  takes the title and ignores that key, so the titles of such a hook still
  show.

### What The Service Expects From The Hook

Title calls are optional. The OpenCode client does not make them.

- `started` right after the request line, before any slow work. Only for a
  permission prompt: a question dialog gets no judge.
- No `accepted` within 3 s of `started`: `failed`, then the title call as today.
  The 3 s cover the start of a service instance under load. Measured with the
  sandbox properties of `approval-queue@.service`, through
  `systemd-socket-activate --accept --inetd` and `systemd-run --user --pipe`,
  in a debug build at a load average of 12 to 13: connect to `accepted` takes
  58 ms for one connection and at most 82 ms for 8 at once. An upper bound:
  `systemd-run` makes one D-Bus call for each connection.
  `judge_end_to_end_test.rs` starts the service program without systemd and
  checks the 3 s: at most 6 ms for 8 at once, at a load average of 15 to 21.
- At `go`: the 90 s of the judge start. Within them: `verdict` or `failed`.
- At `skip`: no judge. The title call starts.
- At `{"title_call":"wanted"}`: one title call.
- At `{"judge":"auto_answer"}`: the next answer line is the decline of the
  judge.
- At the answer line or the close of the connection: the judge and its child
  processes end.
- Before `verdict`: well-formed text without Cc and Cf characters, within the
  character limits and the byte limit. The hook shortens `summary`, then
  `reason`, at a character boundary.

### Versions

Without a token, including when the random read fails, the hook sends
`capped` for `safe`. Earlier hooks ignore the token and send `capped`.

The [installer](readme.md#install) switches all three programs together.
A new window refuses decisions for entries without an admission lock.

Compatibility with versions from before the judge:

- New hook, old service: no `accepted` within 3 s. The hook sends `failed` and
  starts the title call as today. The old service ignores `failed`. It also
  ignores the `title_call` lines: `TitleUpdate` refuses them. The service
  ignores a refused line.
- Old hook, new service: no `started`. The entry leaves `waiting` after 2 s
  with active buttons.
- New list or notify service, old service process: its entries have no `judge`
  field, so they count as `none`. They remain view-only until retired because
  they lack a decision lock.
- Install the service before enabling new review modes in a hook.

## Judge State Of An Entry

`judge_state.rs`, one row for each event:

| State     | Event                                | Next state                   |
| --------- | ------------------------------------ | ---------------------------- |
| waiting   | `started` within 2 s of the add      | in review, `accepted`        |
| waiting   | 2 s pass                             | none                         |
| waiting   | another judge line                   | waiting (ignored)            |
| none      | any judge line                       | none (ignored)               |
| in review | a slot                               | in review, `go`              |
| in review | 30 s without a slot                  | not judged, `skip`           |
| in review | `message` after `go`                 | in review, flash             |
| in review | `safe` wins the link                 | approved by the judge, final |
| in review | `safe` cannot store the answer       | `capped`, final              |
| in review | other valid verdict after `go`       | that verdict, final          |
| in review | `failed`, or a refused judge line    | not judged, final            |
| in review | 125 s after `go`                     | not judged, final            |
| a verdict | the link of a judge deadline wins    | declined by the judge, final |
| final     | any judge line                       | unchanged (ignored)          |

- A second `started` in review changes nothing.
- `go`, and a `message` after `go`, keep the state `in review`, so the list
  shows `waiting for a judge` before `go` and `in review` after it. A verdict
  or `message` before `go` counts as a refused judge line.
- First state: the field `judge` of the entry file, with `waiting` and its time
  in milliseconds. The service writes it at the add of a permission entry. Old
  readers ignore it: the entry file has no `deny_unknown_fields`.
- Each later change, with its time in milliseconds: `judgments/<id>`, written
  by the service.
- Readers take the state of `judgments/<id>` when the file exists, else the
  `judge` field, else `none`. A file that exists but does not parse, such as a
  state of a later service, reads as `not judged`, with active buttons.
- A question dialog gets no `judge` field.
- The service alone applies the deadlines.
- `judge_store.rs` owns the paths of `judgments/` and `judge-slots/`.
  `QueueFolder::create` creates them through one call into it. `judgments/`
  uses the store of `side_files.rs`.

## Judge Slots

- At most 2 judges at a time, for all users. The hook reads its evidence and
  runs every model turn after `go`, so the bound covers both.
- `judge_slots.rs`: the fixed files `judge-slots/0` and `judge-slots/1`, made
  by `QueueFolder::create` and opened without `create_new`. The crate never
  renames or removes them. No read through `locked()`, which removes a file
  without a lock. The leftover removal skips them.
- A service process takes a free slot with a non-blocking exclusive lock. It
  closes the slot when the judge state of its entry is final, or when the
  process ends.
- Every hook reaches the same service user, so the bound holds for both users.
- A burst waits up to 30 s for a slot, in review.

## Deadlines Of The Judge

Only a connector that can reject one request in isolation gets a deadline.
OpenCode can reject other pending requests from the same message. The service
sends `manual_decline: true` with `go` even when it offers a one-time approval.
For single-request rejection, the deadlines in `judge_deadlines.rs` count
from the verdict time, even while no list is open.

- `dangerous`: decline 12.5 s after the verdict.
- `suspicious` in the Claude Code modes `auto` and `bypassPermissions`: decline
  65 s after the verdict, a wait of 60 s and then 5 s. In other modes and in
  `antigravity`: no decline.
- At a deadline, the service writes the decline through the hard link of
  `answers/<id>.json`, so the first answer wins. Its message names the judge,
  such as `The judge declined: <reason>`.
- The link of the deadline wins: the service writes `declined by the judge` to
  `judgments/<id>`. Then it sends `{"judge":"auto_answer"}` and the answer
  line.
- The link of an owner answer won: the service sends that stored answer
  without `auto_answer`. `QueueFolder::decide` reports the existing answer with
  a typed error.
- A deadline link waits for the decision lock. After the wait, the service
  records a decline that is still due. A failed deadline link leaves the prompt
  for a manual answer. The service does not retry the decline.
- The drop of the entry keeps `judgments/<id>` for that final state. The
  leftover removal removes it 10 s after the entry left, so a list that reads
  every 250 ms sees it.

### No-List Grace

The grace of a `list_only` prompt, see [Requests](readme.md#requests):

- Starts only when the judge state is final and no deadline of the judge runs.
  `none` counts as final. From then on it counts as today.
- Exception for manual `antigravity` prompts (requests not eligible for
  one-time approval). Without an open list, they take no judge slot and start
  the 3 s grace at once unless a `dangerous` decline deadline runs.
- A running deadline ends the prompt, also with no list open.
- A `list_only` question dialog has no `judge` field: `No list is open` at 3 s,
  as today.
- A `list_only` prompt of an old hook: `No list is open` at 5 s, the window of
  2 s and then the grace of 3 s (3 s for manual `antigravity`).

## Title

The service sends `{"title_call":"wanted"}` only for `capped`, `not judged`
and `suspicious`. It does not wait for a decline deadline. Without `started`
the service sends only the answer.

## Timers

| Place       | Timers                                                                                                               |
| ----------- | -------------------------------------------------------------------------------------------------------------------- |
| the hook    | the wait of 3 s for `accepted`; the 90 s of the judge from `go`, with a limit for each turn                          |
| the service | the window of 2 s; the slot wait of 30 s; the review deadline of 125 s from `go`, a margin over the 90 s of the hook |
| the service | the deadlines of the judge                                                                                           |
| the window  | none: it shows lockout and decline countdowns from `judgments/<id>`                                                  |

- The window, the slot wait and the review limit run on the monotonic clock,
  so a step of the wall clock does not change them.
- The deadlines of the judge and the times in `judgments/<id>` are
  milliseconds of the wall clock, so that the window shows countdowns (and
  planned decline fills) from the same times as the service applies the
  deadlines. A step of the wall clock moves a running deadline with it, see
  [Limits And Risks](#limits-and-risks).
- `Service::serve_at` takes the clock as a parameter: each reading has both
  times, so the tests set them.

## Native Window

`command_center_rune` replaces the terminal client (`command_center_tui`) as
the default `aegis_command_center` binary.

- Uses `rune` (desktop shell, accessibility tree, text editing, CPU boot) and
  `rune-kit` (`syntax` and `extra-widgets`).
- Sets application ID `io.github.alexaegis.aegis_command_center`, window title
  `aegis_command_center` and single-instance coordination through
  `rune::single_instance`.
- Production builds reject command-line arguments. Debug builds with
  `rune-devtools` run offline preview scenes (`--scene`, `--list-scenes`) and
  headless verification (`--snap`, `--tree`, `--script`).
- Input safety: gestures target the prompt revision from the last visible drawn
  frame and commit on release; a 1-second quiet period after input, focus gain,
  selection, queue, verdict or action changes guards `s`, `S`, `u` and `q`, and
  after focus gain guards typing in an open draft. When a question form
  changes, the window clears saved selections automatically and replaces an
  open typed-answer draft with a changed-form notice that must be closed before
  continuing.
- Sound playback (`sound_socket.rs` and `sound_player.rs` in
  `approval-queue-notify`, `TasksMax=20`) stays wired for a follow-up change
  that adds float-in notifications, window-triggered sounds and timed `Decline`
  fill bars to `command_center_rune`.

### Modules

- Backend: `locked_files.rs`, `folder_files.rs`, `entry_id.rs`,
  `session_store.rs`, `session_groups.rs`, `side_files.rs`, `judge_state.rs`,
  `judge_lines.rs`, `judge_slots.rs`, `judge_deadlines.rs`, `judge_store.rs`,
  `review_engine.rs`, `review_policy.rs`, `judge_review.rs`, `clock_reading.rs`,
  `notification.rs` (`parse.rs`, `store.rs`), `connector.rs`, `owner/` and
  `sound_socket.rs`.
- Tray: `desktop.rs`, `command_center_window.rs`, `focus_list.js`,
  `tray_icons.rs` and `sound_player.rs`.
- Native window (`crates/command_center_rune`): `app.rs`, `board.rs`,
  `buttons.rs`, `client.rs`, `feed.rs`, `gestures.rs`, `scenes.rs`, `theme.rs`
  and `view/`.
- Installer and launcher: `XDG_BIN_HOME.approval-queue/aegis_command_center`,
  `install-switch.sh`, `install-switch-proc.sh`, `install-switch-units.sh`,
  `install-switch-legacy.sh` and `install-switch-recovery.sh`.
- Temporary files: `locked_files.rs` names each one `.<name>.<pid>.tmp`, next
  to its target. A reader removes such a file only after 60 s, also when it
  has no lock yet. A store first removes a temporary file of its own name:
  only a process that ended with the same process ID can have left it. A store
  also removes each other temporary file of its target that is older than 60 s
  and has no lock.
- `WaitingEntry::drop` retires the entry and its files under the
  [decision lock](#decision-lock). The service compares the original request
  with the locked entry before each automatic decision.

## Notifications

Notifications reuse the queue socket without keeping open a per-item service
process. Each key (`own.<id>` for verified owner or `other.<user>.<id>` for
other users) stores one JSON record under `notifications/` serialized by
`notifications.lock` outside the scanned directory (never unlinked by pruning).

- Explicit lifecycle (`NotificationStatus`): `Active`, `DismissedLocally` and
  `DismissedRemotely`, paired with `NotificationLifetime` (`Process { pid }` or
  `Until { set_at, expires_at }`) so illegal lifetime combinations are
  unrepresentable.
- Separate per-bucket budgets: at most 64 `Active` records and 256 tombstones
  (`DismissedRemotely` evicted oldest-first before `DismissedLocally`).
- Local dismissal checks `expected_incident_sent_at` compare-and-swap so a
  delayed UI action cannot dismiss a newer incident on a reused key.
- Backward wall-clock jumps expire `Until` lifetimes and tombstones whose
  stored `set_at` or `dismissed_at` is more than 5 s ahead of `now`, while
  keeping live `Process`-bound `Active` notifications alive.
- Both `Feed::refresh` and `Alerts::refresh` call
  `QueueFolder::prune_notifications` with their clock so expired files and
  stale temporary files clear even when no command center is open.

## Command Center

### Names

- Program and window title: `aegis_command_center`. Window class, Wayland
  application ID, desktop file ID and icon name:
  `io.github.alexaegis.aegis_command_center`. Desktop entry: `Command Center`,
  with the keywords `approval`, `queue` and `permission`.
- The last element of the ID is the program name, so one search finds each
  place. The ID has no `-`: the icon loader of KDE cuts a name at each `-`, as
  [Window Icon](readme.md#window-icon) describes.
- The names of the queue and its services stay. They are a protocol between
  running processes, which needs no migration while they stay:
  - the module and the crate
  - the binaries `approval-queue-serve` and `approval-queue-notify`
  - the units, the socket and the folders
  - the tray: its ID, title, icons and menu
  - the name of the KWin script
- The mark `lists/<id>` stays: an open command center counts as an open list.

## Users

- The hook runs as the user of the session.
- The list and the service run as the owner. The judge slots belong to the
  service, so they count for both users.

## Limits And Risks

- Prompt text can mislead the judge. An incorrect `safe` verdict can approve
  the pending command. The service trusts the verdict for that prompt only.
- Timed declines: a wrong verdict can reject a request without the owner.
  The session gets the reason and can ask again. A `dangerous` prompt pings
  despite its 12.5 s decline deadline.
- Lockout: disabled buttons for up to 2 s while waiting, up to 30 s for a slot
  and up to 125 s in review. The terminal dialog stays active, except for a
  `list_only` prompt, whose Decline stays active during review instead.
- Update: reopen older lists before enabling `open` reports. See
  [OpenCode Sessions](readme.md#opencode-sessions).
- Slots: the next service start makes a removed slot file again. While the old
  lock lives, the bound of 2 does not hold.
- Clock: a step of the wall clock forward can end a deadline of the judge
  early. That ends in a decline, never in an approval. A step back delays the
  decline by the step. The other timers run on the monotonic clock.
- Store: when the service cannot write `judgments/<id>`, it writes the current
  state again at each poll until a write works. Until then, the list keeps the
  state before, such as the disabled buttons of `waiting`. The journal has the
  reason of the first failed write of each state. When the write of
  an automatic judgment still fails at the reply, the drop of the entry
  removes the file where an unlink still works, such as on a full tmpfs: the
  list shows that the prompt left. A folder that cannot be written keeps the
  old file until the folder takes writes again. The leftover removal then
  deletes the file.
