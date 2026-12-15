---
name: okyra
description: Drive a real Chromium browser with the okyra CLI or its MCP tools. Use for any browser task, such as opening a site, searching, filling and submitting forms, clicking through pages, reading tables, lists, tooltips or values off a page, or checking a web app works.
---

# okyra

okyra drives Chromium over the DevTools Protocol. A daemon keeps the browser
and its pages open between calls and starts on the first call, so there is
nothing to set up. Each call you make costs a model turn, so the rule is:
**do a whole task in one plan, and end the plan with the read you need.**

Two ways in, same engine and same pages:

- MCP, the default: `okyra_plan`, `okyra_goto`, `okyra_snapshot` and the
  other `okyra_*` tools. Set up once with `claude mcp add okyra -- okyra mcp`.
  `okyra_plan` takes `{"steps": [...]}` and runs a whole plan in one turn.
- Shell, when MCP is not set up: write the plan to a file with your file
  tool, then `okyra run plan.json`. That is two turns per plan, because shell
  tools such as Claude Code's refuse JSON inside a command. `okyra run -`
  reads stdin where your shell allows it.

## Plans: one call for the whole task

```json
{ "steps": [
  { "action": "goto", "url": "https://example.com/login" },
  { "action": "type", "target": "textbox \"Email\"", "text": "ana@example.com" },
  { "action": "click", "target": "button \"Sign in\"" },
  { "action": "text", "target": "h1", "name": "heading" }
] }
```

The result is JSON: `ok`, `results` (every step with a `name`), `last` (the
last step's result when it has no name). If a step fails, the plan stops and
returns `failed` (step index and error) plus a `snapshot` of the page, so you
can fix the plan and run it again without another look. Any step may add
`optional: true` (skip it on failure) or `page`. Use it where the page may
go two ways: a site search can open the result itself or a list of results,
so add an optional click on the result you expect (`link "Exact title"`)
before the read, and one plan covers both.

Steps: `goto {url}`, `click {target}` (add `double: true` or `right: true`),
`drag {from, to}` (cards, sortable rows), `type {target, text}` (replaces the
text, fills date and time inputs), `paste {target, html, text}` (formatted
content into a rich editor), `select {target, value}` (option value or
visible text), `upload {target, files, via}` (absolute paths or URLs; drop
zones work; `via: "paste"` for chat boxes), `download {target, to}` (clicks
it, returns the saved path), `hover {target}`, `press {key}`, `scroll {target}` or `{dy, dx}`, `text {target}`,
`extract {target, limit}`, `evaluate {expression}`, `wait {ms}` or
`{quiet_ms, timeout_ms}`, `snapshot {interactive, max_lines}`,
`screenshot {annotate, full, target}`, `viewport {width, height, mobile,
dark}`, `handoff {message, until_url, until}`, `console {errors}`,
`network {url, body}`, `each`,
`repeat`. Plan fields use underscores
(`max_lines`); CLI flags use dashes (`--max-lines`).

## Targets

- Role and name, written like a snapshot line: `button "Next"`,
  `textbox "Email"`, `link "Pricing"`, `radio "Yearly"`, `searchbox "Search"`.
  These work before you have seen the page and wait up to 5 s for the element,
  so one plan can fill a form, click Next and fill the next step.
- A snapshot ref: `@e7`. Refs change when the page changes; take a new
  snapshot after a navigation.
- A CSS selector: `#email`, `table.results`.
- A point read off a screenshot: `420,260` (image pixels are CSS pixels).

Targets reach inside open shadow roots.

## Settle: never sleep

Every action returns once the page has settled: no requests running, a quiet
DOM, delayed updates included. Do not add `wait` steps or snapshots just to
check that a click worked. Use `wait` only for something slow that you know
is coming.

## Reading

- `text {target}`: visible text of one element. The cheapest read.
- `extract {target}`: every match as JSON. Table rows come back as arrays of
  cell texts, list items as text. Use it for any table or list.
- `snapshot`: an outline with refs. Use it when you do not know the page;
  `interactive: true` (CLI `-i`) lists only controls.
- `hover {target}`: moves the real mouse over the target and returns the text
  that appeared, such as a chart tooltip. Do not fake mouse events with
  `evaluate`.

## Drag, double click, rich paste

- `drag {from, to}`: drops `from` on `to`, for kanban cards, sortable rows
  and drop targets. It works for HTML5 drag and drop and for mouse driven
  lists alike; the result's `via` says which. Target the column or the row
  to drop on.
- `click {target, double: true}` opens or selects what a double click does;
  `right: true` opens a context menu.
- `paste {target, html}`: puts a table, list or formatting into a rich
  editor as a person's paste would; `type` gives plain text only. Plain
  text goes along, made from the html, for fields that take only text.
  `via: "paste"` in the result means the page's own paste handler took it,
  so there is no need to read the html back.

Do not script drag, mouse or clipboard events with `evaluate`.

## Debugging: console and network

When an action fails without saying why ("Something went wrong"), read what
the page logged and requested instead of guessing. Put them after the action
in the same plan:

- `console {errors}`: what the page logged since the last `console` step, one
  line each: console calls, uncaught errors, failed loads. `errors: true`
  keeps only errors.
- `network {url}`: requests since the last `network` step, newest 50:
  `#3 PUT 500 fetch 61 B https://site/api/notes/7`. `url` keeps those whose
  URL contains it.
- `network {body: 3}`: the response body of request `#3`, where a server
  usually says what went wrong.

`console` turns on the Runtime domain for that page, so it is off until the
first `console` call. That first call still lists what was logged before it.
`network` changes nothing in the page.

## each: visit every item

`each {target, steps, open, back, until, max}` runs named steps on every
item and returns one record per item (`item`, `url`, and each named result).
A target that is one list or table (`#results`) visits the links in it, one
per row; a target like `link "Details"` visits every match. Links open in a
page of their own, so the list stays as it was. For rows that open a panel
instead, use `open: "click"`, target the clicked item as `@item` in the steps,
and add `back: "button \"Close\""`. `max` defaults to 20.

```json
{ "action": "each", "target": "#results", "name": "items", "steps": [
  { "action": "text", "target": "h1", "name": "title" },
  { "action": "text", "target": ".price", "name": "price" } ] }
```

When a task needs a detail the list does not show, put the search and the
`each` in the same plan, with no snapshot in between. To read every bar of a
chart: `each` with `open: "click"` and a named `hover {target: "@item"}`.

## repeat: pagers and Load more only

`repeat {steps, next, until, max}` runs the steps, clicks `next`, and stops
when `next` is disabled or gone, the page stops changing, `until` holds, or
after `max` runs (default 20). Named steps collect every run, and extracts
join into one array.

- Every page of a table: `repeat` with a named `extract` and
  `next: "link \"Next\""`.
- Load more until it goes: `repeat` with no steps and `next: "button \"Load more\""`.
- A feed that loads on scroll: `repeat` with a `scroll {dy: 2000}` step.

`until` is any of `{disabled: target}`, `{gone: target}`,
`{visible: target}`, `{text: "..."}`. Never use `repeat` to visit items, and
do not guess a pager the page does not show.

## Single commands

```sh
okyra goto <url> [--profile fast|reader|full] [--ready dom]   # open and wait until settled
okyra snapshot [-i|--compact] [--max-lines N]   # click 7 works for @e7
okyra click [--double|--right] <target>
okyra drag <from> <to>        # drag and drop: a card into a column, a row in a list
okyra type <target> <text>
okyra paste <target> [text] [--html "<table>...</table>"]
okyra select <target> <value>
okyra upload [--drop|--paste] <target> <files or URLs...>
okyra download <target> [--to DIR]   # click it, print the saved file path
okyra hover <target>          # prints the text that appeared
okyra press <key>             # Enter, Tab, Escape, arrows, one character
okyra scroll [dy] [--dx N] [--to <target>]
okyra text <target>
okyra read [--max-chars N]    # the article as clean text, no menus or footers
okyra back                    # the browser's Back button
okyra extract <target> [--limit N]
okyra eval <expression>
okyra dialog accept|dismiss [--text T]   # answer an alert, confirm or prompt
okyra console [--errors]      # what the page logged since the last call
okyra network [--url part] [--body ID]   # requests since the last call, or one body
okyra screenshot [target] [path] [--annotate] [--full]
okyra viewport 390x844 [--mobile] [--dark]   # or: okyra viewport reset
okyra wait [--ms N] [--quiet-ms N] [--timeout-ms N]
okyra handoff "<what to do>" [--until-url PATTERN] [--until <target>] [--timeout-ms N]
okyra -p <label> <command>    # a second named page; default p1
okyra pages | tabs # your tabs with url and title; after a restart, takes them back
okyra close [--all]   # one page, or all of yours when the task is done
okyra status | stop
okyra status waiting "<what to do>"   # in the user's browser: ask them to act
okyra --json <command>        # one line of JSON instead of plain text
```

`--profile fast` blocks ads, trackers, media and fonts; `reader` also blocks
images and stylesheets. The profile stays on the page until you name another.
`--ready dom` returns once the page's content stops changing, without waiting
for slow images and trackers. Use both for reading; keep the default for
forms, checkouts and screenshots, where a blocked script or style can break
the page. `read` is the cheapest way to read an article.

Use single commands to look around a page you do not know, then do the work
in one plan.

## When text is not enough

`okyra screenshot --annotate` boxes every visible control with its ref and
lists them (`@e7 button "Next" at 420,260`). Read the image, then target the
ref or the point. Use it for canvas widgets, controls without names, or a
target that failed twice.

## Phones, dark mode, whole pages

`okyra viewport 390x844 --mobile --dark` makes the page a phone (size,
touch, phone user agent) in dark mode; `--mobile` alone is a 390x844 phone,
a size alone a desktop window. Without `--dark` the page follows the
system's colours. It stays across navigations until
`okyra viewport reset`, so set it before the `goto` or after, and check
the page as that visitor sees it with a `text` or `screenshot`. Plan step:
`{"action": "viewport", "width": 390, "height": 844, "mobile": true,
"dark": true}`; one with no fields resets.

`okyra screenshot --full` captures the whole page, and `okyra screenshot
<target>` one element (targets as for click). Their pixels are CSS pixels
too, and the result's `origin` is the viewport point of the image's top
left: the target for image point x,y is origin.x + x, origin.y + y, while
the page does not scroll. `--annotate` works on viewport shots only.

## Sign ins, 2FA and CAPTCHAs: hand off, never solve

Never try a CAPTCHA, an "I am not a robot" box, a picture challenge, a 2FA
code or a sign in you were given no password for, and never look for a way
around one. Hand the page to the person instead: `handoff` shows them your
message in the tab with a Done button and waits until they finish, all in
one call. It returns `by` (`person`, `url` or `selector`) and the `url`, and
you carry on from there.

```sh
okyra handoff "Sign in, then click Done" --until-url '*/account*'
okyra handoff "Pass the check, then click Done" --until 'button "Sign out"'
```

Give `--until-url` (a part of the address, or a pattern with `*`) or
`--until` (a target) for the page that follows, such as the account page,
a Welcome heading or a Sign out button, so the wait ends on its own; Done
always ends it too. MCP: `okyra_handoff {message, until_url, until}`. In a
plan: `{"action": "handoff", "message": "Sign in, then click Done",
"until_url": "*/account*"}`, followed by the steps after the sign in. It
waits up to 5 minutes (`--timeout-ms`); from a shell tool with a shorter
command timeout, raise that timeout or pass a smaller `--timeout-ms`. Do
not poll with snapshots or `wait` while the person works, and never stop
or restart the daemon to hand off: the next steps need the same page.

### Wake up when the person clicks Done

Use `handoff` for any step only the person can do before the task goes
on: a sign in, a choice, an approval, a payment they confirm. When they
may take longer than a minute and your shell tool can run a command in the
background and wake you when it exits, run the handoff that way with a long
wait, then end your turn:

- Claude Code: Bash with `run_in_background: true` and a `timeout` of at
  least the wait, such as 7200000.
- Hermes: `terminal` with `background: true` and `notify_on_complete: true`.

```sh
okyra handoff "Sign in, then click Done" --until-url '*/account*' --timeout-ms 7200000
```

Their Done click, or the page you named, ends the command, and its result
wakes you: carry on from `url` without asking them to type "continue". If
it ends with "did not finish", ask them in the chat. A `status waiting`
message has no Done button and wakes nobody, so use it only when you keep
working.

### Clean up when the task is done

When the whole task is finished, after any handoff, close every page you
opened: `okyra close --all` (MCP: `okyra_close` with `all`). Their tab group
goes with its last tab, so the person's browser keeps no group and no blank
tab of yours. Keep a page open only when the person asked to see it.

## Dialogs: alert, confirm, prompt

An action that opens a JavaScript dialog stops there and returns it as
`dialog {type, message}`. Answer with `dialog {answer, text}`: `accept` is
OK, `dismiss` is Cancel, `text` goes into a prompt. The answer returns the
next dialog if one opens. Other actions fail while a dialog waits. When you
know a dialog is coming, put the answers before the click in the same plan;
they answer the dialogs the next action opens, the click's result lists them
under `answered`, and any left unused are dropped. Never stub
`window.confirm` with `evaluate`.

```json
{ "steps": [
  { "action": "dialog", "answer": "accept" },
  { "action": "dialog", "answer": "accept", "text": "Ana Silva" },
  { "action": "click", "target": "button \"Delete\"" } ] }
```

## When the user must act

In the user's own browser (`OKYRA_CONNECT=extension`) each tab okyra drives
shows an orange border while you work. When they must do something in the
page (sign in, pass a check, press a button you must not), show it there and
then tell them: `okyra_status` with `{"state": "waiting", "message": "Click
Create"}`, a plan's last step `{"action": "status", "state": "waiting",
"message": "Click Create"}`, or `okyra status waiting "Click Create"`. It
stays until your next action. `okyra status idle` clears it. To wait until
they are done, use `handoff` instead.

The user may also take a tab over on their own: a click, a key, a scroll or
typing in it pauses okyra there, and the border turns green. Your next action
on that tab waits until they are idle for a few seconds (8 by default) or
click Give back. A snapshot then starts with `control human`, and `status`
returns `{"control": "human", ...}`. If an action fails with
`human_in_control`, do not retry at once or carry on in another tab: wait,
tell the user what you were about to do, then take a new snapshot before
you act, as they may have changed the page. The daemon's `OKYRA_HUMAN_WAIT_MS`
(default 15000) is how long an action waits before it fails.

## Mac apps: Mail, Notes, Finder, WhatsApp

okyra drives native Mac apps through their accessibility tree, the way it
drives pages: text lines with refs (`button "Send" @a7`), no screenshots.
Give every step of the task in one call, like a plan:
`okyra_app` with `{"app": "TextEdit", "steps": [{"action": "menu", "path":
"File > New"}, {"action": "type", "target": "textbox \"\"", "text": "Hi"},
{"action": "press", "key": "cmd+s"}, {"action": "snapshot", "interactive":
true}]}`. From the shell, one step per call: `okyra app Mail snapshot -i`,
`okyra app Mail click @a7`, `okyra app Notes menu "File > New Note"`.

- Steps: `open`, `snapshot {interactive, max_lines}`, `click {target}`,
  `type {target, text}` (replaces the text), `press {key}` (`Enter`,
  `cmd+s`), `menu {path}`, `wait {quiet_ms, timeout_ms}`.
- Targets: `@a7` from that app's last snapshot, a role and name
  (`button "Send"`), or a screen point `x,y`. Browser refs (`@e3`) do not
  work in apps.
- Prefer `menu` for commands: menu titles are stable and need no snapshot.
- Actions wait until the app stops changing; add no waits to check them.
- A failed step stops the call and returns a fresh snapshot.
- Never typed into: password fields. Never driven: password managers,
  Keychain Access, System Settings, terminals. `OKYRA_APPS=Mail,Notes`
  limits an agent to those apps. `okyra desktop off` stops all desktop
  control at once.
- If the answer says the Accessibility permission is missing, call
  `okyra_doctor` (or run `okyra doctor --fix`) and tell the person to turn on
  Okyra Helper in System Settings. Never try to flip it yourself.

## Settings

Read when the daemon starts. Other agents may share the daemon: never run
`okyra stop --force` and never kill it. A plain `okyra stop` refuses while
others work; `okyra status` shows who. Your pages are your own (set
`OKYRA_AGENT` to a name of yours when you run several agents in one session),
and they survive a daemon restart: `okyra pages` takes them back. In the
user's browser they sit in one tab group per agent. Tabs of an agent with no
call for 30 minutes close on their own (`OKYRA_TAB_IDLE_SECS`, 0 keeps them).
`OKYRA_HEADFUL=1` shows the window. `OKYRA_CHROME` picks the browser binary.
`OKYRA_CONNECT=chrome` (or `brave`, `edge`, `chromium`, a ws:// URL) attaches
to the user's running browser, signed in as them, after they turn on remote
debugging; then act only as they asked, and never type their passwords or buy
anything. `OKYRA_NO_SANDBOX=1` only inside a container.
