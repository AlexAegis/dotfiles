# Approval Queue Design

## Goal

- Fewer prompts reach the owner. Each one that does shows the reason that its
  session gives.
- A judge gives each permission prompt a verdict after it checked the reason
  and the ownership of the touched paths with the session that asked.
- The list becomes the first page of a command center, with buttons, timers, a
  verdict badge and float-in notifications.

Scope:

- No auto approval. The judge informs the owner. It declines by itself only
  through the [deadlines of the judge](#deadlines-of-the-judge).
- The hook sends each `safe` verdict as `capped`. Reason: the hook cannot yet
  tell a prompt that exists for the owner's consent from one that only lacks an
  allow rule.
- Auto approval: a design of its own, after the hook can tell the two apart.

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

- `verdict`: `capped`, `suspicious` (the judge is unsure) or `dangerous`.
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
| `{"title_call":"wanted"}` | no deadline can end the prompt: start the title call    |

- The service sends these lines only to a hook that sent `started`. An old hook
  still reads its first line as the answer.
- The answer line and the answer file keep their format.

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
- The service checks the form of a `title_call` line and stores nothing for it.
  PR 4 keeps the pending state of a title call in a side folder
  `title-calls/<id>`.

### What The Service Expects From The Hook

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

Versions mix: an update restarts only the socket. Service processes of waiting
prompts keep the old binary for up to 26 h. An open list keeps its binary until
it closes.

- New hook, old service: no `accepted` within 3 s. The hook sends `failed` and
  starts the title call as today. The old service ignores `failed`. It also
  ignores the `title_call` lines: `TitleUpdate` refuses them. The service
  ignores a refused line.
- Old hook, new service: no `started`. The entry leaves `waiting` after 2 s
  with active buttons.
- New list or notify service, old service process: its entries have no `judge`
  field, so they count as `none`.
- New list, old service process: the answer file keeps its format, so the old
  process reads every answer.
- Old list, new service: the old list does not read `judgments/`. It shows
  active buttons during a review. An answer there is an answer of the owner.
  The update notes of PR 2 ask to close and reopen the list.
- The service PR merges before the hook change, so that the feature shows when
  the hook arrives.

## Judge State Of An Entry

`judge_state.rs`, one row for each event:

| State     | Event                             | Next state                   |
| --------- | --------------------------------- | ---------------------------- |
| waiting   | `started` within 2 s of the add   | in review, `accepted`        |
| waiting   | 2 s pass                          | none                         |
| waiting   | another judge line                | waiting (ignored)            |
| none      | any judge line                    | none (ignored)               |
| in review | a slot                            | in review, `go`              |
| in review | 30 s without a slot               | not judged, `skip`           |
| in review | `message`                         | in review, flash             |
| in review | `verdict`                         | that verdict, final          |
| in review | `failed`, or a refused judge line | not judged, final            |
| in review | 125 s after `go`                  | not judged, final            |
| a verdict | the link of a judge deadline wins | declined by the judge, final |
| final     | any judge line                    | unchanged (ignored)          |

- A second `started` in review changes nothing.
- `message` and `go` keep the state `in review`, so the list shows
  `waiting for a judge` before `go` and `in review` after it.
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

`judge_deadlines.rs`, in the service. The deadlines count from the verdict
time, also while no list is open. Reasons: a decline is the safe direction.
Autonomous modes need it without the owner.

- `dangerous`: decline 12.5 s after the verdict.
- `suspicious` in the modes `auto` and `bypassPermissions`: decline 65 s after
  the verdict, a wait of 60 s and then 5 s. In other modes: no decline.
- At a deadline, the service writes the decline through the hard link of
  `answers/<id>.json`, so the first answer wins. Its message names the judge,
  such as `The judge declined: <reason>`.
- The link of the deadline wins: the service writes `declined by the judge` to
  `judgments/<id>`. Then it sends `{"judge":"auto_answer"}` and the answer
  line.
- The link of an owner answer won: the service sends that stored answer
  without `auto_answer`. `QueueFolder::answer` reports the existing answer with
  a typed error.
- The drop of the entry keeps `judgments/<id>` for that final state. The
  leftover removal removes it 10 s after the entry left, so a list that reads
  every 250 ms sees it.

### No-List Grace

The grace of a `list_only` prompt, see [Requests](readme.md#requests):

- Starts only when the judge state is final and no deadline of the judge runs.
  `none` counts as final. From then on it counts as today.
- A running deadline ends the prompt, also with no list open.
- A `list_only` question dialog has no `judge` field: `No list is open` at 3 s,
  as today.
- A `list_only` prompt of an old hook: `No list is open` at 5 s, the window of
  2 s and then the grace of 3 s.

## Title

The service decides when the title call runs. It sends
`{"title_call":"wanted"}` when the judge state is final and no deadline of the
judge can end the prompt:

- after `capped`, `not judged` and `suspicious`: the wait of 60 s of
  `suspicious` does not count as a deadline here
- for an entry without a judge, as today
- not after `dangerous`: its deadline ends the prompt in 12.5 s, unless the
  owner answers first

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
- Effects (PR 4): tachyonfx 0.25.2, a layer after the render that changes the
  colors and characters of cells over time.
- Versions at least two weeks old, pinned with `=`. Cargo.lock keeps one
  `ratatui-core`: tachyonfx needs 0.1.2, the version that the lock has.
- The transitive crates of rat-widget are in Cargo.lock at versions at least
  two weeks old. A `cargo update` lifts them.

### Buttons And Keys

Built in PR 1. The keys and the looks are in [List](readme.md#list).

- The list does not feed keys to the button. `ListState::press` takes each
  key, so the quiet time of 1 s stays for every key that answers. The button
  shows the pressed look through the `armed` flag of its `ButtonState`.
- No keyboard enhancement: the button then reports a press at the key press,
  without a sleep. With the enhancement, it waits for the release and sleeps
  for its `armed_delay`.
- No mouse capture. A click would fire at the mouse release.
- Focus order: the list, `Approve`, `Decline`. Of the two buttons, the one
  that had the focus last stays in reach of Tab. The other gets
  `Navigation::Mouse`, so Tab moves between the list and one button. Later
  pages join this order.
- The focus starts on the list, where Enter answers nothing: a stray Enter
  cannot approve.
- A new selection moves the focus back to the list: `j`, `k`, Up, Down, or
  the selected entry leaves. An Enter meant for one prompt then cannot answer
  the next. A key that keeps the selection, such as Up on the first entry,
  keeps the focus.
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

From PR 2:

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
- `capped`: a `safe` verdict that the cap lowered. The badge and the float-in
  show `SAFE`. Only the badge adds `auto approval off`: a float-in has 1 or 2
  words.
- A row with a judge state other than `none` shows that state in place of the
  risk mark, see [Risk](readme.md#risk). The pane shows the reason and the
  summary as text. PR 4 makes them the badge.
- A `none` row of an old hook keeps the risk mark until PR 4. A `none` row of a
  new hook has none: the hook stops sending a risk. PR 4 removes `risks/` and
  `Risk`.
- Decline stays active during the review of a `list_only` prompt: its terminal
  shows no dialog while the hook runs.
- A change of the judge state of the selected entry starts the quiet time, as
  a new selection does. A key meant for grey buttons then does not answer.
- A draw that shows a button of the selected entry active, after the draw
  before showed it grey, starts the quiet time too, such as `Approve` 10 s
  after a `dangerous` verdict.
- `a` and `d` do nothing while their button is grey. The notice names the
  button, such as `Approve is grey and takes no press`. The line of keys of a
  narrow pane shows the keys of grey buttons grey, from the same
  `ButtonLooks`.
- A message draft on an entry whose deadline ends: the deadline wins. The list
  keeps the text of the draft. It shows that the judge declined when the last
  state that it read before the entry left is `declined by the judge`. For a
  draft whose entry left, the list also reads `judgments/<id>`: the service can
  drop the entry before the next read.
- `a`, `d` and Enter use the looks of the buttons from the last draw, as the
  focus keys do. Before the first draw, that time is 0, so `Approve` of a
  `dangerous` prompt is grey.
- Marks of the row and the pane: `waiting`, `waiting for a judge`, `in review`,
  `safe` for `capped`, `suspicious`, `dangerous`, `not judged` and
  `declined by the judge`.
- The fill: the face of `Decline` turns light red from the left, cell by cell,
  up to the deadline.
- A question dialog has no judge state.

### In Review

- The status slot shows `In review` in white on blue moving stripes, with
  letters that bounce one line up and small bubbles that pop.
- A flash at each `message` line.
- While the prompt waits for a slot: `Waiting for a judge`.

### Pane

From PR 4:

- Verdict badge: 3 lines, colored, in the upper right of the pane, one line
  below its first content line. The layout of the pane reserves its width, so
  the text wraps around it. It slides in and out. A decision of the owner
  replaces it with an event, such as `LGTM!`. Below it: the summary of the
  judge.
- Buttons: a moving border on the focused one, in place of the thick border. A
  press also flashes the button.
- Title: a brightness animation over the subject while the title is pending. A
  new title pops in with a wave of brightness, then settles.

### Float-Ins

From PR 4:

- A stack of events of 1 or 2 words: colored, with a light background and a
  white lower border. They slide in with a sparkle and end with a click.
- Large events: 3 lines tall. They can show colored ASCII art. They end with a
  thud. The half-line effect: a shadow line and a border moved below the text.
- Each event leaves after 10 s. An update changes it in place and starts its
  10 s again.
- Example: `SAFE` or `DANGEROUS` from the judge, then `LGTM!` at the approval
  of the owner. For the swap, the first float-in found for the entry counts.
- The notify service plays the click and the thud.
- The top draw of the window in `list_view.rs` draws the stack through
  `float_ins.rs`. PR 6 moves that draw into `command_window.rs`, so the stack
  shows on every page. `list_window.rs` already names the desktop window of the
  list.

### Clocks

- The folder is read every 250 ms. The loop reads it only when 250 ms passed
  since the last read (`list_clock.rs`). One pass of the loop (`list_pass.rs`)
  notes a read at its end, so a read that takes 250 ms or longer does not start
  the next one at once.
- The frame clock is about 30 ms while an effect or a fill runs. Else the loop
  waits until the next read. In PR 1 the pressed look is the only effect.

### Pings

- As today, at the add of an entry, with the mute and the settings of
  [Notify](readme.md#notify).
- No hold until the judge state is final. Without auto approval, nearly every
  judged prompt needs the owner. A hold would delay its ping by up to 157 s.
- A `list_only` prompt without an open list waits through the review, because
  its grace starts later.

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
- `WaitingEntry` removes its files in this order: the entry file in its
  `Drop`, then, as fields in their order, the answer file, the side files and
  the lock. While the entry is in the queue, its answer file refuses a second
  answer.
- PR 2: `judge_state.rs`, `judge_lines.rs`, `judge_slots.rs`,
  `judge_deadlines.rs` and `judge_store.rs`. Also:
  - `judge_review.rs`: the review of one connection, with the timers, the
    slot, the deadlines and the lines to the hook. `service.rs` calls it.
  - `button_looks.rs`: the table of the judge states and the buttons.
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
- PR 4: `verdict_badge.rs`, `float_ins.rs` and `effects.rs`.
- Each new module has its own test file.

## Command Center

From PR 6:

- Pages as tabs, the queue as page 1. The float-in stack belongs to the window,
  so it shows on every page.
- A new name for the program, its window class and its desktop entry:
  `aegis_command_center`.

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
   sends its lines to the hook. `QueueFolder::answer` reports an existing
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

Later: auto approval, a design of its own. Telemetry.

## Limits And Risks

- Prompt text: the judge reads text that the session wrote. That text can try
  to mislead it, as for the [risk mark](readme.md#risk). Limit: no auto
  approval, so the judge can only inform and decline.
- Wrong declines: a `dangerous` verdict, or a `suspicious` one in the modes
  `auto` and `bypassPermissions`, declines without the owner. The session gets
  the reason and can ask again.
- Lockout: grey buttons for up to 2 s while waiting, up to 30 s for a slot and
  up to 125 s in review. The terminal dialog stays active, except for a
  `list_only` prompt, whose Decline stays active instead.
- Update: an old list that stays open after PR 2 shows active buttons during a
  review.
- Slots: the next service start makes a removed slot file again. While the old
  lock lives, the bound of 2 does not hold.
- Pings: a `dangerous` prompt pings, although its deadline ends it in 12.5 s.
- Clock: a step of the wall clock forward can end a deadline of the judge
  early. That ends in a decline, never in an approval. A step back delays the
  decline by the step. The other timers run on the monotonic clock.
- Store: when the service cannot write `judgments/<id>`, it writes the current
  state again at each poll until a write works. Until then, the list keeps the
  state before, such as the grey buttons of `waiting`. The journal has the
  reason of the first failed write of each state. When the write of
  `declined by the judge` still fails at the reply, the drop of the entry
  removes the file where an unlink still works, such as on a full tmpfs: the
  list shows that the prompt left. A folder that cannot be written keeps the
  old file until the folder takes writes again. The leftover removal then
  deletes the file.
- Not probed: the tachyonfx effects. PR 4 tests each one in a buffer snapshot.
- CPU: the 30 ms frame clock runs only while something moves. The folder reads
  stay at 250 ms.
