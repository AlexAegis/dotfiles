# Approval Queue

One list for the permission prompts of coding agent sessions. A hook of the
harness sends each prompt to the queue. The owner can answer it in the list or
in the terminal. The [judge](#judge) can answer eligible prompts automatically.
The first answer applies. For prompts that the terminal shows only after the
hook ends without an answer, see `list_only` in [Requests](#requests).

```text
hook of a session -> /run/approval-queue/request.sock -> approval-queue@.service -> $XDG_RUNTIME_DIR/approval-queue <- aegis_command_center
                     (group agent)                       (owner, sandboxed)         (entries, answers)                 (the command center)
```

- systemd starts one `approval-queue-serve` process for each connection to the
  socket, at most 64 at a time and 48 for one user. The process reads one
  request line, stores it as an entry and waits.
- The [backend](design.md#backend-and-clients) supplies the list with snapshots
  and records decisions. The service replies with the first answer and ends.
- When the hook closes its connection, the entry leaves the queue. The prompt
  got its answer in the terminal, or its session ended.
- Of the home folders, the process sees only the folder of its binary. Of
  `/run`, it sees only the folder of the queue. It has no network. Its memory,
  task and time limits are in `approval-queue@.service`.

Design notes, also for the planned changes: [design.md](design.md).

## Command Center

`aegis_command_center` opens the native Rune command center window. The stowed
launcher at `$XDG_BIN_HOME/aegis_command_center` coordinates with the installer
through `launch.lock` and starts the installed executable under
`$XDG_DATA_HOME/approval-queue/bin/native/aegis_command_center`:

| Invocation      | Native installation                                          |
| --------------- | ------------------------------------------------------------ |
| `--desktop`     | runs the window directly (used by the desktop entry)         |
| `--native`      | runs the window directly in the foreground                   |
| `--terminal`    | refused                                                      |
| No arguments    | starts a user unit via `systemd-run --user --collect ... --native` |
| Other arguments | runs the window directly with those arguments                |

Use `aegis_command_center --native` to run the window in the foreground, pass
display or runtime overrides (`WAYLAND_DISPLAY`, `XDG_RUNTIME_DIR`), read
standard error in a terminal or inspect the exit status. Use a disposable
`XDG_RUNTIME_DIR` for tests.

## List

The window shows the queue of waiting prompts, active notifications and
reported sessions. On wide windows it uses a two-column split; on narrow
windows the list stacks above the detail pane.

- Left: waiting prompts and active notifications, oldest first.
  - Each row shows its kind (`PERMISSION`, `QUESTION` or `NOTIFICATION`), wait
    age, title, user and folder name, tool (or producer host for a
    notification), session start and current judge state.
  - The top bar shows the queue status (`Queue stopped` with the start command
    while the socket is gone, `Stale`, command failures, scan errors, mute
    countdown and mute controls).
- Below the queue entries: one line per [reported session](#session-reports).
  Idle sessions come first, then waiting, active and open sessions; within each
  state the oldest comes first.
  - Status indicators distinguish `active` (running turn), `waiting` (background
    work in flight, with the first awaited item and count of others), `idle`
    (turn ended, elapsed time) and `open` (activity unknown, no idle timer).
- Right: the selected item in full: user, harness, permission mode, session,
  folder, guard reason, judge status and verdict details, title and tool input.
  With no item waiting, it shows `No requests waiting`. While the queue is
  stopped, the top bar shows the start command.
  - A verdict shows its label (`Safe`, `Safe, needs approval`, `Approved by
    judge`, `Suspicious`, `Dangerous`, `Declined by judge`) with the judge
    summary and reason.
  - Action buttons at the bottom (with any approval lockout or decline
    countdown shown above them): `Approve once`, `Decline` and `Message` for
    permission prompts; `Next` (until the last question), `Send answers`,
    `Decline` and `Message` for question forms; `Dismiss` for notifications.
  - Disabled buttons (during judge review, during the 10-second `Dangerous`
    approval lockout or after an automatic verdict) refuse activation and
    briefly shake.
  - Shell commands (`Bash`, OpenCode shell tools and Antigravity `run_command`)
    and `Write` / `write_file` / `write_to_file` file contents use syntax
    highlighting from `rune-kit`. An Antigravity `run_command` outside the
    sandbox also shows `sandbox: Run outside sandbox`.
  - `Edit`, `edit_file`, `replace_file_content` and `multi_replace_file_content`
    inputs render as line diffs (`-` old lines, `+` new lines).
  - Control characters and listed invisible or bidi override characters in
    `display_text.rs` show as visible escapes.
- The backend polls the queue every 250 ms and after commands.

| Key                | Effect                                                     |
| ------------------ | ---------------------------------------------------------- |
| `a`                | activates `Approve once` on the selected permission prompt |
| `d`                | activates `Decline` on a prompt or `Dismiss` on a notification |
| `m`                | opens the message field for the selected prompt            |
| `1` to `9`         | toggles an option on the selected question form            |
| `t`                | opens the typed-answer field of a question                 |
| `Left`, `Right`    | focus the primary action or `Decline` on a prompt          |
| `Tab`, `Shift-Tab` | cycle focus through the primary action, `Decline` and none |
| Enter              | activates the focused action (`Approve once`, `Decline`, `Next`, `Send answers`, `Dismiss`), or commits an open draft |
| Escape             | closes an open draft, cancels a held answer or steps back one question |
| `j`, `k`, Up, Down | select the next or previous item                           |
| PgUp, PgDn         | scroll the detail pane                                     |
| `s`                | mutes pings for 10 minutes                                 |
| `S`                | mutes pings for 1 hour                                     |
| `u`                | ends the mute                                              |
| `q`, Ctrl-C        | quit (`Ctrl-C` quits at once)                              |

- Buttons, list rows, question options and mute controls also work by pointer
  and touch.
- An answer targets the prompt by ID and snapshot revision. Decisions fire on
  key release or pointer release, and only against what the last visible frame
  drew.
- A 1-second quiet period after input, focus gain, selection, queue, verdict or
  action changes guards `s`, `S`, `u` and `q`, and after focus gain guards
  typing in an open draft. Decision keys (`a`, `d`, `Enter`) and pointer clicks
  follow the drawn-frame and release rules without that 1-second wait.
- `?` before a user name marks an unverified sender (the service verifies only
  the owner's name).
- A prompt of the tool `AskUserQuestion` with 1 to 4 questions (each with a
  distinct text and at most 9 options) renders as an interactive form with
  option selection, optional typed answers and validation against the
  500-character limit. Other prompts of that tool show their raw input with
  `Approve once` and `Decline`.
- Several command center processes share a single native instance per
  application ID (`io.github.alexaegis.aegis_command_center`). After the window
  closes, waiting prompts stay in the queue except those with `list_only`.
- Deferred from the earlier terminal client to a follow-up change: float-in
  notifications, window-triggered click/thud sound requests and the timed
  `Decline` button fill bar. The sound socket and player in
  `approval-queue-notify` remain active for that follow-up.

## Notify

`approval-queue-notify.service` runs `approval-queue-notify` in the graphical
session. It shows a tray icon and checks the entry files 2 times each second.
It pings at a cadence, so that many prompts give few pings. Each prompt counts
for at most one ping. Until then it waits for its ping:

- A prompt pings at once when no prompt waits for a ping and the last ping is
  at least 30 seconds old.
- After a ping, no ping comes for 30 seconds.
- After that time, a ping comes when 4 prompts wait for a ping, or, with
  fewer, when the oldest of them has waited 2 minutes.
- A prompt that leaves the queue before its ping counts for none.

A session that is idle for 1 minute counts as one more prompt for the cadence,
one time for each time that it goes idle. The icon counts it from then on too.
A session that gets its next turn sooner pings for nothing and shows only in
the list. An `open` session does not start an idle timer. For sessions in
several windows, see [OpenCode Sessions](#opencode-sessions).

The cadence comes from the
[`ping_throttle`](https://github.com/AlexAegis/ping_throttle) crate. The values
above are those of the preset `Normal`. The menu of the tray icon sets another
preset. At a new preset, the waiting prompts keep their wait. The quiet time
keeps its start. A restart of the service starts the cadence again: each waiting
prompt then counts as new.

The cadence counts the time that the machine runs, without the time of a
suspend.

`s` and `S` in the window mute the pings, as the menu of the icon does. The top
bar of the window and the tooltip of the icon show the minutes left. A later
mute sets a new time. While the mute lasts, no ping comes. The icon still shows
what waits. The prompts keep their wait: when the mute ends, one ping comes for
those that still wait for theirs. A mute ends at a clock time: the time of a
suspend counts. It also lasts after the list quits.

### Tray Icon

The icon is a StatusNotifierItem on the session bus, an inbox:

| Icon                          | Shows                      |
| ----------------------------- | -------------------------- |
| outline in the text color     | nothing waits              |
| white with a yellow border    | a ping, for 400 ms         |
| yellow with an attention mark | a permission prompt waits  |
| blue with a question mark     | only question dialogs wait |
| teal with a white bell        | only notifications wait    |
| yellow with a white lamp      | only idle sessions wait    |

A question dialog is a prompt of the `AskUserQuestion` tool.

While a prompt or notification waits or a ping shows, the icon has the status
`NeedsAttention`, so a desktop that hides idle icons shows it and can animate
it. A notification joins the ping cadence and flashes the tray icon when it
arrives. With high alert and a tray host, a ping containing only notifications
flashes the tray without bringing the command center to view; without a tray
host, every ping still opens the list. A session that
is idle for 1 minute pings one time. After the ping it shows only in the icon
and in the counts, without that status: a session can stay idle for hours. The
tooltip has the counts. A click on the icon brings the list to view, as steps 1
and 2 below describe. The menu of the icon:

- Open the list
- High alert: a ping also brings the list to view. Off by default.
- Mute the pings: for 10 minutes, for 1 hour, unmute
- Quit: stop the queue. See [Stop And Start](#stop-and-start).
- Cadence of the pings:

  | Preset | Quiet time | Ping for  | Or when the oldest waited |
  | ------ | ---------- | --------- | ------------------------- |
  | Often  | 10 seconds | 2 prompts | 30 seconds                |
  | Normal | 30 seconds | 4 prompts | 2 minutes                 |
  | Seldom | 2 minutes  | 8 prompts | 10 minutes                |

The high alert and the cadence do not depend on each other. Both stay over a
restart, in `settings.json` of `$XDG_STATE_HOME/approval-queue`. While no
desktop service takes the icon, or the program cannot show it, such as without a
session bus, each ping brings the list to view, as with high alert. The journal
has the reason.

### High Alert

With high alert, a ping also does this:

1. It writes `focus-list.js` with the configured client captions as a JSON
   array and loads it into KWin through D-Bus (`busctl`). The script restores
   a matching window, moves it to the current desktop and activates it. It
   matches each caption by equality, either as-is or with KWin's trailing
   ` <[0-9]+>` counter removed, raising the first match in stacking order. The
   script stays loaded for 10 seconds to catch a window that opens in that
   time. A window on all desktops stays on all desktops.
   - A negative ID in the reply of `loadScript` means that KWin did not load
     the script. The journal then has the error.
   - Then the ping calls `start`, which starts each loaded script that does
     not run yet. The ping does not start the script by the ID of the reply,
     because KWin can give that ID to two scripts.
2. When no list is open, it starts the command center as a separate user unit
   with `systemd-run --user --collect` and
   `"$XDG_BIN_HOME/aegis_command_center" --native`, keeping the window outside
   the notifier's 32 MiB memory limit and letting it outlive the notifier. See
   [Window Icon](#window-icon).

The script does not move a window between activities. A ping also opens a
window while nobody watches the screen.

On a desktop without KWin, step 1 fails and the journal has the reason. Step 2
still runs:

```sh
journalctl --user -u approval-queue-notify.service
```

### Sounds

`approval-queue-notify` keeps `sounds.socket` and sound playback through
`canberra-gtk-play` ready for planned float-in notifications (deferred to a
follow-up change; `command_center_rune` does not send sound requests yet):

| Float-in | Sound                 |
| -------- | --------------------- |
| small    | `audio-volume-change` |
| large    | `dialog-warning`      |

- When a client requests a sound on `sounds.socket` in the queue folder, the
  service starts `canberra-gtk-play` and does not wait for it.
- It plays the same sound of a prompt one time in 2 seconds, so two open lists
  give one sound.
- One sound plays at a time. A sound that comes while another plays is dropped.
  The service stops a player that still runs after 3 seconds.
- Without `canberra-gtk-play`, or without the theme, the journal has the
  failure and no sound plays.

## Requests

One JSON line, at most 65536 bytes with the newline. Only `title` and
`answer_format` are optional. A text with a limit is not empty:

| Field           | Content                                                           | Limit          |
| --------------- | ----------------------------------------------------------------- | -------------- |
| `version`       | `1`                                                               |                |
| `host`          | the harness, such as `claude-code`                                | 32 bytes       |
| `user`          | the user that the hook runs as                                    | 64 bytes       |
| `session`       | the ID of the session                                             | 128 bytes      |
| `folder`        | the working folder of the session                                 | 4096 bytes     |
| `mode`          | the permission mode of the session                                | 32 bytes       |
| `tool`          | the name of the tool                                              | 256 bytes      |
| `title`         | what the call is for, on one line, written by the sender          | 144 characters |
| `input`         | the input of the tool call, an object                             |                |
| `reason`        | why a guard hook asked, or `null`                                 |                |
| `list_only`     | `true` if the terminal shows this prompt only after the hook ends |                |
| `answer_format` | `arrays` for `AskUserQuestion` only                               |                |

With `answer_format: "arrays"`, the service checks the questions before it
adds the entry. Send 1 to 4 distinct question texts with at most 9 distinct
labels each. Texts and labels must be nonempty and contain no control
characters. Each possible selection must fit 500 characters when joined with
`, `. Reopen existing lists after an upgrade. An older service refuses this
field. An older list sends strings, which the service refuses in array mode.

The hook keeps the connection open. After its request, it can send lines of the
form `{"title":"<text>"}`: each gives the waiting prompt that title in place of
the one before, such as a summary that took time to write. The rules of the
request title apply. These change nothing: a line of another form that is not
a judge line, a title that the queue cannot store. A line of more than 2048
bytes, its newline included, ends the wait without a reply. A service before
this version ends the wait at each later byte.

A hook can also send the lines of the judge, see [Judge](#judge).

The hook ends its wait after 1 day. The reply is one JSON line:

- `{"behavior":"allow"}`, with a `message` when the owner typed one
- `{"behavior":"allow","answers":{"<question>":"<answer>"}}` for a prompt with
  questions: one answer for each question, by the text of the question. An
  answer is the label of the marked option, the owner's own text or the
  labels of several marked options and the own text joined with `, `, at most
  500 characters. A `message` comes with it when the owner typed one.
- With `answer_format: "arrays"`: each answer is a nonempty array of strings.
  The list puts the marked labels in option order, then appends any typed
  answer as one string. A single choice has one element.
- `{"behavior":"deny"}`, with a `message` when the owner typed one
- `{"judge":"approved"}` for an automatic approval, see [Judge](#judge)
- `{"error":"<reason>"}` for a refused request and for a `list_only` prompt
  while no list is open. The journal of `approval-queue@.service` has the whole
  reason:

  ```sh
  journalctl --user -u 'approval-queue@*'
  ```

The service sends no reply when the hook closes first or when nobody answers in
25 hours.

For `list_only: true`, the owner can answer in the list while the hook waits.
The judge can answer eligible prompts even without an open list. After 3
seconds without a list, the service returns `{"error":"No list is open"}` for
an unanswered prompt. The hook ends and the terminal shows the prompt.
For a permission prompt, the 3 seconds start only when the judge state is
final and no decline deadline runs. Without a judge, it gets the reply after
5 seconds, including the 2-second wait for `started`. Manual `antigravity`
prompts (requests not eligible for one-time approval) are an exception.
Without an open list, they take no judge slot and return `No list is open`
after 3 seconds unless a `dangerous` decline deadline runs.

`user` has the form of an account name: lowercase letters, digits, `_` and `-`.
The service compares it with the sender of the connection. It refuses the name
of the owner and `root` from another user. It also refuses another name from
the owner. So a request of another user does not show as a request of the
owner. The service cannot tell two other users apart: for them, the list shows
the name that the request states.

### Judge

The service takes the verdicts of a judge for each permission prompt. The
judge runs in the hook. The service gives it a slot, keeps its state and
applies its deadlines.
[design.md](design.md) has the state table and the reasons.

Lines of the hook after the request, each at most 2048 bytes with the newline:

| Line                                                              | Effect                                                  |
| ----------------------------------------------------------------- | ------------------------------------------------------- |
| `{"judge":"started"}`                                             | within 2 seconds of the request: a review starts        |
| `{"judge":"message"}`                                             | one message of the judged conversation: no state change |
| `{"judge":"verdict","verdict":"<word>","reason":"","summary":""}` | the verdict: `capped`, `suspicious` or `dangerous`      |
| `{"judge":"failed"}`                                              | no verdict: the prompt is `not judged`                  |
| `{"title_call":"pending"}`                                        | the call that writes the title runs: shows `Title pending` |
| `{"title_call":"failed"}`                                         | that call ended without a title: clears `Title pending`    |

- `reason`: at most 200 characters. `summary`: at most 400 characters.
  Neither has a character of the Unicode categories Cc and Cf.
- For a delegated shell request, `go` can include `safe_approval`: 32 random
  lowercase hexadecimal digits. Only a
  `safe` verdict echoes that field:
  `{"judge":"verdict","verdict":"safe","reason":"","summary":"","safe_approval":"<token>"}`.
  Without a token, send `capped` for `safe`.
- A judge line of another form, such as `safe` with the wrong token, ends the
  review as `not judged`, as does a line that is not UTF-8 during the review.
  A late `started` cannot start a review. A judge line before `started` or
  after a final state changes nothing.

Lines of the service, only to a hook that sent `started` in time, before the
reply:

| Line                      | When                                                       |
| ------------------------- | ---------------------------------------------------------- |
| `{"judge":"accepted"}`    | at once after `started`                                    |
| `{"judge":"go"}`          | a judge slot is free. The queue has 2 slots for all users. |
| `{"judge":"skip"}`        | no slot within 30 seconds: the prompt is `not judged`      |
| `{"title_call":"wanted"}` | once, after `capped`, `suspicious` or `not judged`         |
| `{"judge":"auto_answer"}` | right before a reply that is a decline of the judge        |

For `safe` with the token of this review, the service tries to store an
approval once. If it wins, `{"judge":"approved"}` is the entire reply. An
earlier answer wins even if the judge disagrees. A storage error returns the
prompt to the owner as `capped`. No approval changes a permission rule.

The service offers one-time approval in these cases:

- `claude-code`: a nonblank `Bash` command in `auto` mode.
- `opencode`: a bound `OpenCode: shell (sandbox)` (`execution.mode` `sandbox`)
  or `OpenCode: shell (host)` (`execution.mode` `host`, plain
  `aegis_worktree remove` or `git [-C <path>] push` without shell
  metacharacters) request in `safe-once` mode. The action must be
  `aegis_hook_ask` (so `aegis_unsandboxed_shell` stays manual). The sole
  resource must match the full nonblank command. `execution.cwd` must be an
  absolute working directory. The connector checks the native call and
  execution plan.
- `antigravity`: a `run_command` request in `safe-once` mode with a nonblank
  NUL-free `CommandLine`, an absolute NUL-free `folder` and an absent or
  absolute NUL-free `Cwd`. `BypassSandbox` must be absent or boolean.
  `execution.mode` must be `sandbox` (with `BypassSandbox` and `bound_host`
  absent or `false`) or `host` with `bound_host: true` for plain
  `aegis_worktree remove` or `git [-C <path>] push` without shell
  metacharacters. File edits, reads and `review` mode stay manual.

For `opencode`, `go` includes `manual_decline: true` even with a token.
Rejection can affect other requests in the same message. `review` uses the
same controls as `safe-once` without a token. Legacy `default` reviews keep
both buttons active until the owner answers.

For `antigravity`, `go` omits `manual_decline`: single-call rejection leaves
sibling tool calls independent. `dangerous` verdicts decline after
12.5 seconds. `suspicious` verdicts stay manual.

States and controls for new reviews (the action bar shows lockout and decline
countdowns; timed decline fill bars are deferred to a follow-up change):

| State                   | Until                                       | Approve             | Decline                                       |
| ----------------------- | ------------------------------------------- | ------------------- | --------------------------------------------- |
| `waiting`               | `started`, at most 2 seconds                | grey                | grey                                          |
| `waiting for a judge`   | a slot                                      | grey                | grey; active for a `list_only` prompt         |
| `in review`             | the verdict, at most 125 seconds after `go` | grey                | grey; active for a `list_only` prompt         |
| `safe`                  | the answer                                  | active              | active                                        |
| `suspicious`            | the answer                                  | active              | active; auto-declines in 65 s in auto modes   |
| `dangerous`             | the answer                                  | grey for 10 seconds | active; auto-declines in 12.5 s               |
| `not judged`            | the answer                                  | active              | active                                        |
| `declined by the judge` | the prompt leaves the list                  | grey                | grey                                          |
| `approved by the judge` | the prompt leaves the list                  | grey                | grey                                          |

- `safe`: the mark of `capped`. The owner decides.
- Auto modes: `auto` and `bypassPermissions`.
- A prompt without a judge, such as one of a hook before the judge, has the
  state `none` after the 2 seconds, with active buttons.

Deadlines for single-request declines (`claude-code` and `antigravity`), from
the verdict time, even when no list is open:

- `dangerous`: the service declines the prompt after 12.5 seconds.
- `suspicious` in the `claude-code` auto modes: the service declines it after
  65 seconds.
- The decline is an answer file with the message
  `The judge declined: <reason>`, or `The judge declined` for an empty reason.
  The first answer applies: an answer of the owner before the deadline wins.
  The list shows `declined by the judge` for a prompt that the judge declined.
  An open message field on that prompt keeps its text.

### Marks

Each prompt row in the queue list shows its judge label (`Waiting for review`,
`Review in progress`, `Not reviewed`, `Safe`, `Safe, needs approval`,
`Suspicious`, `Dangerous`, `Approved by judge` or `Declined by judge`) beside
its kind, truncating when the row is narrow. The detail pane shows the full
verdict card with that label, summary and reason, or `Review in progress` with
the judge message count while a review runs.

A title line of a hook before the judge can have the key `risk`, such as
`{"title":"<text>","risk":"ok"}`. The service takes the title and ignores the
key: the verdict of the judge replaces that mark.

### Session Reports

A hook can also report the state of its session, on a connection of its own.
The line names its kind, which no request does:

| Field            | Content                                                         | Limit                         |
| ---------------- | --------------------------------------------------------------- | ----------------------------- |
| `version`        | `1`                                                             |                               |
| `kind`           | `session`                                                       |                               |
| `host`           | the harness, such as `claude-code`                              | 32 bytes                      |
| `user`           | the user that the hook runs as, an account name as in a request | 64 bytes                      |
| `session`        | the session ID: letters, digits, `-` and `_`                    | 128 bytes                     |
| `folder`         | the working folder of the session                               | 4096 bytes                    |
| `pid`            | the process of the session: the sender or a process above it    |                               |
| `state`          | `active`, `waiting`, `idle`, `open` or `ended`                  |                               |
| `sent_at`        | milliseconds since 1970 at which the hook wrote the line        |                               |
| `waits_for`      | optional: what a waiting session waits for                      | 16 items, 144 characters each |
| `seconds_ago`    | optional: the seconds for which the session already has `state` | 86400 seconds                 |
| `unless_waiting` | optional, `true` with `idle`: replaces no waiting state         |                               |
| `activity_id`    | optional: identifier of the activity period                     | 32 lowercase hex digits       |

With `activity_id`, keep both directions of the socket open. Send one line
only. After storage or removal the service replies with
`{"activity_id":"<id>"}`. A report that would leave an earlier state in place
gets an error. Serialize reports per session. On a missing receipt, close the
connection before retrying the current period with a fresh `sent_at`.
Use the same ID for retries and a new ID at each change of activity, including
`ended`. A new idle period resets the timer and can ping again even if the
queue missed an intervening turn.

Without `activity_id`:

The hook keeps the connection open until the service closes it: the service
checks the sender while it runs, and refuses the line of a sender that ended.
The service stores the state in place of the one before and sends no reply. A
state that stays keeps its start. `ended` removes the state. These lines change
nothing and get no reply:

- a line with a `sent_at` before that of the stored state. Each line comes on
  its own connection, so two lines of one session can arrive in the other
  order. A stored `sent_at` more than 5 seconds after the time of the
  service, as after a step back of the clock, does not count.
- a line with `unless_waiting` for a session that waits

A refused report gets `{"error":"<reason>"}`:

- a line of another form
- a `user` that the sender is not, by the rule of a request
- a `pid` that names neither the sender nor a process above it, or that names
  process 1. The state leaves when that process ends, so a sender cannot keep
  a state for longer than a process that it comes from. The service does not
  compare user IDs for this: in its unit, every other user has one ID. It
  only refuses a process of the owner from another sender.
- a `sent_at` more than 5 seconds after the time of the service
- `unless_waiting` with a `state` other than `idle`
- a session whose stored state has another user
- a new session beyond 64 sessions with a state for the owner, or 64 in total
  across other users. An unreadable state counts against both limits until the
  service can read it.

Limit: `pid` and the sender must be process IDs in the PID namespace of the
service. The service refuses the report of a hook in another PID namespace, or
takes it for a wrong process.

#### OpenCode Sessions

For `host: "opencode"` with `activity_id` and a `session` of the form
`<root>-<server>`, the list and tray count one session per root, user name and
verification status. The server ID is exactly 32 lowercase hex digits. The
service verifies only the owner's name. Each server still has its own file,
PID check, receipt and place in the limit of 64. `ended` removes only that
server's report.

- A running turn takes precedence over a wait. Both take precedence over
  `open` and `idle`. The newest report of the winning state supplies the folder
  and wait details. At equal send times the greater session ID wins.
- Without known work, different folders give `open` with the newest folder.
  Even when the folders agree, `open` takes precedence over `idle`.
- The first idle period starts at the latest idle start among the reports.
  Adding or removing a server keeps the timer and any past ping while an
  unchanged idle report remains. A changed idle period on a remaining server
  or a complete replacement starts a new timer at the latest start among
  new and changed idle reports.
- A turn or wait ends the idle period. An `open` state or an unreadable
  report suspends the tray count and ping. The notifier still checks changes
  to readable idle reports. It remembers an unreadable report's period until
  the file becomes readable or leaves.

### Notification Reports

A hook, harness or script can send keyed notifications that stay visible until
remotely dismissed, locally dismissed, expired or (when bound to a `pid`) until
their process exits. Each report is one JSON line naming
`"kind":"notification"`.

Active payload (`"state":"active"`):

| Field      | Content                                                        | Limit          |
| ---------- | -------------------------------------------------------------- | -------------- |
| `version`  | `1`                                                            |                |
| `kind`     | `notification`                                                 |                |
| `state`    | `active`                                                       |                |
| `id`       | notification ID: letters, digits, `-` and `_`                  | 128 bytes      |
| `host`     | the producer, such as `antigravity` or a script name           | 32 bytes       |
| `user`     | the sending user, an account name as in a request              | 64 bytes       |
| `pid`      | optional process at or above the sender; binds lifetime        |                |
| `ttl_secs` | optional lifetime when `pid` is omitted; default and max 86400 | 1..86400       |
| `sent_at`  | milliseconds since 1970, at most 5 s ahead of the service      |                |
| `title`    | one line without control characters                            | 144 characters |
| `body`     | optional non-empty detail text                                 | 8192 bytes     |
| `session`  | optional session ID: letters, digits, `-` and `_`              | 128 bytes      |
| `folder`   | optional non-empty working folder path                         | 4096 bytes     |

Dismissed payload (`"state":"dismissed"`): `version`, `kind`, `state`, `id`,
`user`, optional `pid` and `sent_at`. Unknown fields are refused on both forms.

- Verified owner notifications are keyed as `own.<id>` and other users as
  `other.<user>.<id>`, so users cannot collide or dismiss each other's items.
- Up to 64 active notifications and 256 tombstones are kept per bucket (owner
  vs other users combined). Tombstones evict oldest-first so they never block
  new active notifications.
- Local dismissal in the command center hides the active incident until a
  remote `dismissed` arrives, the bound `pid` exits, the TTL ends or 24 hours
  (`86400` s) pass.
- Fixed-ID producer contract: use a distinct `id` per incident, or wait for the
  `dismissed` connection to close and send the next `active` with a strictly
  greater `sent_at` (`active.sent_at > dismissed.sent_at`).

## Files

`$XDG_RUNTIME_DIR/approval-queue`, for the owner only. A prompt `<id>` is the
add time in nanoseconds since 1970, the process ID and `-2`. A list `<id>` has
no `-2`. IDs sort by age. A process gives a locked file its final name only
after it took the lock and wrote the content, so no reader takes the new file
for the leftover of a process that ended. A temporary file without a lock goes
only after 60 seconds: its process takes the lock right after it creates the
file.

- `entries/<id>.json`: one waiting prompt. Its service process keeps a lock on
  the file. The backend removes an unlocked entry under its decision lock.
- `decisions/<id>`: the [decision lock](design.md#decision-lock) for judgment
  updates, answer validation, linking and removal of the entry.
- `titles/<id>`: the later title of that entry, when its hook sent one. The
  service process removes it with the entry.
- `title-calls/<id>`: `pending` while the hook of that entry writes its title,
  from `{"title_call":"pending"}` to its title line or
  `{"title_call":"failed"}`. The service process removes it with the entry.
- `risks/<id>`: the risk mark of a service process of an earlier version. The
  service creates no such folder. The lists and the service processes remove
  each file whose entry left.
- `judgments/<id>`: the state of the judge for that entry, with its time in
  milliseconds since 1970, after the first state. The first state, `waiting`,
  is the field `judge` of the entry file. The service process removes the file
  with the entry, except after an automatic answer. The next list read, tray
  refresh or new prompt after 10 seconds removes the retained file.
- `judge-slots/0`, `judge-slots/1`: the slots of the judge. A service process
  keeps a lock on one while its judge runs. The files stay.
- `answers/<id>.json`: `{"behavior":"allow"}` or `{"behavior":"deny"}`.
  An automatic approval stores the same allow as a manual approval. Only
  the reply to the hook uses `{"judge":"approved"}`. An allow for a prompt
  with questions includes `answers`. A `message` from the owner can accompany
  either answer: one line of at most 500 characters. The file stays until
  its entry leaves, so the queue refuses a second answer.
- `sessions/<session>.json`: session activity, start time and optional activity
  ID. Writers lock the sessions directory. The list and `approval-queue-notify`
  remove states of dead processes only when they can take the same lock
  without waiting. An I/O error leaves the file in place.
- `notifications/<key>.json`: stored active notifications and short tombstones
  (`own.<id>` or `other.<user>.<id>`). Both the list and `approval-queue-notify`
  prune expired, dead-PID and stale temporary files.
- `notifications.lock`: lock file coordinating notification writers and pruning.
- `lists/<id>`: the mark of one open list. Its list keeps a lock on the file. A
  service process and `approval-queue-notify` remove a mark that no process
  locks.
- `focus-list.js`: the KWin script of the last ping.
- `icons/`: the icons of the tray, as an icon theme folder.
- `pings-muted-until`: the end of a mute, in seconds since 1970.
- `sounds.socket`: the datagram socket of `approval-queue-notify` for planned
  float-in sound requests (`click <id>` or `thud <id>`).

`$XDG_STATE_HOME/approval-queue`:

- `settings.json`: the high alert and the cadence preset of the menu.

## Install

`pont -fx approval-queue` builds the programs with the locked dependencies and
installs them to `$XDG_DATA_HOME/approval-queue`. Its root step creates
`/run/approval-queue` through `/etc/tmpfiles.d/approval-queue.conf`. The module
applies only to writable dotfiles on a systemd machine where the `agent` group
exists.

- The build uses the target folder `$XDG_CACHE_HOME/approval-queue/target`, so
  the module folder gets no `target` folder.
- The installer builds and checks all three programs in a staging folder,
  moving the native window executable to `bin/native/aegis_command_center`
  (with no alias at `bin/aegis_command_center`) before stopping any service or
  window.
- `install.lock` serializes installer runs and `launch.lock` coordinates the
  launcher with directory swaps. During the switch, the installer writes a
  versioned `switching` marker, stops the notifier, the socket and any active
  or queued prompt services (returning waiting prompts to their session
  terminals), stops verified running windows (`SIGTERM`, then `SIGKILL` after
  3 s), waits up to 2 s for exclusive `launch.lock`, moves `bin` to
  `bin.previous` and checks for remaining locks and processes. The wait covers a
  killed window, whose lock the kernel can release shortly after the program is
  gone. If the lock stays taken, the installer stops and restores the prior
  units.
- After publishing the staged set into `bin`, the installer clears unit start
  limits and restart counters, starts the socket and (in a graphical session)
  the `Type=exec` notifier, and verifies both units immediately and 1 second
  later (`active`/`listening` socket; `active`/`running` notifier with
  `NRestarts=0` and unchanged nonempty `InvocationID`).
- After startup verification succeeds, the installer clears `switching`,
  disposes `bin.previous`, releases `launch.lock` and reopens the window via
  `systemd-run --user --collect "$launcher" --native` if one was open before
  the switch.
- On failure or interruption, rollback preserves any request accepted on the
  new set and restores `bin.previous` and prior unit states once idle, then
  clears `switching`, releases `launch.lock` and reopens via `--desktop`.

If a command center window was not reopened automatically (such as outside a
graphical session or from another binary path), reopen it after the update
before sending `open` reports. An older reader can remove a state file it
cannot parse.

A session needs a hook of its harness to write requests to
`/run/approval-queue/request.sock`.

## Window Icon

The native window sets its application ID to
`io.github.alexaegis.aegis_command_center` and title to
`aegis_command_center`. The module installs the desktop file of that ID to
`$XDG_DATA_HOME/applications` (`Exec=aegis_command_center --desktop`,
`Terminal=false`) and the window icon to `$XDG_DATA_HOME/icons` under the same
name: the shape of the empty queue in fixed colors, so it says nothing about
what waits. The desktop entry `Command Center` opens the command center from
the application menu (searchable by `approval`, `queue` or `permission`) via
the stowed `aegis_command_center` launcher on `PATH`.

The name of the window icon is no tray icon name and no such name cut at a `-`,
such as `approval-queue`, also with `-symbolic`. For a name that a theme does
not have, the icon loader of KDE tries the name cut at each `-` in that theme.
It does so in each theme before the folder of the tray icons. An installed icon
`approval-queue` then shows in place of each tray icon.

Limits:

- The icon of the window does not change with what waits, as the tray icon
  does.

## Stop And Start

`Quit: stop the queue` in the menu of the tray icon stops the socket, the
service process of each waiting prompt and the tray program. No new prompt comes
to the queue. Each waiting prompt stays in the terminal of its session. An
open window stays open. While the socket is gone, the top bar shows
`Queue stopped` with the start command below, and an empty detail pane shows
`No requests waiting`. The backend looks for the socket file and does not
connect: each connection starts a service process. A socket file that a crash
of the user manager left behind counts as a running queue.

The stop lasts until the tray program starts again, such as at the next login.
Its unit starts the socket too. To start the queue before that:

```sh
systemctl --user start approval-queue.socket approval-queue-notify.service
```

To stop it from a shell:

```sh
systemctl --user stop approval-queue.socket 'approval-queue@*.service' approval-queue-notify.service
```

## Limits

- The program knows whether a desktop service takes tray icons, not whether a
  panel draws them. While the panel is down and that service runs, a ping
  without high alert shows nothing.
- A process of the owner can write an answer file. The folder of the queue has
  the protection of the owner's other files, not more. A user of the `agent`
  group cannot read or write it.
- An entry shows what its hook sent. A user of the `agent` group can send a
  request for a call that no session waits for. An answer to it has no effect.
- The service cannot see why a hook keeps its connection. An entry whose prompt
  got its answer elsewhere stays until its hook closes the connection.
- The socket accepts 64 connections at a time. A further prompt stays only in
  the terminal of its session. The default poll limit of systemd applies: after
  150 connections in 2 seconds, the socket takes the next ones when that time
  ends.
- A request longer than 65536 bytes gets an error reply. Its prompt stays only
  in the terminal.
- A `list_only` prompt waits while a list is open, also a list that nobody
  watches. Its terminal shows no prompt in that time.

## Check

```sh
systemctl --user status approval-queue.socket
printf '%s\n' '{"version":1,"host":"check","user":"'"$USER"'","session":"check","folder":"/","mode":"default","tool":"Bash","input":{"command":"true"},"reason":null,"list_only":false}' |
	socat -,ignoreeof UNIX-CONNECT:/run/approval-queue/request.sock
printf '%s\n' '{"version":1,"kind":"session","host":"check","user":"'"$USER"'","session":"check","folder":"/","pid":'"$$"',"state":"idle","sent_at":'"$(date +%s)000"'}' |
	socat -,ignoreeof UNIX-CONNECT:/run/approval-queue/request.sock
printf '%s\n' '{"version":1,"kind":"notification","state":"active","id":"check-1","host":"check","user":"'"$USER"'","ttl_secs":300,"sent_at":'"$(date +%s%3N)"',"title":"Check notification"}' |
	socat -,ignoreeof UNIX-CONNECT:/run/approval-queue/request.sock
printf '%s\n' '{"version":1,"kind":"notification","state":"dismissed","id":"check-1","user":"'"$USER"'","sent_at":'"$(date +%s%3N)"'}' |
	socat -,ignoreeof UNIX-CONNECT:/run/approval-queue/request.sock
```

The second command waits. The command center shows its request. An answer there
prints the reply and ends the command. The third command reports an idle session
without a reply. Send `"state":"ended"` to clear it. The fourth and fifth
commands send and remotely dismiss a notification using millisecond timestamps.

In `approval-queue`:

- `cargo build --locked --no-default-features --bin approval-queue-serve`
  builds the service alone.
- `cargo test --locked -p command_center_backend` exercises the
  [window contract](design.md#window-contract) without a desktop.
- `cargo test --locked -p command_center_rune --no-default-features` tests the
  shared native view without desktop integration.
- `cargo test --locked -p approval-queue --features rune-devtools --test rune_projection_test --test rune_queue_test`
  tests projected requests and disposable-queue flows in the headless Rune
  runtime.
- `cargo test --locked --workspace` runs the full workspace suite, including
  request parsing, queue files, end-to-end service flows, tray activation,
  sound socket/player checks, launcher modes and installer upgrade/rollback
  recovery.

The tests of `approval-queue-notify` run it with stand-ins for `busctl` and
`systemd-run`. The tests of the sounds start a stand-in for
`canberra-gtk-play`, so no test plays a sound. The tests of the tray run it on
a session bus of their own (`dbus-daemon`) and click its menu through D-Bus
(`busctl`). They and the tests of the sound socket fail where a sandbox refuses
unix sockets. Automated tests do not run KWin, Wayland/X11 compositors,
`canberra-gtk-play` or a desktop panel.

To see a ping, send the request above: the icon flashes, then turns yellow.
With high alert and no open list, the native command center window opens and
gets the focus.
