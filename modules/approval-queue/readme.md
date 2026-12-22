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

`aegis_command_center` opens the command center in a terminal. Its first row
is a tab bar with one tab for each page. The tab of the shown page is
reversed. Pages:

- `Queue`: the [list](#list) of the waiting prompts.

The float-ins of [Motion](#motion) show on every page, in the middle of the
upper edge of the page, below the tab bar.

## List

The `Queue` page shows the list. In a terminal of at least 100 columns, the
list has two columns. In a narrower terminal, the left column is above the
right one.

- Left: one entry for each waiting prompt or active notification, the oldest
  first.
  - Line 1: the kind, `PERMISSION`, `QUESTION` or `NOTIFICATION`. At the right:
    how long the item waits, or its outcome, `approved`, `declined` or
    `dismissed`. A list too narrow for both leaves out the wait.
  - Line 2: the title of the request. For a request without one: the tool with
    the command or the file of the call, else with the whole input, at most
    144 characters. At the right: the state of the judge, see
    [Judge](#judge). The title moves while its hook writes a better one, see
    [Motion](#motion).
  - Line 3: for a prompt, user, tool, name of the folder and start of the
    session ID; for a notification, user, host and optional folder name and
    session start.
  - The border counts the entries above and below the shown ones. Its lower
    edge shows `queue stopped` while the socket is gone, see
    [Stop And Start](#stop-and-start), else how long the pings are muted.
- Below the entries: one line per [reported session](#session-reports).
  The border shows the total and `below: N` when N lines do not fit. Sessions
  use up to half the left column. In a narrow terminal they use up to half the
  space below the prompt list. Idle sessions come first, then waiting, active
  and open sessions. Within each state, the oldest comes first.
  - Lamp:
    - green `[##]`: active, a turn runs
    - green `[# ]`: waiting, no turn runs and something that the session
      started still runs, such as a build or a wait for a CI run
    - yellow `[##]`: idle, the turn ended with nothing in flight
    - empty `[  ]`: open, activity unknown
  - Then: folder name, state, user and start of the session ID. All states
    except `open` show elapsed time. `waits` also shows the first thing that
    the session waits for and the count of the others.
- Right: the selected prompt in full: user, harness, permission mode, session,
  folder, the reason of a guard hook that asked, the state of the judge, the
  title and the input of the tool. A `description` or `toolSummary` of the
  input that equals the title is not shown again. The border counts the lines
  above and below.
  With no prompt: `No prompt waits`, or, while the queue is stopped, first the
  command that starts it, so that a small pane still shows it.
  - A verdict shows as a badge of 3 lines in the upper-right corner, one line
    below the first line of the prompt, with the summary and the reason of the
    judge below it. The text of the prompt wraps beside that column. A pane
    with fewer than 50 columns inside shows the verdict, its reason and its
    summary as lines of text in place of the badge. See [Motion](#motion).
  - Below the prompt: a green `Approve` and a red `Decline` button in the
    lower-right corner, each 3 lines tall with its border, with the key `m` at
    their left. The upper and left edges of a button are light, the lower and
    right edges dark. On the border of the focused button, a thick part of 4
    cells moves around. A press shows the button sunken until its answer
    comes: the light and dark edges swap, the background gets lighter and the
    label moves one cell to the right. Then its face flashes light for 200 ms.
    A cancelled answer ends the sunken look without the flash. A pane with fewer
    than 23 columns or 7 lines inside, or 8 lines with a message, shows the
    keys `a`, `d` and `m` in one line in place of the buttons. A question
    dialog shows its keys in one line.
  - A button is grey while the judge keeps it from an answer, see
    [Judge](#judge). A grey button takes no press: its label shakes left and
    right for 300 ms. The line of keys shows the
    key of a grey button grey too. Before a decline of the judge, the face of
    `Decline` fills in light red from the left, up to the deadline.
  - For a `NOTIFICATION`: user, harness, optional session and folder, title and
    optional body, with a cyan `Dismiss` button in the lower-right corner (or
    the key `d` in one line when the pane has fewer than 11 columns or 7 lines
    inside). `d` or Enter on the focused `Dismiss` button dismisses it locally
    with the same key-release and focus-loss rules as prompt answers. `a` and
    `m` show a notice instead.
  - Shell commands (`Bash`, OpenCode shell tools and Antigravity
    `run_command`) have the colors of a shell script. An Antigravity
    `run_command` outside the sandbox also shows `sandbox: Run outside sandbox`.
  - The content of `Write` and Antigravity `write_file` / `write_to_file` calls
    has the colors of the language that the extension of its file names, from
    the default syntaxes of `syntect`. A TypeScript file has the colors of
    JavaScript. The content of a file with another extension, or without one,
    has no colors.
  - The two texts of `Edit` and Antigravity `edit_file` (`Target`/`Replacement`
    or `Edits`), `replace_file_content` and `multi_replace_file_content` calls
    show as diffs under `change` (or numbered `change N` entries): `-` and red
    for a line of only the old text, `+` and green for a line of only the new
    one. A line of both texts shows after a blank. When the product of the line
    counts of both texts without their common first and last lines is above
    4000000, the diff shows those old lines, then those new ones. An input with
    a field `change` shows both texts as they are.
  - The colors are those of the terminal. A comment is dim. A tab shows as
    `\t`. Each other control character shows as its escape. A command or a
    content with a line above 4096 bytes has no colors. After 250 ms, the lines
    that follow have none. The list keeps the lines of the last prompt that it
    drew, so it colors a long script one time and not at each draw.
- The backend reads the queue 250 ms after its last read and after a command.
  While something moves, the list draws every 30 ms: a press, the fill
  of `Decline`, a review, a pending title and each motion of
  [Motion](#motion). While only the border of a focused button moves, it draws
  every 80 ms.

| Key                | Effect                                                     |
| ------------------ | ---------------------------------------------------------- |
| `a`                | presses `Approve`: approves the selected prompt            |
| `d`                | presses `Decline` on a prompt or `Dismiss` on notification |
| Enter              | presses the focused button                                 |
| Left, Right        | focus `Approve`, `Decline`                                 |
| Tab, Shift-Tab     | move the focus between the list and the buttons            |
| `m`                | opens the message for the answer to the prompt             |
| `j`, `k`, Up, Down | select                                                     |
| PgUp, PgDn         | scroll the selected prompt                                 |
| `s`                | mutes the pings for 10 minutes                             |
| `S`                | mutes the pings for 1 hour                                 |
| `u`                | ends the mute                                              |
| `q`, Ctrl-C        | quit                                                       |

- An answer names its entry by ID. The selection stays on its entry while other
  entries come and go.
- When the selected entry leaves, the oldest entry gets the selection.
- The focus starts on `Approve` for each prompt that gets the selection, so
  Enter approves it. Tab moves the focus to the list and back to the button
  that had it last. `a` and `d` press their button and leave the focus where
  it is. Left, Right, Tab and Shift-Tab move the focus only while the pane
  shows the buttons. The focus goes back to the list when the pane stops
  showing the buttons, such as in a smaller window, and stays there when they
  come back. In an open message or own answer, and in a question dialog, Enter
  keeps its meaning.
- The list does not capture the mouse, so the terminal keeps its text
  selection. A click on a button does nothing.
- `a`, `d` and Enter on a button answer when the key goes up, also right after
  a new selection, a new state of the judge or a ping. The button stays sunken
  from the press until the answer. So do the Enter at the last question and
  the `d` of a question, without a sunken button.
- In a terminal with the keyboard protocol of kitty, such as `ghostty`, the
  list turns on the reports of key releases and repeats, and turns them off
  when it quits. The answer then comes 50 ms after the release of its key. A
  loss of the window focus in that time cancels it. A press of any key in that
  time answers first, then acts. While a message or own answer is open,
  the reports are off, so AltGr and dead keys type their characters.
- While `a`, `d` or Enter is down, more presses of it do nothing: the repeats
  of a held key, also the press events by which `ghostty` repeats it. So in a
  terminal with key releases, after the first release or repeat, a held key
  answers at most the prompt that had the selection at its press, also when
  that prompt leaves the queue. Without them, a keyboard that repeats a key
  only after 0.7 seconds or more can answer during a long hold, as the limits
  in [design.md](design.md#buttons-and-keys) describe. The other keys repeat
  as usual.
- In a terminal with key releases, while the key of an answer is down, another
  key cancels the answer with the notice `Answer cancelled`, and so does a loss
  of the window focus. When the key that cancels is `a`, `d`, Enter or Esc, it
  does nothing else. The other keys act as usual. Ctrl-C quits without the
  answer.
- In a terminal without key releases, a key counts as down until 0.7 seconds
  after its last press, and the answer comes at that time. A press of the same
  key before then does nothing, with the notice
  `Same key within 0.7 s: release it first` while no answer waits. A press of
  another key answers first, then acts. A loss of the window focus does not
  cancel the answer. A press that waited in the input while the list was busy
  counts from the time when the list last found no waiting input. So the
  repeats that wait through a stall of the list count as one hold, and the
  answer comes 0.7 seconds after the list took the last of them. The list uses
  this rule also in a terminal with the protocol of kitty until the first key
  release or repeat arrives, at the start and after a message or own answer
  closes. There a loss of the window focus cancels the answer.
- A press of `a`, `d` or Enter that can have arrived before the list read a
  change of the queue does nothing, with the notice
  `Queue changed: press again`. While a question without an answer has the
  selection, the same applies to its option keys: `1` to `9` or `t`. A change is
  a prompt that left or came, or a new order. Such a press waited in the input
  while the list was busy, so it could act on a selection that the owner did
  not see. Its release and its repeats answer nothing either. A press after
  the draw of the changed queue acts as usual, and so do `j`, `k` and the
  other keys. A move by `j` or `k` is no change of the queue: `j` and Enter
  typed together answer the prompt that `j` selected.
- A press of `a`, `d` or Enter within 0.7 seconds of the last press of the same
  key, after the list stopped taking that key as down, such as at a loss of
  the window focus, answers nothing, with the notice
  `No answer: the same key came again within 0.7 seconds`. In a terminal with
  key releases, this rule ends with the first release or repeat.
- The list takes `s`, `S`, `u` and `q` only after 1 second without a key press,
  pasted text, a new selection by the list, a new state of the judge for the
  selected prompt, a grey button of that prompt that turned active or a new
  focus of its window. A key that the list does not use counts as a key press
  too.
- A ping gives the window of the list the focus. Keys that the owner types for
  another window in the second after that change no mute and do not quit with
  `q`. An open message or own answer then takes a key or pasted text only
  after 1 second without either. A terminal that does not report the focus
  gives no such second.
- A key without a function gets a notice with its name, such as
  `Key Alt+a has no function`.
- With Caps Lock on, `s` arrives as `S` and mutes for 1 hour.
- `a`, `d` and Enter on a button act on the buttons as the last draw showed
  them: a grey button answers nothing, with the notice
  `Approve is grey and takes no press` or the same for `Decline`. Its label
  shakes. So does a button that turns grey before its answer comes.
- An answer comes only while its prompt has the selection, waits in the queue
  and has no answer. Else the notice names the reason, such as
  `No answer: the prompt left the queue`.
- `m` opens the message field above the buttons. Each key is then text of the
  message, also when the prompt leaves the queue in that time. Enter or Esc
  closes the field and keeps the text of at most 500 characters. The next answer
  to that prompt sends the message with it: a press of `Approve` or `Decline`,
  or the answers to its questions. `m` opens the text again. An empty text takes
  the message away. The field shows the whole message, but leaves at least 4
  lines of the pane for the prompt, except in a pane with fewer than 6 lines
  inside, where the field keeps 1 line. In a pane too small for it, the field
  shows the end of a message that the owner types and the start of a kept one,
  and the border of the pane counts the lines that do not show. A message whose
  prompt left shows in the footer and is dropped when it closes.
- A key with Ctrl or Alt is not its plain key: Ctrl-D is no `d`. Ctrl-C quits.
- Pasted text is text of an open message or own answer and no key. A terminal
  without bracketed paste sends pasted text as keys.
- `?` before a user name: the service could not verify the name. It verifies
  only the name of the owner.
- Control characters of a request show as escapes, such as `\u{1b}`. So do the
  blank and invisible characters that `display_text.rs` lists, such as the
  direction overrides. Unicode has more such characters than that list.
- A prompt of the tool `AskUserQuestion` with 1 to 4 questions, each with a
  text of its own and at most 9 options, shows one question after the other:
  - `1` to `9` mark an option or take its mark away. A question with one
    answer keeps one mark.
  - `t` opens an own answer as text. Enter keeps it, Esc closes the text
    without a change. After `t`, each key is text of the answer, also when the
    prompt leaves the queue in that time. A question with one answer takes
    the own answer in place of a mark. A question with several answers takes
    it after its marked options.
  - Enter shows the next question when the current one has an answer. Esc
    shows the question before. The marks stay while another prompt is
    selected.
  - Enter at the last question sends the answers. `d` declines the prompt, as
    for a permission prompt. `a` does not answer a question.
  - Another prompt of that tool, such as one with an option that the queue
    does not take as an answer, shows as its input, with the buttons of a
    permission prompt. An approval there leaves the dialog to the terminal.
- Several lists can run at the same time. The queue takes the first answer to a
  prompt and refuses a later one.
- After the last list quits, the prompts stay in the queue, except those with
  `list_only`.

### Motion

Motion changes only what the list shows. No key acts in another way while
something moves. The list answers nothing by itself.

- Badge of a verdict:

  | Verdict                 | Badge                                 |
  | ----------------------- | ------------------------------------- |
  | `capped`                | `SAFE` and `needs approval`, green    |
  | `approved by the judge` | `APPROVED` and `by the judge`, green  |
  | `suspicious`            | `SUSPICIOUS`, yellow                  |
  | `dangerous`             | `DANGEROUS`, red                      |
  | `declined by the judge` | `DECLINED` and `by the judge`, red    |

  The badge slides in from the right in 300 ms when the verdict comes while
  the list is open. A new verdict of the same prompt slides the badge out in
  200 ms, then the new badge slides in. The verdicts that the list finds at
  its first read show at once. An answer of the owner does not change the
  badge: the float-in of the prompt shows the answer.

- Float-ins: a short message in the middle of the upper edge of the
  page, on a light background with a white lower edge. A verdict that comes
  while the list is open adds one: `SAFE`, `SUSPICIOUS` or the large
  `DANGEROUS` of 3 lines. The decline of the judge adds the large `DECLINED`,
  also when the prompt left the queue before the list read that state. Each
  new one goes below the others, at most 5. Each list shows `APPROVED by the
  judge` once per automatic approval, even for a prompt that came and left
  between reads. When the stack fills, new events wait until the oldest
  automatic approval at the top finishes sliding in.
  - It slides in from the right in 400 ms with sparkles. A small one then
    flashes for 150 ms. A large one then drops half a line: a shadow line
    shows between its text and its white edge.
  - At the end of the slide, `approval-queue-notify` plays a click for a small
    one and a thud for a large one, see [Sounds](#sounds).
  - An answer of the owner changes the first event of that prompt in place,
    with sparkles and a flash of 400 ms: `LGTM!` or `DECLINED`. A prompt
    without an event gets none. The decline of the judge changes a shown
    event of its prompt in the same way.
  - Each event leaves 10 seconds after its last change.
- In review: the state of the row and of the title bar of the pane shows white
  text on blue stripes that move one cell every 120 ms. Every 1.5 seconds, for
  200 ms, one or two letters of the state of the row jump one line up. The
  state in the title bar stays in its line. Every 2 seconds a small bubble
  grows and pops at one end, in 450 ms. Each message of the conversation
  flashes the mark for 200 ms. `waiting for a judge` stays still.
- Title: while the hook writes a title (`{"title_call":"pending"}`), a wave of
  light and dark moves over the title in the row and in the pane. A new title
  then shows with a bright band that moves from left to right in 600 ms.
- A focused button and a pressed button, see the buttons above.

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
one time for each time that it goes idle (owner, 2026-11-22). The icon counts
it from then on too. A session that gets its next turn sooner pings for nothing
and shows only in the list. An `open` session does not start an idle timer.
For sessions in several windows, see [OpenCode Sessions](#opencode-sessions).

The cadence comes from the
[`ping_throttle`](https://github.com/AlexAegis/ping_throttle) crate. The values
above are those of the preset `Normal`. The menu of the tray icon sets another
preset. At a new preset, the waiting prompts keep their wait. The quiet time
keeps its start. A restart of the service starts the cadence again: each waiting
prompt then counts as new.

The cadence counts the time that the machine runs, without the time of a
suspend.

`s` and `S` in the list mute the pings, as the menu of the icon does. The lower
border of the list and the tooltip of the icon show the minutes left. A later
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

1. It loads `focus_list.js` into KWin through D-Bus (`busctl`). The script
   moves the window of the list to the current desktop and gives it the focus.
   It finds the window by its caption, which must be `aegis_command_center`:
   the command center sets the title of its terminal to that, and clears it
   when it quits. The script stays loaded for 10 seconds, so it also focuses
   one command center window that opens in that time. A window on all desktops
   stays on all desktops.
   - A negative ID in the reply of `loadScript` means that KWin did not load
     the script. The journal then has the error.
   - Then the ping calls `start`, which starts each loaded script that does
     not run yet. The ping does not start the script by the ID of the reply,
     because KWin can give that ID to two scripts.
2. When no list is open, it starts `ghostty` with the command center, as a
   unit of its own (`systemd-run --user`), so the window outlives the process
   that asked for it. See [Window Icon](#window-icon).

The script finds no list whose window shows a caption other than that title:

- a list in a tab that is not the current tab of its window
- a list in a terminal multiplexer, or in a terminal with a fixed title format

A ping then shows nothing more than the icon while that list is open. The script
does not move a window between activities. A ping also opens a list while nobody
watches the screen.

On a desktop without KWin, step 1 fails and the journal has the reason. Step 2
still runs:

```sh
journalctl --user -u approval-queue-notify.service
```

### Sounds

`approval-queue-notify` plays the sounds of the float-ins of an open list, as
sounds of the freedesktop theme through `canberra-gtk-play`:

| Float-in | Sound                 |
| -------- | --------------------- |
| small    | `audio-volume-change` |
| large    | `dialog-warning`      |

- When a float-in lands, the list requests a sound. The backend sends it to
  `sounds.socket` in the queue folder. A list that sees the landing 1 second
  late or later requests none.
- The service starts the player and does not wait for it. It plays the same
  sound of a prompt one time in 2 seconds, so two open lists give one sound.
- One sound plays at a time. A sound that comes while another plays is
  dropped. The service stops a player that still runs after 3 seconds.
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
| `{"title_call":"pending"}`                                        | the call that writes the title runs: the title moves    |
| `{"title_call":"failed"}`                                         | that call ended without a title: the title stops moving |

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

States and controls for new reviews. Fills apply only to timed declines:

| State                   | Until                                       | Approve             | Decline                               |
| ----------------------- | ------------------------------------------- | ------------------- | ------------------------------------- |
| `waiting`               | `started`, at most 2 seconds                | grey                | grey                                  |
| `waiting for a judge`   | a slot                                      | grey                | grey; active for a `list_only` prompt |
| `in review`             | the verdict, at most 125 seconds after `go` | grey                | grey; active for a `list_only` prompt |
| `safe`                  | the answer                                  | active              | active                                |
| `suspicious`            | the answer                                  | active              | active; fills in auto modes           |
| `dangerous`             | the answer                                  | grey for 10 seconds | active; fills for 12.5 seconds        |
| `not judged`            | the answer                                  | active              | active                                |
| `declined by the judge` | the prompt leaves the list                  | grey                | grey                                  |
| `approved by the judge` | the prompt leaves the list                  | grey                | grey                                  |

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

The state of the judge shows at the right of the title of the entry and in the
title bar of the pane of the prompt. The mark is not bold, also over the bold
title. A row or a title bar too narrow for the mark beside the kind and the
tool leaves the mark out. A verdict also shows as the badge of the pane, see
[Motion](#motion).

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
- `sounds.socket`: the datagram socket of `approval-queue-notify` for the
  sounds of the float-ins. A list sends `click <id>` or `thud <id>` there.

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
- The installer builds and checks all three programs in a staging folder before
  stopping any service or window.
- During the switch, the installer stops the notifier, the socket and any
  active prompt services, returning waiting prompts to their session
  terminals. It then moves `bin` to `bin.previous`, stops running command
  center windows and checks for remaining locks and processes.
- After moving the staged set into `bin`, the installer resets failed unit
  states and starts the socket. In a graphical session, it also starts the
  notifier and reopens the command center window when one was open before the
  switch.
- On failure while the queue is idle, it restores `bin.previous`, restores the
  prior unit states and reopens any window it closed. After an interruption,
  rerun the installer. It recovers the interrupted switch, restores the prior
  or published set and reopens a closed window when the build fails or after
  the next switch finishes. During a rollback, `bin.rollback` keeps the new set
  until the last busy check passes.

If a command center window was not reopened automatically (such as outside a
graphical session or from another binary path), reopen it after the update
before sending `open` reports. An older reader can remove a state file it
cannot parse.

A session needs the hook of its harness to send its prompts. For Claude Code,
that is `approval-queue.ts` of the `ai-prompts` module.

## Window Icon

For a command center that the tray program or the desktop entry opens,
`ghostty` starts with the application ID
`io.github.alexaegis.aegis_command_center`. The module installs the desktop file
of that name to `$XDG_DATA_HOME/applications`. It names the icon of the queue,
which the module installs to `$XDG_DATA_HOME/icons` under the same name: the
shape of the empty queue in fixed colors, so it says nothing about what waits.
A desktop that takes the icon of a window from its desktop file shows that icon
in place of the icon of the terminal. The desktop entry `Command Center` also
opens the command center from the application menu. A search there for
`approval`, `queue` or `permission` finds it too. It runs the
`aegis_command_center` script of the module, which must be on the `PATH` of the
desktop session.

The name of the window icon is no tray icon name and no such name cut at a `-`,
such as `approval-queue`, also with `-symbolic`. For a name that a theme does
not have, the icon loader of KDE tries the name cut at each `-` in that theme.
It does so in each theme before the folder of the tray icons. An installed icon
`approval-queue` then shows in place of each tray icon.

Limits:

- Not tested on a desktop. `ghostty` also sends its own icon to the compositor,
  so a part of the desktop that prefers the icon of the program, such as the
  window switcher, can still show the icon of the terminal.
- The icon of the window does not change with what waits, as the tray icon
  does. `ghostty` has no option that sets the icon of its window.
- A list that runs in another terminal window keeps the icon of that terminal.

## Stop And Start

`Quit: stop the queue` in the menu of the tray icon stops the socket, the
service process of each waiting prompt and the tray program. No new prompt comes
to the queue. Each waiting prompt stays in the terminal of its session. An
open list stays open. While the socket is gone, the lower border of the list
shows `queue stopped`. With no prompt, the right part shows the first command
below. The backend looks for the socket file and does not connect: each
connection starts a service process. A socket file that a crash of the user
manager left behind counts as a running queue.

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

In `approval-queue`,
`cargo build --locked --no-default-features --bin approval-queue-serve`
builds the service alone. `cargo test --locked -p command_center_backend`
exercises the [window contract](design.md#window-contract) without a desktop.
`cargo test --locked --workspace` tests the request form, the files of the
queue, whole connections, the keys of the list and what the list draws. The
tests send events directly or run the list in a pseudo terminal through
`setsid`. Without a controlling terminal, a resize sends no SIGWINCH.
The terminal tests run a service process for each connection of a stand-in
hook. They check automatic approval in two windows, key holds with and without
the kitty keyboard protocol and key sequences from `ghostty`: repeated presses
of Enter and a release of Enter 20 ms before focus loss.
No test covers the bracketed paste and focus reporting modes of a real
terminal. The tests of `approval-queue-notify` run it with stand-ins for
`busctl` and `systemd-run`. The tests of the sounds start a stand-in for
`canberra-gtk-play`, so no test plays a sound. The tests of the tray run it on a
session bus of their own (`dbus-daemon`) and click its menu through D-Bus
(`busctl`). They and the tests
of the sound socket fail where a sandbox refuses unix sockets. No test runs
KWin, `ghostty`, `focus_list.js`, `canberra-gtk-play` or a desktop that draws
the icon.

To see a ping, send the request above: the icon flashes, then turns yellow.
With high alert and no open list, a terminal with the list also opens and gets
the focus.
