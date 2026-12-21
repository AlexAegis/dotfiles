# Approval Queue Design

## Goal

- Fewer prompts reach the owner. Each one that does shows the reason that its
  session gives.
- A judge gives each permission prompt a verdict after it checked the reason
  and the ownership of the touched paths with the session that asked.
- The list is the first page of the command center. It shows available actions,
  timers, a verdict badge and float-in notifications.

## Backend And Clients

The three launchers in `approval-queue` connect the Rust libraries:

- `command_center_backend`: the socket service, private queue, review rules,
  window workers and notifier. The socket accepts requests from sessions.
  Only local clients can open a window or submit an owner decision.
- `command_center_api`: owned snapshots, events, commands and results. The
  terminal and tray crates each depend on this API. A replacement client needs
  no knowledge of the queue files or the connector protocol.
- `command_center_tui`: terminal input, drafts, selection, layout and effects.
- `command_center_tray`: desktop events, the menu, icon, window activation and
  sound playback. The backend schedules pings, stores settings and checks for
  an open window before requesting focus or launch.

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
  worker restarts. The list queues notices above its five visible slots.
- `close` stops admission, drains accepted work up to its timeout and releases
  the lease. A timeout or worker failure leaves unresolved results
  indeterminate. The worker never replays them. After a failure an open
  window keeps its lease and sequence and receives a full snapshot again.

### Decision Lock

Admission publishes `decisions/<id>` by hard link before the entry. Only the
service creates that lock. Its lifetime lock on `entries/<id>.json` stays
separate. Each writer opens the decision lock, waits up to 100 ms and checks
that the path still names the locked file. The writer checks for a live
entry under that lock. Judgment publication, answer validation and linking,
and retirement use this protocol. The first hard link to `answers/<id>.json`
wins. Retirement removes the entry before the answer and the decision lock
last. If the service exits or cannot take the lock, a later scan can finish
retirement after it takes the lock and checks liveness again.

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
  class of `regex-automata`, which Cargo.lock has through `fancy-regex`. The
  direct dependency pins 0.4.18, the newest version released at least two
  weeks ago, so Cargo.lock has it in place of 0.4.19.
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
  The list moves the title while the file says `pending`.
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
- A failed deadline link, including a decision lock timeout, leaves the
  prompt for a manual answer. The service does not retry the decline.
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
| the list    | none: it draws the fills from the verdict time in `judgments/<id>`                                                   |

- The window, the slot wait and the review limit run on the monotonic clock,
  so a step of the wall clock does not change them.
- The deadlines of the judge and the times in `judgments/<id>` are
  milliseconds of the wall clock, so that the list draws the fills from the
  same times as the service applies the deadlines. A step of the wall clock
  moves a running deadline with it, see [Limits And Risks](#limits-and-risks).
- `Service::serve_at` takes the clock as a parameter: each reading has both
  times, so the tests set them.

## List

### Libraries

- Buttons: the `button` of rat-widget. Focus order: rat-focus.
- Effects: tachyonfx 0.25.2, a layer after the render that changes the colors
  and characters of cells over time. The list uses its `slide_in`, `slide_out`
  and `lighten`. The stripes, the bounce, the bubbles, the sparkles, the
  brightness of a title and the moving border are cell changes of
  `effects.rs` and `button_effects.rs`: tachyonfx has no such effects.
- Each draw builds the effects again and runs each one once for the time since
  its start. So a draw depends only on the state and the clocks. A test sets
  both. tachyonfx seeds its random numbers from the clock by default: the
  list gives each effect a fixed seed and no randomness.
- Versions at least two weeks old, pinned with `=`. Cargo.lock keeps one
  `ratatui-core`: tachyonfx needs 0.1.2, the version that the lock has.
- The transitive crates of rat-widget are in Cargo.lock at versions at least
  two weeks old. A `cargo update` lifts them.

### Buttons And Keys

Built in PR 1. The keys and the looks are in [List](readme.md#list).

- The list does not feed keys to the button. `ListState::press` takes each
  key. The button shows the pressed look through the `armed` flag of its
  `ButtonState`.
- No quiet time for the keys that answer: `a`, `d`, Enter on a button, the
  Enter at the last question and the `d` of a question. Each of them takes the
  answer at the press and sends it at the release, as Held Answer below
  describes.
- `q`, `s`, `S` and `u` keep the quiet time of 1 s. Each key, pasted text, a
  new selection and a new focus of the window start it again.
- An open text takes a key or pasted text only after 1 s without either after
  a new focus of the window.
- A change of the judge state of the selected entry starts the quiet time of
  `q`, `s`, `S` and `u`, as a new selection does. So does a draw that shows a
  button of the selected entry active after the draw before showed it grey,
  such as `Approve` 10 s after a `dangerous` verdict.
- Keyboard enhancement (from PR 4): where the terminal answers the query of
  crossterm, the list pushes `REPORT_EVENT_TYPES`,
  `REPORT_ALL_KEYS_AS_ESCAPE_CODES` and `REPORT_ALTERNATE_KEYS`, and pops them
  before it leaves the alternate screen. The terminal keeps a stack of flags
  for each screen, so a pop after that would pop the flags of the shell. A
  panic hook pops them before the hook of ratatui leaves the screen, when they
  are pushed.
  - Event types: the release of a key, for the answer at the release. The
    repeats of other keys act as presses. A release matches the press of its
    key without its modifiers, so a release with Ctrl still ends the press.
  - First proof: a terminal can answer the query and ignore the push. The list
    takes key releases as reported (`KeyReleases::Arrived`) only after the
    first release or repeat that arrives while the flags are pushed. kitty,
    foot and WezTerm send repeats, `ghostty` sends the release. Until then it
    acts as in a terminal without key releases. A proof before the first key
    is not possible: crossterm 0.29 keeps `query_keyboard_enhancement_flags`
    in its `pub(crate) mod sys` and exports only
    `supports_keyboard_enhancement`.
  - Open text: the list pops the flags while a message or the text of an own
    answer is open, and pushes them again when it closes. With all keys as
    escape codes and without the associated text, which crossterm 0.29 does
    not parse, ghostty sends a key with AltGr or a dead key as its key
    without them, so `@` of a Hungarian layout arrives as `v`. After the push,
    the list waits for the first release again.
  - All keys as escape codes: without it, the terminal sends no release of a
    key that types text.
  - Alternate keys: crossterm makes a letter with Shift a capital only from
    the alternate code of the key. A letter with Caps Lock comes lowercase
    with the state `CAPS_LOCK`, so `key_of` swaps its case. The press of a
    modifier or lock key alone is no key of the list.
  - Focus loss: `ghostty` sends a release of the pressed key before `CSI O`
    when the window loses the focus (`focusCallback` in its source queues the
    release, then the focus report, in one mailbox). Its source does not bound
    the gap between them. So the list cancels a held answer at a focus loss,
    also in the 50 ms after the release.
- Held Answer (`list_state/held_answer.rs`): a taken press of an answer key
  keeps the entry ID, the answer, the button, the key, the time of its last
  press and the time of its release. No `Action` comes at the press. The
  button stays sunken in every state of `KeyReleases` until the answer fires
  or is cancelled. The flash starts at the fire. A cancel ends the look
  without the flash.
  - Due time after the release: 50 ms after the list took the release. The
    50 ms give the `CSI O` of a focus loss time to arrive. Only a focus loss
    cancels in that time. A press of any key proves that the focus stayed:
    the answer fires first, then the key acts.
  - Due time while no release is proven (`NotReported`, or `Expected` before
    the proof): 0.7 s after the list took the last press of the held key. A
    repeat event ends `Expected` as a proof. No terminal sends one in
    `NotReported`. A press of another key fires the answer first, then acts,
    so a tap followed by `j` keeps its answer. A focus loss cancels in
    `Expected`.
    In `NotReported`, no terminal sends a release before `CSI O`, so a focus
    loss keeps a finished tap.
  - While the key is down in `Arrived`: no due time. Another key cancels with
    the notice `Answer cancelled`. A key that answers holds nothing then, so
    `a` followed by `d` answers nothing. Esc only cancels, also in a question.
    A focus loss cancels. Ctrl-C cancels and quits. A lost release keeps the
    sunken look until another key, Esc or a focus loss cancels.
  - A release of another key only proves the reports. The held answer waits
    for the release of its own key.
  - Fire: only while the entry is still selected, still in the queue and still
    without an answer and, for a button, while the button still takes a
    press, as the last draw showed it. The last Enter of a question has no
    button. Else no answer, and the notice names the reason. A button that
    turned grey shakes. An answer of the same list cannot come between the
    press and the fire, so the check for an answer only guards the rule.
  - Two actions from one key: a press that fires the answer first puts it into
    a slot, `ListState::take_fired_answer`. `list_input::take_input` carries it
    out before the action of the key, such as the quit of Ctrl-C.
  - Due check: `take_input` calls `ListState::due_answer` only after a wait
    for input that ended without input, so the presses that wait are read
    first. `list_pass` ends its wait no later than the due time. A held answer
    counts as motion, so the loop draws every 30 ms while it waits.
  - Quiet time: a repeat of a held key, its release and the fire start the
    quiet time of `q`, `s`, `S` and `u` again, as each press does.
- Key-down record (`list_state/key_down.rs`): the list keeps the keys `a`,
  `d` and Enter that are down outside an open text. Every press of one sets
  its record: taken, refused with the shake, or a step of a question. So does
  the Enter that closes a message or an own answer, because the flags are
  pushed again right after it.
  - A press of a key that the record holds is a repeat and does nothing: no
    step, no shake, no answer, no change of the notice. The notice stays
    until a press that is not a repeat or another event that sets a notice.
    `ghostty` 1.4 on GTK sends the autorepeat of a held key as press events
    (`CSI 13u` again and again, then `CSI 13;1:3u`), never as repeat events.
    Without the record, the next autorepeat press after a new selection would
    answer the next prompt, a held Enter would walk a question through its
    steps, and a held `a` on a grey `Approve` would answer when the button
    turns active.
  - While no release is proven and no answer waits, such a press shows the
    notice `Same key within 0.7 s: release it first`. In `ghostty` this state
    lasts only until the first release.
  - The record ends at the release of its key and at a focus loss. While no
    release is proven, it ends 0.7 s after the last press or repeat of its
    key. A cancel does not end it: the key is still down. Opening a text ends
    every record, and so does each change of `KeyReleases` away from
    `Arrived`, which is the same moment. The first proof, the change from
    `Expected` to `Arrived`, ends each record whose last press is 0.7 s or
    more before the earliest time at which the proof can have arrived.
    Otherwise a key that counted as up, such as the Enter that closed a
    message with the flags popped, would count as down again until its next
    release.
  - Navigation keys act at each autorepeat press.
- Without key releases or proof: a press of the same answer key within 0.7 s
  of its last press, without a record and without a held answer, answers
  nothing, such as after a focus loss ended the record.
- Limits: a terminal without key releases answers 0.7 s after the last press,
  not at the press. In such a terminal, or before the first proof, a keyboard
  with a repeat delay of 0.7 s or more answers the selected prompt during a
  hold longer than 0.7 s. When the next prompt then has the selection, the
  next autorepeat press holds it, and it answers after the let-go. A hold of
  an answer key with another key pressed within 0.7 s answers, because the
  list cannot tell a hold from a tap there. A tap followed within 0.7 s by
  Ctrl-C answers before the quit, but an error exit or a closed window in
  that time loses the answer.
- Stalls: the list takes no time stamp of a key from the terminal. A press
  that waited in the input while the list stalled, such as at a slow read of
  the folder, can be older than its processing. So the window of a press
  counts from these times, which `InputWait::wait_for_input` and
  `ListState::note_keys_queued_since` set:
  - a press that ends the wait of the list for input: the end of the wait,
    which is its arrival
  - a press that the list finds waiting: the time when the list last found
    no waiting input, at a poll or at the end of a wait without input. The
    presses of one key that wait through a stall count as one hold: the
    key-down record takes them as repeats, and the answer comes 0.7 s after
    the list took the last of them. So a second press that the owner makes
    during the stall answers nothing either.
- Queue change while a press waits: `ListState::refresh` keeps the time of
  each read that changes the IDs of the entries or their order. A press of
  `a`, `d` or Enter whose earliest arrival, as Stalls above counts it, is
  before that time holds nothing, answers nothing and shows
  `Queue changed: press again`. While a question without an answer has the
  selection, the same check takes its option keys, `1` to `9` or `t`: such a
  press marks no option and opens no text. The owner pressed it while the
  screen showed the queue before the change, so it could act on a prompt that
  the owner did not see selected. Such a prompt is the oldest prompt, which
  gets the selection when the selected one leaves, or the prompt that a `j`
  read after the change selected, such as a prompt that came in that read.
  - The check runs after the key-down record, so the record takes a refused
    `a`, `d` or Enter: its repeats and its release answer nothing. It runs
    after the fire-first rule too, so a held answer that the press fires still
    fires.
  - `j`, `k` and the other keys are no change of the queue and act as usual.
    `j` then Enter in one batch answers the prompt that `j` selected.
  - No fixed quiet time: `list_pass` draws after each read, before the list
    waits for input. A press that ends a wait or that the list finds after a
    poll without input arrived after that draw and acts as usual.
  - A change of the judge state keeps the IDs and is no change of the queue.
    The fire checks and the grey buttons cover it.
- No mouse capture. A click would fire at the mouse release.
- Focus order: the list, `Approve`, `Decline`. Of the two buttons, the one
  that had the focus last stays in reach of Tab. The other gets
  `Navigation::Mouse`, so Tab moves between the list and one button. Later
  pages join this order.
- The focus starts on `Approve` for each prompt that gets the selection: `j`,
  `k`, Up, Down or a selected entry that leaves. Enter there approves. A key
  that keeps the selection, such as Up on the first entry, keeps the focus.
- A press of a grey button shakes its label one cell left and right for 300
  ms and answers nothing.
- One decision for drawn buttons: the draw of the pane decides whether the
  buttons fit and returns it with the scroll limit as `DrawnPane`.
  `ListState::show_drawn_pane` keeps it. The loop draws after each key, so the
  keys act on what the owner saw:
  - Left, Right, Tab, Shift-Tab and Enter act on a button only while the last
    draw showed the buttons.
  - A draw without the buttons moves the focus back to the list. When the
    buttons come back, the focus stays on the list.
  - Before the first draw, no key acts on a button.
  - `a` and `d` answer without a draw. Their pressed look shows only on drawn
    buttons.
- Pressed look: the `Block` of the rat-widget `Button` has one style for the
  whole border. The draw sets the colors of the edges in the buffer after the
  button.
- Small pane: clipped buttons would show neither buttons nor keys. A pane
  without room for the buttons shows the keys in one line.
- The line of the message counts in the room for the buttons, so the prompt
  keeps at least 4 lines.
- The message field is above the buttons, so the buttons stay in the
  lower-right corner of the pane.

### Judge States And Buttons

Only legacy advisory reviews keep both buttons active throughout review.
New reviews use these controls. A fill requires a decline deadline.

| State      | Approve                    | Decline                                         |
| ---------- | -------------------------- | ----------------------------------------------- |
| waiting    | grey, inactive             | grey, inactive                                  |
| in review  | grey, inactive             | grey, inactive; active for a `list_only` prompt |
| none       | active                     | active                                          |
| capped     | active                     | active                                          |
| suspicious | active                     | active; in auto modes, fills from 60 s to 65 s  |
| dangerous  | grey for 10 s, then active | active, fills for 12.5 s                        |
| not judged | active                     | active                                          |

- A fill shows a deadline of the service. The list answers nothing by itself.
- `capped`: `SAFE` with `needs approval`. An automatic approval shows
  `APPROVED` with `by the judge`. Both buttons are grey after an automatic
  answer.
- A row with a judge state other than `none` shows that state as its mark, see
  [Marks](readme.md#marks). A verdict also shows as the badge of the pane,
  with the reason and the summary below it.
- PR 4 removed the risk mark of the title call, `risks/` and `Risk` (D11): the
  verdict replaces it. A row of `none` has no mark.
- Leftovers of that mark: a service process of an earlier version can still
  write `risks/<id>` for up to 26 h. `QueueFolder::create` no longer makes the
  folder. When it exists, the leftover removal removes each file whose entry
  left, as for the other side files.
- Decline stays active during the review of a `list_only` prompt: its terminal
  shows no dialog while the hook runs.
- `a` and `d` do nothing while their button is grey. The notice names the
  button, such as `Approve is grey and takes no press`. The line of keys of a
  narrow pane shows the keys of grey buttons grey, from the same
  `ButtonLooks`.
- A message draft on an entry whose deadline ends: the deadline wins. The list
  keeps the text of the draft. It shows that the judge declined when the last
  state that it read before the entry left is `declined by the judge`. For a
  draft whose entry left, the backend sends the retained judgment in
  `Update::departures`: the service can drop the entry before the next read.
- `a`, `d` and Enter use the looks of the buttons from the last draw, as the
  focus keys do. Before the first draw, that time is 0, so `Approve` of a
  `dangerous` prompt is grey.
- Marks of the row and the pane: `waiting`, `waiting for a judge`, `in review`,
  `safe` for `capped`, `suspicious`, `dangerous`, `not judged` and
  `declined by the judge` or `approved by the judge`.
- The fill: the face of `Decline` turns light red from the left, cell by cell,
  up to the deadline.
- A question dialog has no judge state.

### In Review

- The status slots, the mark of the row and the mark in the title bar of the
  pane, show `in review` in white on blue stripes that move, with letters that
  bounce one line up and small bubbles that pop. A letter bounces only into a
  cell of the area that holds its mark: the rows of the entry in the list, or
  the pane. The mark in the title bar has no line above it in the pane, so its
  letters do not bounce, also in the stacked layout below the list.
- A flash at each `message` line: the list compares the count of messages in
  `judgments/<id>` between its reads.
- While the prompt waits for a slot: `waiting for a judge`, without motion.
- The motion counts from the time of the state in `judgments/<id>`, so two
  lists show the same frame.

### Pane

- Verdict badge: 3 lines, colored, in the upper right of the pane, one line
  below its first content line. A column of the pane at its right keeps the
  width of the badge for the whole height of the text, so the text wraps
  beside it. Below the badge: the summary of the judge, then its reason.
- The badge slides in when the list sees the verdict come. A new verdict of
  the same entry, such as the decline of the judge after `dangerous`, slides
  the badge out, then the new badge in: `DECLINED` with `by the judge`.
- An answer of the owner does not change the badge, by the decision of the
  owner of 2026-12-03 ("Float-in swap only"). The swap of the float-in to
  `LGTM!` or `DECLINED` confirms the answer. The pane does not wait for an
  effect: it moves on to the next prompt when the entry leaves the queue. A
  slide of the badge at the answer was mostly cut off, because the entry
  leaves 0 to 450 ms after the key.
- A pane too narrow for the column keeps the verdict, the reason and the
  summary as lines of text, as before PR 4.
- Buttons: a moving thick part of the border on the focused one, in place of
  the thick border. The colors of the edges stay, so the pressed look keeps
  its shading. An answer flashes the face after the pressed look.
- Title: a brightness animation over the subject while the title is pending.
  A new title pops in with a wave of brightness, then settles. The pane finds
  the rows of the title from the wrapped lines before it.
- Text: `pane_text.rs` keeps the lines of the selected entry with the count of
  wrapped rows of each line. It builds them again only when the entry, the
  width or the badge column changes. Each draw takes only the lines in view,
  so the moving border and the effects draw each frame at a small cost. One
  draw of a `Write` entry with 869 KB of text took 25 ms before and 0.5 ms
  with it, in a release build (`large_entry_draw_test.rs`).

### Float-Ins

- A stack of short messages: colored, with a light background and a
  white lower border, in the middle of the upper edge of the page area. The
  upper right holds the badge of the pane.
- After the first read, the list adds an event for each new verdict. An
  answer from the owner changes an existing event to `LGTM!` or `DECLINED`.
- Approval by the judge: the backend reads `judgments/` on every refresh. Show
  `APPROVED by the judge` once for each new ID, even on the first read.
  Each window remembers the IDs until it closes. If the stack fills while
  the approval at the top
  slides in, queue later events until the list draws the end of the slide.
- Decline of the judge: the service drops the entry within one reply of the
  decline, so a scan rarely finds that state in the entry. The backend checks
  for a retained verdict when the entry leaves. If the record is unavailable,
  it checks again on each scan for up to 10 s.
  When it says `declined by the judge`, the list adds the large `DECLINED`
  with its thud, without a badge: the entry is gone. It swaps a shown event
  of the prompt instead, without a sound. A decline that the list saw before
  the entry left adds nothing more.
- They slide in with a sparkle. A small event ends with a flash, the visible
  part of the click. Large events, `DANGEROUS` and the decline of the judge,
  are 3 lines tall and frame the word with `<!>`. They end with the drop of
  half a line, the visible part of the thud: a shadow line shows between the
  text and the border.
- Each event leaves after 10 s. An update changes it in place and starts its
  10 s again. The stack keeps at most 5, the oldest at the top.
- A float-in is drawn into a layer of its own, so the slide shows the screen
  below the part that has not come in yet.
- Sound (D6): the notify service plays the click and the thud as sounds of
  the freedesktop theme with `canberra-gtk-play`.
  - The list knows when a float-in lands. At the first pass at or after the
    end of the slide, it asks the backend to send `click <id>` or `thud <id>` to
    `sounds.socket` in the queue folder. A landing that the list notes 1 s
    late or later makes no sound. A swap makes none.
  - `approval-queue-notify` binds the socket and reads it in a thread of its
    own, so a sound does not wait for the next read of the queue.
  - It starts the player and does not wait for it. It reaps an ended player
    after each datagram and each second.
  - Two open lists send the same datagram: the service plays a sound of a
    prompt one time in 2 s.
  - One player runs at a time. The service drops a sound that comes while a
    player runs. At the reap, it stops a player that runs 3 s or longer, so a
    player that hangs keeps its tasks for at most 4 s.
  - Tasks: one `canberra-gtk-play` needs 8 tasks, its GLib and GDK threads
    included. With `TasksMax` from 1 to 6 it aborts with a core dump, with 7
    it hangs. Several players at once under `TasksMax=16` aborted or hung,
    and a hung player made the starts of `busctl` and `systemd-run` fail. The
    service itself has 6 threads: 4 with the name of the program,
    `blocking-1` and `async-io` (counted in `/proc/<pid>/task` of the program
    on a session bus of its own, without a host of tray icons). It runs
    `busctl`, `systemctl` and `systemd-run` one at a time and waits for each.
    Each has 1 task (measured for `busctl`). The need: 6 + 8 + 1 = 15 tasks.
    `TasksMax=20` leaves 5 for the threads that the bus library starts for a
    time, such as at a new connection.
  - A missing player is an error in the log and no sound. The tests start a
    stand-in program in place of `canberra-gtk-play`.
- `command_center_view.rs`, the top draw of the window, draws the stack
  through `float_ins.rs` after the page, into the page area. Its name follows
  `list_view.rs` and `tray_view.rs`. `command_center_window.rs` names the
  desktop window of the command center.

### Clocks

- Each window worker scans the folder 250 ms after its previous scan and
  after a command. The terminal takes pending updates without waiting for
  disk I/O. `list_clock.rs` bounds the wait for the next frame.
- The frame clock is about 30 ms while an effect or a fill runs. Else the loop
  waits until the next read. A review that runs and a pending title keep the
  frame clock at 30 ms for as long as they last. While only the border of a
  focused button moves, the frame clock is 80 ms, one step of the border:
  with the focus on `Approve` from the start, the border moves while any
  prompt waits.
- The effects that the list starts itself run on the monotonic clock, in
  milliseconds since the first pass (`ListClock::effects_millis`): the
  float-ins, the slides of the badge, the wave of a new title and the flash of
  a message. The start of each one is the time of the pass that saw its cause
  (`ListState::note_effects`). A step of the wall clock does not stop or
  stretch them.
- The fills and the motion of `in review` count from the times in
  `judgments/<id>`, so they run on the wall clock. The pressed look and the
  flash of a button run on the monotonic clock of the keys. `list_pass` takes
  both clocks as arguments. The draw takes the wall clock and the clock of the
  effects (`DrawClocks`).

### Pings

- As today, at the add of an entry, with the mute and the settings of
  [Notify](readme.md#notify).
- Waiting for a final verdict would delay the ping by up to 157 s.
- A `list_only` prompt without an open list waits through the review, because
  its grace starts later. Manual `antigravity` prompts are an exception and
  start the grace at once.

### Modules

- PR 1, split out of the large files:
  - `entry_text.rs`, `entry_row.rs` and `entry_pane.rs`: the text helpers, the
    rows and the pane. PR 2 adds the judge state of a row to `entry_row.rs`.
  - `list_state/key_routing.rs`: the keys, a child module, so the fields of
    `ListState` stay private
  - `locked_files.rs`, `folder_files.rs`, `entry_id.rs`, `session_store.rs`
    and `side_files.rs`: the files of the queue folder
  - `buttons.rs`, `list_clock.rs` and `list_pass.rs`: new
- Temporary files: `locked_files.rs` names each one `.<name>.<pid>.tmp`, next
  to its target. A reader removes such a file only after 60 s, also when it
  has no lock yet. A store first removes a temporary file of its own name:
  only a process that ended with the same process ID can have left it. A store
  also removes each other temporary file of its target that is older than 60 s
  and has no lock. A process that ended, such as at a crash, leaves such a
  file. A process that stalls keeps its lock, so its file stays.
- `WaitingEntry::drop` retires the entry and its files under the
  [decision lock](#decision-lock). The service compares the original request
  with the locked entry before each automatic decision.
- PR 2: `judge_state.rs`, `judge_lines.rs`, `judge_slots.rs`,
  `judge_deadlines.rs` and `judge_store.rs`. Also:
  - `review_engine.rs`: review transitions, timers, token checks and deadlines.
    Only an active review can accept a verdict or progress message.
  - `judge_review.rs`: applies the requested effects for one connection,
    including slot acquisition, token generation, storage and answer links.
  - `button_looks.rs`: button styles for the actions from `review_policy.rs`.
  - `clock_reading.rs`: one reading of the clocks of the service, the wall
    clock and the monotonic clock.
  - `list_state/judge_view.rs`: the judge part of `ListState`, a child module
    as `key_routing.rs`. Its tests: `judge_keys_test.rs`.
- The serve-loop cases of the judge go to `service_judge_test.rs`: a late
  `started`, a refused verdict, the slots, the mixed versions. The deadlines
  and the grace go to `service_deadline_test.rs`. The store retries and the
  steps of the wall clock go to `judge_review_store_test.rs` and
  `judge_review_clock_test.rs`. `judge_end_to_end_test.rs` runs the service
  program for each connection and the list in a pseudo terminal.
- PR 4: `verdict_badge.rs`, `float_ins.rs` and `effects.rs`. Also:
  - `button_effects.rs`: the moving border of a focused button.
  - `list_effects.rs`: what the list noted at its last pass and the starts of
    the effects that a change between two passes begins.
  - `pane_motion.rs`: the badge column and the motion of the pane.
  - `list_state/effects_view.rs`: the effects part of `ListState`.
  - Tests: `verdict_badge_test.rs`, `float_ins_test.rs`,
    `review_effects_test.rs`, `title_effects_test.rs`,
    `button_effects_test.rs`, `list_effects_test.rs` and `title_calls_test.rs`.
  - `button_press.rs`: one press of a button, sunken until its answer fires,
    its flash and the shake of a refused press.
  - `list_state/answer_keys.rs`: the repeats and releases of keys, the proof
    of the key releases and the window of 0.7 s for the same answer key.
  - `keyboard_modes.rs`: the push and the pop of the keyboard flags, and
    whether they are pushed.
  - `float_in_sound.rs`, `sound_socket.rs` and `sound_player.rs`: the sounds
    of the float-ins, their datagram and the player.
  - `pane_text.rs`: the lines of the pane and their wrapped rows, kept until
    the entry or the width changes.
  - Tests: `held_keys_test.rs`, `key_release_end_to_end_test.rs`,
    `held_key_end_to_end_test.rs`, `key_release_flags_test.rs`,
    `key_backlog_test.rs`, `float_in_sounds_test.rs`,
    `sound_player_test.rs`, `pane_text_test.rs` and
    `large_entry_draw_test.rs`.
- PR 6: `command_center_page.rs`, the pages, and `command_center_view.rs`,
  the tab bar and the draw of a page with the float-ins.
  `command_center_window.rs` in place of `list_window.rs`. Tests:
  `command_center_page_test.rs`, `command_center_view_test.rs` and
  `command_center_window_test.rs`.
- Answers at the key release: `list_state/held_answer.rs`, the held answer,
  and `list_state/key_down.rs`, the key-down record, child modules as
  `key_routing.rs`. `list_input.rs`: one step of the loop between two draws,
  with the poll and the read as arguments. Tests: `held_answer_test.rs`,
  `held_answer_cancel_test.rs`, `held_answer_proof_test.rs`,
  `key_down_test.rs`, `list_input_test.rs`, `question_answer_test.rs` and
  `held_answer_end_to_end_test.rs`.
- Notifications: `notification.rs` (types and pure state transitions),
  `notification/parse.rs` (wire validation), `notification/store.rs` (locked
  storage and caps), `notification/view.rs` (pure formatting using leaf helpers
  in `display_text.rs`, adding no module cycles), `queue_item.rs` (typed
  `ItemId`, `QueueItemRef` and stable two-sequence merge) and
  `list_state/items.rs` (unified queue selection and pending local dismissals).
  Tests: `notification_parse_test.rs`, `notification_test.rs`,
  `notification_store_test.rs`, `service_notification_test.rs`,
  `notification_list_keys_test.rs`, `notification_list_render_test.rs`,
  `notification_alerts_test.rs` and `notification_end_to_end_test.rs`.
- Each new module has its own test file.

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

From PR 6:

- Pages as tabs, the queue as page 1.
- A new name for the program, its window class and its desktop entry.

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
- The mark `lists/<id>` stays: an open command center counts as an open list
  on every page. The command center shows the float-ins on every page and
  answers on the queue page.

### Tab Bar

- Row 0 of the window: one tab for each page (`CommandCenterPage::ALL`), the
  tab of the shown page reversed. The page area is the rest of the window. The
  bar shows also while the queue is the only page.
- Library: the `Tabs` widget of ratatui. It has no state and draws nothing in
  an empty area. The `Tabbed` widget of rat-widget needs a `&mut TabbedState`
  in the draw. Its layout computes `area.height - 1`, which underflows at 0
  rows.
- `command_center_view.rs` draws the bar, then the page. `list_pass` passes
  the shown page and notes the drawn pane only when the page returns one. So a
  page without the pane does not move the focus off a button.
- `list_pass` applies updates on every page. The float-ins, their
  sounds and the notes of verdicts, swaps and declines do not depend on the
  page.

### Float-Ins On Every Page

The request for the command center gives the later pages as the reason for
the float-in stack, so the stack shows on every page, at the upper edge of the
page area. It does not cover the tab bar.

### Page 2

For the change that adds the second page. PR 6 adds no page keys.

- Page keys: Tab and Shift-Tab also reach the tab bar. Left and Right go to the
  bar while it has the focus and select the page there. No letter keys. Back
  to the queue takes 2 or 3 keys. `ghostty` binds `ctrl+tab`,
  `ctrl+shift+tab`, `ctrl+page_up`, `ctrl+page_down`,
  `ctrl+shift+arrow_left`, `ctrl+shift+arrow_right` and `alt+1` to `alt+9` to
  its own tabs, so the window never gets them.
- Window keys: `q`, Ctrl-C, `s`, `S`, `u` and the terminal events
  `FocusGained` and `FocusLost` act on every page. The page gets the other
  keys. On another page, the queue page gets no keys: `a` and `d` do not answer
  a prompt that the owner does not see.
- Tab reaches the bar also while the pane shows no buttons. Today
  `key_routing.rs` takes Tab and Shift-Tab only while the buttons are drawn.
- The focus of the bar belongs to the window, not to `ListState`.
- Open decision: a `list_only` prompt that waits while another page shows. A
  question dialog gets no float-in. The open list keeps the grace of the
  prompt from starting, so nothing shows that it waits. Options: show the
  queue page at a ping or at a new waiting entry, or a count of the waiting
  prompts in the label of the queue tab.

## Users

- The hook runs as the user of the session.
- The list and the service run as the owner. The judge slots belong to the
  service, so they count for both users.

## Order Of Pull Requests

1. This module: the splits of the large files. The buttons with the focus, the
   keys and the pressed look. The two clocks. No judge.
2. This module: the service takes the judge and `title_call` lines, with the
   version rules, the window of 2 s, the slots, the review deadline and the
   deadlines of the judge. It writes the `judge` field and `judgments/`. It
   sends its lines to the hook. `QueueFolder::decide` reports an existing
   answer with a typed error. The list shows the judge states and the fills.
   Without `started`, a prompt only waits 2 s longer. Its end-to-end test
   measures the time from the connect to `accepted` under load.
3. The hook: the judge.
4. This module: the badge with the summary, the float-ins with the swap, the
   effects of the review, the title animation and the button effects. Removal
   of `risks/` and `Risk`.
5. The hook: a record of each verdict and answer, for a later change of the
   rules. No change in this module.
6. This module: the pages of the command center and the new name.
7. This module: automatic approval of safe commands.

Later: telemetry.

## Limits And Risks

- Prompt text can mislead the judge. An incorrect `safe` verdict can approve
  the pending command. The service trusts the verdict for that prompt only.
- Timed declines: a wrong verdict can reject a request without the owner.
  The session gets the reason and can ask again. A `dangerous` prompt pings
  despite its 12.5 s decline deadline.
- Lockout: grey buttons for up to 2 s while waiting, up to 30 s for a slot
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
  state before, such as the grey buttons of `waiting`. The journal has the
  reason of the first failed write of each state. When the write of
  an automatic judgment still fails at the reply, the drop of the entry
  removes the file where an unlink still works, such as on a full tmpfs: the
  list shows that the prompt left. A folder that cannot be written keeps the
  old file until the folder takes writes again. The leftover removal then
  deletes the file.
- Effects: the tests check each effect in a buffer of the `TestBackend`, at
  set times. No test looks at a real terminal: the colors that tachyonfx
  mixes are RGB values, which a terminal without true color shows as the
  nearest color it has.
- Effects and keys: an effect changes no key. A key acts on the looks of the
  buttons, which the effects leave as they are.
- CPU: the 30 ms frame clock runs only while something moves. The folder reads
  stay at 250 ms.
