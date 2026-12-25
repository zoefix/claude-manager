# cm

Mirrors an interactive Claude Code session to the Claude Manager desktop chat view: the person's
prompts, streamed text and thinking, tool calls and results (with the structured detail of the
built-in tools the view draws), subagents, background tasks, the task list, usage and context, and
the directory the session works in. Prompts, aborts, model and effort changes, fast mode, the
output style and the stop of a background task made in the view come back to the session. Questions (`AskUserQuestion`), plan approvals (`ExitPlanMode`) and permission
requests, with the options Claude Code suggests for them, can be answered in the view; whatever the
view cannot answer stays the terminal's.

## Setup

Claude Manager starts a bridge beside each chat tab's session and names its rendezvous file
(`{ "socket", "token" }`) in `CM_RENDEZVOUS`. The plugin connects only when that variable is set,
says hello once (protocol, CLI version, model, its own version, the tier it is seated in, whether
managed settings are in force, and where the settings have new worktrees branch from), and then
talks to the bridge alone, over its Unix socket.

Without `CM_RENDEZVOUS` the plugin does nothing: every hook passes its event on untouched, and no
tool, prompt section, HTTP call or process is added to the session. The one exception is a
monitored seat (below): there it also writes the seat's monitoring record, connected or not, and
shows the seat's renewal reminder; on any other machine all it does is look for the marker file, as
the session starts and once a minute.
Once connected it adds five tools:
`mcp__cm__update_plan`, and, in requests that offer that tool, a short system prompt section asking
Claude to use it for multi-step work; and the four sub-session tools (below). On a Claude Code
from 2.1.347 on it adds a sixth, `mcp__cm__wait_for_view`, which only its own hooks call (below,
"When nobody answers in time"). Calls that fail in
a row are tried again, four times at 250 ms and then slower, up to every 5 s, so a Linux that stalls
under load or a bridge busy for a moment is waited out. Events whose call never reached a bridge
(its socket gone or refusing) go again first; those of a call the bridge may have taken are not
sent twice but counted in a `gap` event. The bridge counts as gone after about ten minutes of
failures (128 in a row), or after about a second (5 in a row) of calls that reach no bridge at all,
as when it has ended: the hooks pass through again and the terminal works as before.

Events go to the bridge in order, at most 256 to a call and at most 2 000 000 bytes of JSON (UTF-8,
as the bridge reads the body; an event heavier than that goes alone), since the bridge refuses a
body over 4 MiB and the whole call with it. An event that would pass 900 000 characters goes
without its `detail`, since the bridge drops a line to the app over 1 MiB.
Every text cut to a bound is cut between characters (`cutText` in `channel.ts`), never inside a
surrogate pair; the bridge writes any lone surrogate it is still sent as U+FFFD, so one bad
string never fails a line or the rest of its call.

A tool's input (in `tool_start`, and in a question's, a plan's or a permission's request) whose
JSON passes 32 768 characters goes as `{ "truncated": <the start of that JSON>, "totalBytes":
<the whole JSON's size in UTF-8 bytes> }`: what runs past the start never reaches the view, so the
mark tells it that the start is not the whole. The app shows such a card as cut and lets only the
desktop answer it, never a phone.

A prompt the view sends (`submit`) waits until the session is idle and starts a turn of its own. One
the session does not take, because a hook refused it, the engine dropped it, or the call failed, is
told to the view as a `notice` with code `submit_failed` and the reason (at most 300 characters).

## What else the view asks

None of these holds up a later abort: each answers on its own, as an event. A command that fails
goes to the debug log, and the ones after it are still taken.

- `fill_prompt` (`text`, `mode` `replace` or `append`) writes the terminal's prompt box with
  `$.prompt.fill`, for the app to send with Enter: Claude Code expands `@` mentions in what is typed
  there, never in a plugin's prompt. A `replace` never goes over a draft the person typed there.
  The answer is `prompt_filled` with `isFilled` and `refusal`: `dialog` or `no_composer` when the
  engine refused, `draft`, `unknown` for a refusal with no reason (a hook's) or a call that failed,
  null when filled. With `over` the box is only looked at: holding those words (the spacing and
  images' places aside) it stays as it is, ready for Enter, or is emptied when `text` is blank;
  empty, the refusal is `absent`; anything else is a `draft`.
- `abort` ends the running turn with `$.turn.abort`. Its `note` (at most 1000 characters), if any,
  is told to the model once, with the next request of the main loop, as a row of the plugin's own
  (`$.session.append`, added once the abort is done) that the person never sees; a turn that had
  ended by itself gets none.
- `own_words` (`text`) names a message of the app's own that it entered while a turn ran, such as a
  task's news for the pilot. After a turn that was stopped, by the view or with Esc, Claude Code makes
  what it had queued the next prompt by itself; a turn that begins with nothing but such messages is
  ended as it starts (`$.turn.abort` in `turn.start`), before it asks the model. The messages stay in
  the conversation and go with the next prompt. A normal end of the turn forgets them.
- A turn that ends `aborted` was not always stopped: Claude Code (seen since 2.1.354) cuts one short
  by itself when another prompt comes in before the first words of its answer, and answers both in
  the next turn. A stop is known by the row Claude Code keeps of it before the turn's end
  (`[Request interrupted by user]`, or `… for tool use]`, by the door `note`) or by an abort of this
  plugin's own. With neither, `turn_end` carries `isCut`, and the next turn goes on whatever it
  begins with. Up to 2.1.341 no turn is cut short so, and any abort counts as a stop. No event such
  as `session.stop` is listened to for this: a module that names one its Claude Code does not know
  is not loaded at all.
- A prompt entered while a turn runs is queued by Claude Code and folded into the turn at its next
  step: the row that does so (an attachment named `queued_command`, by whichever door), and the
  row of a turn's own prompt, are told as `user_read` with their text, which is when the model
  reads them. `user` comes with the submission. `compact` (`isOn`) says that Claude Code compacts
  the conversation, from `PreCompact` and `PostCompact`.
- `stop_task` (`task`) runs the built-in `TaskStop` through `$.tool.call`, with the person's press
  as its consent. The answer is `task_stop` with `ok` and `text` (the refusal, the tool's words or
  the error; at most 300 characters). This call is never mirrored as one of the conversation.
- `read_task_output` (`task`) is always answered with that task's `task_output`: the end of what a
  background command has written so far or, once its file is gone or when no call named one, an
  empty `text` with `isUnreadable` (true, or left out). The app takes few questions at once, and
  one left unanswered holds its place there for 30 s.
- `set_fast` (`isOn`) and `set_output_style` (`name`) run `/fast on|off` and
  `/output-style <name>` with `$.command.run`, which waits until the session is idle; a style
  outside the last list the view was given is refused without running anything. The answers are
  `fast` (`text`, at most 500 characters, and `setting`: whether the merged `fastMode` setting is on
  afterwards) and `output_style` (`current`, the style in force afterwards). These runs leave no
  `command_output`. A `/fast` run by anyone else is told as `fast` with `requestId: null`; an
  `/output-style` or a `/config`, as `modes`.
- `switch_model` (`model`, an alias or a full id) runs `/model <model>` the same way, so the whole
  session moves to it: the system prompt, the context window and the terminal's header, from the
  next message on. Claude Code also keeps it as the default for new sessions, as it says. The answer
  is `model` with the model in force afterwards (null when it cannot be read) and the CLI's words
  (at most 300 characters); a refusal leaves the model as it was. Every switch, whoever made it (a
  `/model` typed in the terminal, fast mode, a fallback), is told as `model` with `requestId: null`
  from Claude Code's `PostModelSwitch`, with `isAuto: true` where Claude Code did so by itself
  (`source` `auto` or `resume`): nobody chose that model. A blank `model`, as a blank `level`
  below, runs nothing and is not answered: `/model` alone opens Claude Code's menu, which holds the
  terminal until someone closes it.
  While the prompt cache is warm, Claude Code asks in the terminal before a switch, which the view
  cannot show. The plugin's `PreModelSwitch` hook answers `allow` for the view's own switch alone,
  which Claude Code documents as skipping that confirmation; a hook beneath that denies or asks
  keeps its say, and a `/model` typed in the terminal is left to Claude Code. The answer then
  carries `isCacheWarm` (the next request reads the whole conversation again) and `contextTokens`,
  as `PreModelSwitch` gave them, so the view can say what the switch costs.
- `switch_effort` (`level`: one lower-case word of at most 20 characters, such as `high`; which
  levels a model has is Claude Code's to say, and Ultracode goes by its own command) runs
  `/effort <level>` the same way: the session thinks at it from the next message on. Claude Code
  keeps `low` to `xhigh` as that model's default for new sessions (`modelSettings`) and `max` for
  the session alone, as it says. The answer is `effort` with the level the CLI says it set (null for
  a refusal or no words) and its words (at most 300 characters). Every `/effort` the CLI answers
  with a level, typed in the terminal too, is told as `effort` with `requestId: null`; `auto` hands
  the level back to the model. No hook answers the confirmation Claude Code asks for an effort
  change while the cache is warm (`Change effort level?`): the app answers it in the terminal, with
  option 1, for its own switch alone: a dialog that opened after the switch went out, that the
  terminal ends with, and that names the level asked for. It shows the terminal for an effort dialog
  worded otherwise, and leaves every other dialog, a permission request above all, to the person.
  `set_ultracode` runs `/effort ultracode on|off` and answers `ultracode` with the CLI's words.
  Main-loop requests go as the session made them: the plugin rewrites neither their model nor their
  effort.
- Claude Code resolves `/model`, `/effort` and `/fast` with no text and files their words as a row
  of the conversation, which may reach the plugin just after the run: the words are taken from that
  row, waiting up to a second. The view's runs go one at a time, so no row is taken for another's.
- `read_modes` is answered with `modes`: fast mode (this session's last confirmed word, else the
  `fastMode` setting unless `fastModePerSessionOptIn` is on; null when unread), the style in force
  (the last prompt composed names it, else the `/config` row, else the `outputStyle` setting; null
  for the default), and the styles the `/config` row offers (at most 60), or the five Claude Code
  documents when it offers none (`isStyleListComplete: false`), and whether the row is locked. A
  prompt composed in another style than the view was told sends `modes` again.
- `read_mcp` (`configured`: the servers the bridge found in the configuration, each `name` and
  `source`) is answered with `mcp` (below). `reconnect_mcp` (`server`, a name the session knows, or
  `all`) runs `/mcp reconnect <server>` the same way and answers `mcp_reconnect` with the CLI's
  words (at most 300 characters; empty for a name it does not know, which runs nothing), then
  `mcp` again. This run leaves no `command_output`.

## Suggested next prompt

When Claude Code shows its guess at the next prompt dim in the terminal's empty box after a turn
(`prompt.suggest`, whose `next(e)` answers `isShown`), the plugin tells the view
`{ "kind": "suggestion", "text" }`, for its own box to offer: whitespace made single spaces, at most
500 characters. A suggestion the terminal does not show (the box holds text, a turn runs, a hook
beneath dropped it) is not told, nor a blank one or a stand-in older CLIs showed for none (a bare
tag such as `<signal type="empty" />`, or `_(no suggestion)_`). The plugin makes no suggestion of
its own and asks for none: whether Claude Code makes them is its `promptSuggestionEnabled` setting
(or `CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION`), and each is a short background request of Claude
Code's, on the session's model and prompt cache, counted toward the plan's usage.

## MCP servers

`{ "kind": "mcp", "servers": [{ "name", "status", "source", "tools", "error" }] }` says how each
MCP server of the session stands, at most 64. The names are the ones the engine joins
(`mcp.connect`, kept from the session's start, before the bridge answers) and the ones the bridge
found configured; `$.mcp.connect(name)` says how each stands without dialing it, and a name the
session does not list is left out.

- `status`: `connected`, `failed`, `needs_auth`, `disabled`, `unapproved` (a `.mcp.json` server
  not approved), `blocked` (the organization's policy), or `pending` for one that has not answered
  in 1.5 s, which is read again every 3 s while any is (two minutes at most).
- `source`: `plugin` for one a plugin provides, `claudeai` for a claude.ai connector, else where the
  bridge found it (`cm` for Claude Manager's own, `host` for one this computer shares through it,
  `user`, `local`, `project`, `session` for `--mcp-config`); null when neither says.
- `tools`: how many tools a connected server gives the session (`$.tool.list()`); null otherwise.
- `error`: the CLI's own sentence for a server that is not connected, at most 1000 characters.

It is sent when the view asks (every few seconds while its panel is open), and otherwise only when
it changed: a few moments after the engine joins a server (a reconnect among them), after the
engine asks for the session's tools (`tool.list`), after a `/mcp` typed in the terminal, and as each
main turn ends. A server that drops while the session is idle raises none of these: the view's own
reading finds it. This plugin's own tools, which the engine joins as a server of its name, are not
listed.

A main turn's `turn_end` carries `isCut` (true, or left out) when Claude Code cut it short by
itself, and `durationMs`, `usage` (input, output, cache read and cache write tokens) and `costUsd`,
each left out when Claude Code gave none. `costUsd` is how much the session's
`$.session.usage().cost` grew over the turn: Claude Code reckons it from token counts at list
price, which says nothing of what a subscription is billed. A subagent's turn carries none.

A subagent's `agent_start` (`tool`, `agent`, `description`, `type`, `isBackground`) carries
`parent` too: the id of the agent whose loop spawned it (`agent.spawn`'s `parentAgentId`), so the
view can show it under that agent; null for one the main loop started. Claude Code builds that
leave the field out send null, and the view lists the subagent at the top level.

## Announcements

Once connected, the plugin reads the session's `companyAnnouncements` setting (the announcements
Claude Code shows under its logo at startup, which an organization sets in its managed settings)
with `$.settings.read`, and tells the view as `company_announcements` (`texts`, each announcement
trimmed, once, at most 10 of up to 10 000 characters; `isFromOrganization`, whether the `policy`
source holds every one of them: lists from every source are joined, and a repository's settings
may add to them). It reads the setting again once a minute while connected and tells the view
only when that changes, an empty `texts` when none is left; a read that fails tells nothing.
Nothing is added to the conversation, so Claude never sees it.

## Monitor mode (monitored seats)

On a team-managed seat Claude Manager monitors, root's marker `/etc/claude-manager/monitored`
turns monitor mode on. The plugin looks for it as the session starts and every 60 seconds after; it
counts only as a regular file of root's, not writable by group or others, in folders of root's that
nobody else may write to. Without it, or once it is gone, the plugin is as described above. Monitor
mode and the chat view are independent: a chat tab's session can be both.

In monitor mode the plugin appends to the file the seat's monitoring hook writes,
`~/.local/state/claude-manager/monitor-events.jsonl` (the user's home from the user database;
the folder 0700 and the file 0600 when created, links not followed, under the hook's lock, one
write a line, nothing past 8 MiB). A small Python helper (`/usr/bin/python3 -IS`) checks the marker
again before each append. A line is never longer than 2048 bytes. Each line is the one
`crates/cm-instance/src/monitor_hooks/hook.py` writes for the same event, with `"src":"cm"`:

```json
{"v":2,"src":"cm","event":"PreToolUse","session":"<id>","project":"shop","kind":"running","at":1763200000000,"desktop":null}
```

`project` is the last name of the session's folder (null for the home folder and the root), `kind`
the kind of tool or what Claude waits for, `at` milliseconds, and `desktop` the address the Claude
Desktop the session is in is signed in with (`CLAUDE_CODE_USER_EMAIL` where `CLAUDE_CODE_ENTRYPOINT`
is `claude-desktop`; null in any other session, or where it names none). Where the environment
cannot be read the line is of version 1, without `desktop`. And a line of usage as each main turn
ends, and once as the session starts when Claude Code has read any rate limit:

```json
{"v":2,"src":"cm","event":"Usage","session":"<id>","at":1763200000000,"limits":[{"kind":"five_hour","percentUsed":42,"resetsAt":"2026-11-15T10:00:00Z"}],"requests":1,"costUsd":0.37,"desktop":null}
```

And a line when the API's safeguards end a turn with no fallback model left to retry on (the
main loop's or a subagent's; the session is the session's), and one when Claude Code switches the
model by itself, as it does to retry a refused request on a fallback model:

```json
{"v":2,"src":"cm","event":"Refusal","session":"<id>","project":"shop","category":"cyber","at":1763200000000,"desktop":null}
{"v":2,"src":"cm","event":"AutoModelSwitch","session":"<id>","project":"shop","at":1763200000000,"desktop":null}
```

`category` is the category the API gave, kept exactly (not trimmed, not lowered) when it matches
`^[a-z0-9][a-z0-9_.-]{0,63}$`, and null otherwise or when the API gave none; the daemon checks it
again. The API's explanation is never read. No hook writes these, so they count whether or not
`hook.py` writes about the session (`docs/monitoring.md`).

`limits` are the first 8 entries of `$.session.usage().rateLimits` that the daemon's parser takes
(`crates/cm-instance/src/monitor_hooks/line.rs`, which refuses a whole line for one bad entry):
`kind` 1 to 64 of `A-Z a-z 0-9 - _ . :`, each kind once (the first), and `percentUsed` from 0 to
10000. Any other entry is left out. `resetsAt` is null when it has none, or when it is not
`YYYY-MM-DDTHH:MM:SS`, an optional fraction of 1 to 9 digits, then `Z`, `±HH:MM` or `±HHMM`.
`requests` is 1 at a turn's end and 0 for the reading at the start; `costUsd` is how much the
session's cost grew over the turn (the same figure as `turn_end`'s), null when either end could not
be read and always at the start. A turn whose usage cannot be read still has its line, with no
limits.

One process may load the plugin twice (from `--plugin-dir` and from the managed marketplace). Only
one copy writes a session's lines: the first to set `CM_MONITOR_WRITER` to the session's id and a
random id of its own, which every copy reads before each append (so the variable is in the
environment of whatever the session starts after; a session that inherits it names another session
and is not bound by it). Where the variable cannot be read or set, every copy writes.

Nothing else is written, of the environment or otherwise: no prompt, reply, tool input or output,
path, file content or what the API said of a refusal beyond its category. Every write is best
effort: nothing waits on one but a session's end, for half a second at most, and a line that cannot
be written is dropped. The session's start does not wait for the first look at the marker (the
helper is given 5 seconds): the lines of events before it ends are buffered, 512 at most with the
lines waiting to be written (any past them are dropped), then written once the look finds the
marker, or dropped when it does not. No hook decides anything differently: each calls `next(e)`
once and answers what it settles to, whatever the record does, thrown or rejected.

| Line | Told from |
|---|---|
| `SessionStart`, `SessionEnd`, `UserPromptSubmit` | the classic events of the same names |
| `Notification` | `classic.Notification`; only the four types `hook.py` reports |
| `PreToolUse` | `tool.call`, as the call goes on beneath this plugin |
| `PostToolUse`, `PostToolUseFailure` | `tool.call`, once the tool ran, without or with an error; a refused call has neither |
| `PermissionRequest` | `classic.PermissionRequest`; for a call whose `classic.PreToolUse` never reached the plugin, the engine's `ask` at `tool.check` (one line either way) |
| `Stop`, `StopFailure` | a main turn's `turn.complete`: an API error is `StopFailure`, an interrupt has neither |
| `Usage` | a main turn's `turn.complete`; the reading after `session.start` |
| `Refusal` | a `turn.complete` with `reason: 'refusal'`, the main loop's or a subagent's (a main turn's `Stop` follows it) |
| `AutoModelSwitch` | `classic.PostModelSwitch` with `source: 'auto'`; any other source has no line |

`classic.PreToolUse`, `classic.PermissionRequest` and `classic.Stop` are the events a plugin above
was seen to send past this one, hence the plugin's own events for them. What that leaves:

- A plugin above that also sends `SessionStart`, `SessionEnd`, `UserPromptSubmit`, `Notification`
  or `PostModelSwitch` past this one leaves those lines out.
- The ask told from `tool.check` comes before the mode settles it: in auto mode it may be an ask
  the classifier then allows without a dialog.
- A call the plugin answers itself (`mcp__cm__update_plan`) never reaches the hook either, and has
  no line. A call refused before it runs is told as refused only when the engine answers it with
  `deny`; one it answers with an error result is a `PostToolUseFailure` (not checked against a real
  session).
- `hook.py` writes a `Stop` each time the Stop hooks run (a blocking one makes the turn go on);
  the plugin writes one a turn.

## Renewal reminder (monitored seats)

People who use Claude Code in a terminal never see the app's renewal dialog, so on a monitored seat
an interactive session shows it itself (`renewal.tsx`). The daemon keeps the reminder in the user's
`~/.local/state/claude-manager/renewal.json` (0600; the home from the user database, as above) while
the seat's mailbox is due, and deletes it once renewed:

```json
{"v":1,"email":"seat@example.com","expiresAt":"2026-11-21T00:00:00Z","expired":false,"daysLeft":2,"intervalMinutes":30,"title":"…","body":"… {email} … {date} … {days} …","language":"zh-TW"}
```

- The file is read as the session starts and after each of the minute's looks at the marker, so a
  seat without the marker reads nothing. A file that is not this shape counts as none.
- While it is there, a band above the prompt (`AbovePrompt`) shows the title, bold, in the theme's
  warning color, or its error color once `expired`, and the body under it. It has no close button
  (Claude Code's own `[-]` collapses it) and yields to a survey. It goes within a minute of the file.
- A toast (`title: body`, 15 s) goes up as the session starts or the reminder appears, then every
  `intervalMinutes` (5 to 1440, 30 when missing); never in a session linked to the chat view, whose
  app shows its own dialog.
- `{email}`, `{date}` (in `language`, the app's interface language) and `{days}` (never below 0)
  are filled in one pass. Without the company's `title` or `body` the app's own words in `language`
  stand in. Control and format characters are dropped; the title is cut to 200 characters, the body
  to 2000.
- Nothing in a non-interactive (`-p`) run. A read, a parse or a draw that fails is let go: the
  session goes on as before.

## Plugin order (for the administrator)

On a machine with managed settings, and in a Team or Enterprise organization, the built-in
`cc-plugin-sec-default@builtin` seats itself outermost and sends events past plugins in the `user`
tier, which is where a plugin loaded with `--plugin-dir` sits. Seen so far on Claude Code 2.1.325:
`classic.PreToolUse`, `classic.PermissionRequest`, `classic.Stop`, `prompt.compose` and some
`session.append` rows; other classic hook events may go the same way. This plugin's hooks on those
events are then skipped: questions, plan approvals and permission requests wait in the terminal,
and the view goes without the list of background tasks, the task list's guide, and some prompt
references and subagent task endings.

Claude Manager installs the same plugin as a directory marketplace inside each account's Linux, at
`/usr/local/share/cm/marketplace` (owned by root). To let it answer in the view, enable it in the
organization's managed settings and list it ahead of the security plugin:

```json
{
  "extraKnownMarketplaces": {
    "claude-manager": {
      "source": { "source": "directory", "path": "/usr/local/share/cm/marketplace" }
    }
  },
  "enabledPlugins": { "cm@claude-manager": true },
  "prependPlugins": ["cm@claude-manager", "sec-default@builtin"]
}
```

The three keys belong together, and the order in `prependPlugins` matters: this plugin first, the
security plugin after it. Claude Manager never writes managed settings itself.

## What sits beneath still judges

Seated ahead of the security plugin, this plugin collects the person's answer and nothing more.
When the person allows a question, a plan or a permission in the view, the plugin passes the event
on with the answer, and the hooks beneath decide:

- a deny (or a block) from beneath stands, and the view is told the call was refused
  (`permission_settled`, `denied`);
- for a question or a plan, an ask from beneath stands too: Claude Code asks again in the terminal,
  and the view is told (`permission_settled`, `ask`);
- only when nothing beneath objects does the call run on the person's answer.

A refusal in the view is final and is not put to the hooks beneath. With a note or without, it is
the refusal Claude Code gets, and Claude goes on: it does not interrupt the turn.

The bridge tells the view each answer it takes, once, as it takes it and before anything beneath
decides: `answered` with the request's `id`, the `decision` (`allow`, `allow_session`, `deny` or
`terminal`) and, when the app sent one with its `answer`, the `label` the card shows for it (at
most 2 000 characters). Cards and the sub-session requests alike; an answer to a request that is no
longer open is dropped without a word, except one that expired (below). The background service
keeps a held chat's bridge lines for the window that comes back (`docs/daemon-chat/hosting.md`),
so a card answered before a relaunch replays as answered rather than waiting again.

### When nobody answers in time

Claude Code 2.1.330 gave each of these hooks 1200 s, the calls to the bridge included, and skipped
one that ran past it: it then showed its own dialog in the terminal, and a card left up there would
wait for an answer no hook takes. Later ones count only what their documentation lists
(`HookBudget`): `classic.PreToolUse`, where the question and plan hooks run, keeps a 20-minute
limit, but not while a `$.tool.call` the hook made is under way; `classic.PermissionRequest` has
none. The question, plan and permission hooks (`hooks/expiry.ts`) never answer or refuse anything
for the person: a card that goes back hands the call to Claude Code's own dialog, as `next(e)`.

- From `UNBOUNDED_FROM` (2.1.347, the oldest Claude Code tried below) on, which the plugin reads
  once from `$.session.version()` as it connects, no card goes back for its time. A permission
  request polls the bridge itself. A question or a plan polls through `mcp__cm__wait_for_view`, a
  tool the plugin registers then (behind ToolSearch, its description saying it is Claude Manager's
  own), so that Claude Code does not count the wait: each poll is a `$.tool.call` that carries a
  pass made for it alone (16 random bytes, never shown to the model, used up by the call), and the
  plugin's own `tool.call` hook answers it with that one poll, telling the view nothing. Any other
  call, the model's included, is refused at once with nothing in it, and no poll is made. After a
  call of the tool that failed, the hook polls the bridge itself once, for 1.5 s at most, and then
  tries the tool again; a sleep in between would be the hook's own time, of which `next.budget`
  allows it seconds for as long as the card is up. Only where the tool is missing (registration
  refused), or once it failed three times in a row while the bridge itself answered (the session's
  tools changed, a host refusing the call), does the wait go on polling the bridge itself with the
  older limit, counted from then.
- On an older Claude Code, and in a wait that fell back as above, each poll of the bridge asks to
  be held only as long as the hook may still wait (`GET /permission/<id>?wait=<ms>`, never past
  20 s). The card goes back with 60 s of the budget left (a quarter of a budget under 240 s), and
  in any case 1140 s after the hook began, the time 2.1.330 allowed whatever a budget says: a budget
  that counts only the hook's own time, which waiting on the bridge does not use, never runs that
  low. Sixty seconds cover the last poll (20 s at the bridge, 30 s for any call), a take-back that
  waits on a busy Linux, and Claude Code getting the call back. On any Claude Code a poll keeps the
  same quarter of what `next.budget` has left.
- A poll of the bridge itself that failed is made again: at once the first time, then after 250 ms,
  and from the fifth failure in a row on slower, 2 s apart at most, which is also the longest a stop
  waits for such a pause. A bridge that is gone (5 calls in a row that reach none, in about a
  second), or fails 128 times in a row, leaves the card to the terminal. Where `next.budget` counts
  the hook's own time alone, the pauses are that time, and a card goes back after a few seconds of
  them in all.
- An answer may be lost on its way: the connection fails, the tool's call is cut off, or a plugin
  above withholds its result. So the bridge keeps an answer it handed over for 60 s more
  (`GIVEN_S`), and gives it again to whoever polls for the same card or takes it back: only the hook
  that opened it, as ids count up and none is used twice. The card is settled all the same: no other
  answer is taken for it, it is told as `answered` once, and it is not among the 64 requests that
  may wait. A stop forgets the answer, and so does the end of the bridge.
- Taking a card back is `POST /permission/<id>/cancel` with `{ "reason": "expired" }`: the bridge
  tells the app `permission_cancel` with `reason: "expired"`, and the app says the question moved
  to the computer's terminal. An answer the bridge has, read by a poll before or not, comes back in
  the call's answer instead, and the hook goes on with it.
- Each hook's registration gets a `.catch` where Claude Code offers one (an older one has none):
  for a hook skipped all the same (`next.error.kind` is `timeout`), it takes the card back within
  the second Claude Code allows it, stops the abandoned hook from doing anything more, and passes
  the event on. An answer that came as the hook ran out is told as overruled (`permission_settled`,
  `ask`). A hook that fails hands its card to the terminal (`reason: "terminal"`), unless the bridge
  has an answer: it comes back the same way, and the hook goes on with it.
- The bridge withdraws by itself, as `expired`, a request the plugin has not asked about for 60
  seconds while no poll of its holds (its hook was skipped, failed or hung, or its `claude`
  ended); a look that comes long after the one before means the whole Linux stood still, and
  blames nobody. An answer to an expired request, or to one nobody waits for any more (which
  expires then), is never taken: the bridge says `answer_refused` with its `id` and
  `reason: "expired"`, and no `answered`.

Tried on 2026-12-19 with the Linux arm64 builds of Claude Code 2.1.347 and 2.1.353 (each fresh from
npm, in a throwaway home, against a scripted stand-in for the API), a test plugin holding each
hook 26 minutes before it answered. On both, a permission request's hook polling over HTTP, and a
question's hook polling through a tool its plugin registered (`$.tool.call`) or through an MCP
server (`$.mcp.call`), went on with the answer, and the answer was used. A question's hook polling
over HTTP itself, as this plugin does on an older Claude Code, was skipped at 1200 s (its `.catch`
heard `timeout`), and Claude Code asked in the terminal.

### The options Claude Code suggests

A permission request carries the first 8 of the request's `permission_suggestions` as
`suggestions`, as Claude Code wrote them (rules to add, a mode to switch to, directories to add,
and where each is kept), so the view can offer them beside Allow; past 32 KiB of JSON they are cut
as the tool's input is (`{ "truncated", "totalBytes" }`), which offers none. When the person allows with one,
the answer names it by its index (`suggestion`, 0 to 7), and the plugin hands Claude Code its own
entry at that index as `updatedPermissions`: never an object from the wire, and nothing for an index
the request did not carry. Like the person's allow itself, it is added only when nothing beneath
objects. `allow_session` still adds every suggestion, and a refusal adds none.

When a prompt waits in the terminal for something the view did not get, the view is told
(`attention`): a question or a plan whose hook here was passed over by a plugin above, and a
permission dialog or an MCP server's elicitation that Claude Code announces with a notification.
Idle reminders are never reported. A plugin above may send the notification past this one as it
does the other classic hook events, so the plugin does not rely on it: a permission ask whose events
never reached this plugin, still unanswered a few seconds on, is told as waiting too. That is only
a guess, since the call may have been allowed long since and still be running: the engine's own ask
goes to the mode's decider, and in auto mode the classifier allows it with no dialog. So no guess
is made while the session is in auto or `dontAsk` mode (as the last prompt, notification or spawn
from the main loop said), unless a plugin or a classic hook made the ask; nor once any notification
has reached the plugin, since Claude Code then says itself when a dialog is up.

## Tool details

A main-loop call that ended without an error, and whose result no hook refused, may carry in its
`tool_end` a `detail` built from the tool's own structured result, for the view to draw. The
plugin cuts each to the bounds below; the app checks them again.

| `kind` | From | Bounds |
|---|---|---|
| `bash` | Bash: `stdout`, `stderr`, `interrupted`, and `returnCodeInterpretation` as `note` | 65 536, 16 384 and 300 characters; `cut` counts the characters of `stdout` left out |
| `patch` | Edit and Write: `filePath` as `path`, `structuredPatch` as `hunks`; `created` for a Write that made the file | 40 hunks, 2000 lines, 1000 characters a line, 200 000 in all, kept in order up to the first that does not fit; `cut` counts the lines left out; the hunks' numbers are as Claude Code gave them |
| `sources` | WebSearch: `query`, and each hit's `title` and `url` | 20 sources, titles and the query 300 characters; only `http://` and `https://` URLs of at most 2048 characters, without control characters |
| `fetch` | WebFetch: `url`, `code`, `bytes` | the URL as above; `code` and `bytes` are null when the result has none |
| `image` | Read of an image: `file.type` as `mediaType`, `file.base64` as `data`, `file.originalSize` as `bytes` | PNG, JPEG, GIF or WebP; `data` is null past 524 288 characters |

Every field is checked against the type Claude Code gives it: a result of any other shape gives no
detail, and the view shows the call's text as before. So does a Bash command whose output is an
image or that went on in the background, an Edit or Write held for review (`staged`), and a file
path the wire would not take (see below). A subagent's calls carry none.

## Worktrees

The plugin only watches where the session works, so the view can follow it into a git worktree and
out. It creates, enters and removes nothing, and it never hooks `classic.WorktreeCreate` or
`classic.WorktreeRemove`: a hook on the first takes the creation over from git.

- `hello.baseRef` is the `worktree.baseRef` the settings hold, `"fresh"` or `"head"`; null when
  they name neither or cannot be read.
- `{ "kind": "cwd", "cwd" }` is the main session's directory, sent after hello and again whenever
  it is another than the one last sent. The plugin learns of a move from `classic.CwdChanged` (the
  main thread's only), and reads the directory itself as each main turn starts and when an
  `EnterWorktree` or `ExitWorktree` call ends: a plugin above may send the classic event past this
  one, as it does the others.
- `{ "kind": "agent_worktree", "agent", "path", "branch": null }` is sent once for a subagent
  whose directory, read at its first tool call, is not the main session's: one isolated in a
  worktree of its own, as a rule. The plugin knows the directory, not the branch; the view asks the
  bridge what the directory is.
- `tool_end` gains `"worktree": { "path", "branch" }` for an `EnterWorktree`, `ExitWorktree`,
  `Agent` or `Task` call whose result names a worktree (`worktreePath`, `worktreeBranch`): the one
  entered or left, or the one a finished subagent worked in. `branch` is null when the result names
  none. Any other call's `tool_end` has no such field.

A path is sent only when it is absolute, at most 4096 characters, and has no control character and
no `..` segment; a branch only when it is at most 256 characters without a control character. A
path outside these bounds is left out, with the event or the field that would have carried it (a
patch's `detail` included); a branch outside them is sent as null.

## Sub-sessions

A sub-session is a new, full conversation of the same account that Claude starts from this one;
Claude Manager lists it under this conversation, and the person can open it, talk to it and stop it
like any other. The plugin only checks what the model gave and puts it to the view; the app opens
the tab, asks the person, hands the task in and passes reports back.

| Tool | Input | What the plugin does |
|---|---|---|
| `mcp__cm__start_session` | `title`, `prompt`, `context`, `worktree?`, `folder?`, `person_asked?` | Puts `{ kind: "session", input: { title, prompt, context, worktree, folder, isAsked } }` to the view and waits for the answer: `started` (with the new tab's `id`, `title`, `folder`, and `notes` when the group has a shared notes folder), `skipped`, or a refusal and its reason |
| `mcp__cm__send_to_session` | `session`, `message` | Puts `{ kind: "session_message" }` to the view; the answer says whether the message went in or waits |
| `mcp__cm__list_sessions` | none | Puts `{ kind: "sessions" }` to the view and lists what it answers, a line each with the `model` and `effort` it runs on and a `switch` that waits or failed; while there are any, what this conversation runs on (`own`) and its model menu (`models`, with the `efforts` each takes) follow, then the group's `notes` folder when the answer names one |
| `mcp__cm__set_session_model` | `sessions?`, `model?`, `effort?`, `person_asked` | Puts `{ kind: "session_model", input: { sessions, model, effort, isAsked } }` to the view and waits for the answer: `sessions` (`id`, `title` and what came of it there in words, `said`) and `isWaiting`; or a refusal and its reason |

- They go over the same `/permission` calls as a card, and the app answers with `answer` and its
  `answers` object. The bridge passes these four kinds to the app whichever pane is on screen,
  and does not hand them to the terminal when it is shown (the terminal has no dialog for them);
  only its own end lets them go. A poll that failed is made again as for a card (above); once the
  bridge counts as gone, an answer it has stands, and without one the request is withdrawn and
  Claude hears that the view could not be reached.
- `isAsked` is only Claude's word that the person asked for a separate session. The app starts one
  at once only in a conversation that is no sub-session, and only one for each message the person
  sent there (a `user` event whose `origin` is `composer` or `bridge`, and never one the app passed
  on, such as a report), within that message's turn. Any other start shows a card with Start and
  Skip, and the call waits for the person, as a question does; a stopped turn cancels it. The app
  also caps the sub-sessions an account has open and how many starts Claude asks for in a while,
  and says why when it refuses.
- At `tool.check` the plugin asks Claude Code first: only its own ask, which no rule, hook, plugin,
  option or organization ceiling made, becomes an allow (the app's card stands in for it). A deny,
  and any other ask, stand. A subagent may list, but not start, send or switch.
- A switch goes only in a turn the person's own message began, told as for a start (`isAsked`
  above), though it uses nothing up; otherwise the app refuses, and Claude asks the person first.
  It reaches the open sub-sessions this conversation started itself: those named, or all of them
  where `sessions` is left out (an empty list is refused). The app finds `model` in this
  conversation's own model menu, by its id, its full id or its name, and `effort` among those the
  menu's models take, `extra` read as `xhigh`; it then asks each sub-session's Claude Code with
  `switch_model` and `switch_effort`, as the view's own menu does. An idle one switches at once;
  a busy one, or one still starting, before its next turn, unless the person picks something else
  there first. As with any switch by name, Claude Code keeps the model and the effort (`max` aside)
  as its default for new conversations too: the result asks Claude to tell the person which of the
  two that is. (`s` in the menus `/model` and `/effort` open keeps them to the session, but those
  hold the terminal and list a few models only.)
- The call of a switch is told as `tool_start` and `tool_end`, since nothing else in the
  conversation shows it; the other three are not. Its result has one line for each sub-session,
  `- <id>: "<title>" — <said>`, then a blank line and what is for Claude alone. The app reads those
  lines back to say them in the person's language, so the daemon, this plugin and the app are held
  to the same ones (`crates/cm-daemon/tests/fixtures/sub_session_switch.json`); a call that switched
  nothing at all is an error that begins with `Not switched: `.
- `prompt` is the task alone; `context` is the background the new conversation needs, since it sees
  nothing of this one (what to read first, the working environment, the rules this conversation
  follows). The app hands both to the new conversation.
- `notes` is the folder the bridge made for the group (the root conversation and every sub-session
  under it, nested ones included), outside the repository: the start's result and the list tell
  Claude to read and leave hand-over notes there. A `notes` that is not a folder by the bounds
  below is left out.
- Bounds checked here, and again by the app: a title of 1 to 80 characters on one line (control
  characters become spaces), a prompt, context or message of 1 to 20 000 characters, a folder
  absolute, at most 4096 characters, without control characters or a `..` segment, a session id
  of at most 64 of `A-Z a-z 0-9 _ -`, at most 64 of them in a switch, a model or an effort of at
  most 100 characters. What the app answers is cut to the same bounds before the model reads it.

## Development

- `claude plugin validate <this folder>` reads the manifest and the hooks module as the engine will.
- `claude plugin test <this folder>` runs `tests/`. One of them holds the version in `hooks/hello.ts`
  to the one in `.claude-plugin/plugin.json`: change both together.
- `hooks/register.ts` is the hooks module; the other files in `hooks/` are its parts (monitor mode
  is `monitor.ts`, its lines and the helper that appends them `journal.ts`, the renewal reminder
  `renewal.tsx`). A file added there must
  also be listed in `PLUGIN_FILES` of `cm-daemon`'s `chat/guest.rs` (conversations) and of
  `cm-instance`'s `monitor_hooks/marketplace.rs` (monitored seats); their tests say which.
- `tests/journal.test.ts` holds each lifecycle line to what `hook.py`'s `line_for` returns for the
  same fields; regenerate its table from `hook.py` when either changes.
