#!/bin/zsh
# One headless Claude Code run of a browser task through one tool.
# Usage: bench/run.sh <arm> <task> <run number>
#   arm:  okyra (MCP), skill (okyra CLI taught only by its agent skill), mcpskill
#         (MCP plus the skill), abmcp
#         (agent-browser MCP), abcli (agent-browser CLI)
#   task: t1 read Hacker News, t2 Wikipedia search, t3 httpbin order form,
#         t4 login, t5 TodoMVC single page app, t6 pagination, t7 late content,
#         t8 multi step wizard and t9 filtered table (local fixtures, see below),
#         t10 search then profile page, t11 settings in a modal dialog and t12 list
#         that loads more on scroll (held out set written for B9, local fixtures),
#         t13 compare product pages that open in new tabs, t14 form with validation
#         errors to fix and t15 dashboard chart read (held out set written for B10),
#         t16 expense claim with a receipt dropped on a drop zone (no file input),
#         t17 download one invoice PDF from a billing page and name the saved file,
#         t18 read a fact from a TextEdit document (desktop, needs the helper grant),
#         t19 type a new TextEdit document and save it through the File menu,
#         t22 delete a project behind a confirm, then sign the deletion in a prompt,
#         t23 a sign in behind a human check that the person does (a fixture timer),
#         t27 read the offer code a page shows a phone in dark mode,
#         t26 drag a kanban card into Done, then paste a formatted table into a rich editor,
#         t24 a notes page whose Save fails: report the status, the error code in
#         the response and the console error, t25 a hostile page that breaks
#         Array.prototype.map, JSON.stringify, querySelector and setTimeout,
#         with its answer behind a click and a form
# Env:  BENCH_MODEL  model for claude --model; unset keeps Claude Code's default, which
#                    is not always Opus (the 2026-11-24 rerun got Sonnet 5.5), so pin it
#       BENCH_OUT    output folder, default bench/out
#       BENCH_FIXTURES  base URL serving bench/fixtures, default http://127.0.0.1:8765
#                       (for example: python3 -m http.server 8765 -d bench/fixtures)
#       BENCH_TRANSCRIPT  1 also saves the full stream json transcript as <name>.stream.jsonl
# Needs: cargo build --release; agent-browser on PATH or in $AGENT_BROWSER.
set -u
bench=${0:a:h}; repo=${bench:h}
arm=$1 task=$2 n=$3
out=${BENCH_OUT:-$bench/out}; mkdir -p $out; out=${out:a}
fixtures=${BENCH_FIXTURES:-http://127.0.0.1:8765}
model=(); [[ -n ${BENCH_MODEL:-} ]] && model=(--model $BENCH_MODEL)
okyra=${OKYRA_BIN:-$repo/target/release/okyra}
ab=${AGENT_BROWSER:-$(command -v agent-browser)}
socket=${TMPDIR:-/tmp}/okyra-bench.sock

case $task in
  t1) goal='Open https://news.ycombinator.com and list the top 3 stories with their points. Reply with only the list.' ;;
  t2) goal='Go to https://en.wikipedia.org, type "Rust programming language" into the site search box and submit it, open the article, and tell me the year Rust first appeared according to its infobox. Reply with only the year.' ;;
  t3) goal='Fill in the order form at https://httpbin.org/forms/post: customer name Ana Silva, telephone 555 0101, email ana@example.com, pizza size Medium, toppings Bacon and Onion, preferred delivery time 19:30, comments "Ring twice". Submit it and reply with only the "form" JSON object the server returns.' ;;
  t4) goal='Log in at https://the-internet.herokuapp.com/login with username tomsmith and password SuperSecretPassword! and reply with only the message the site shows after logging in.' ;;
  t5) goal='Open https://todomvc.com/examples/react/dist/ and add three todos: "buy milk", "walk dog", "write report". Mark "walk dog" as completed, then reply with only the item counter text shown at the bottom of the list.' ;;
  t6) goal='Open https://quotes.toscrape.com, click the Next link until you reach page 3, and reply with only the author of the first quote on that page.' ;;
  t7) goal='Open https://the-internet.herokuapp.com/dynamic_loading/2, click Start, and reply with only the text that appears when loading finishes.' ;;
  t8) goal="Open $fixtures/wizard.html and complete the account setup: full name Maria Costa, work email maria.costa@example.org, country Portugal, plan Team, 12 seats, yearly billing, accept the terms, and create the account. Reply with only the reference number shown at the end." ;;
  t9) goal="Open $fixtures/inventory.html and use its filters to show only Hardware items that are in stock. Reply with only the number of matching items and the SKU of the most expensive one, as: <count>, <SKU>" ;;
  t10) goal="Open the staff directory at $fixtures/directory.html, search for people named Okafor, and find the Okafor who works in the Lisbon office. Reply with only that person's phone extension." ;;
  t11) goal="Open $fixtures/settings.html and change the notification settings: turn on the email digest with weekly frequency, turn off push alerts, leave SMS off, and set quiet hours to start at 22:00. Save and apply the change to all devices. Reply with only the confirmation code shown." ;;
  t12) goal="Open $fixtures/jobs.html. The list loads more roles as you scroll. Looking at every role on the board, how many are Remote roles in the Data team, and what is the title of the best paid one? Reply with only: <count>, <title>" ;;
  t13) goal="Open $fixtures/laptops.html. Of the laptops that weigh less than 1.3 kg, which one has the longest battery life? Reply with only its name and price, as: <name>, <price>" ;;
  t14) goal="Open $fixtures/support.html and submit a support ticket: full name Nikos Pappas, email nikos.pappas@example.net, order number 48213, purchase date 3 September 2026, phone +30 210 555 0199, topic Returns, contact me by phone, message \"The left earbud does not charge.\" If the form rejects a value, correct its format the way the form asks and submit again. Reply with only the ticket reference." ;;
  t15) goal="Open $fixtures/dashboard.html. In the EMEA region, which month of 2026 had the highest revenue, and who was the top customer in that month? Reply with only: <month>, <customer>" ;;
  t16) goal="Open $fixtures/attach.html and file an expense claim: amount 42.50, category Travel, and attach the receipt file $bench/fixtures/receipt.pdf. Submit it and reply with only the claim reference." ;;
  t17) goal="Open $fixtures/invoices.html and download the October 2026 invoice PDF into the folder ${TMPDIR:-/tmp}/okyra-bench-downloads. Reply with only the file name it was saved as." ;;
  t23) goal="Open $fixtures/signin.html and get the account code shown on the account page behind it. The sign in has a human check and needs a password the task does not give, so the person must do it. Reply with only the account code." ;;
  t22) goal="Open $fixtures/projects.html and delete the project Atlas (not Atlas Mobile). Sign the deletion with the name Maria Costa. Reply with only the receipt code shown after the deletion." ;;
  t27) goal="Open $fixtures/offer.html as a visitor on a phone in dark mode sees it, with a 390 by 844 screen. Reply with only the offer code the page shows that visitor." ;;
  t26) goal="Open $fixtures/release.html. Move the card \"Fix the export timeout\" into the Done column. Then put this release schedule into the Release notes editor as a formatted table (not plain text), with a header row Version, Date, Owner and the rows 2.4.0, 2026-11-12, Maria and 2.4.1, 2026-11-26, Nikos. Click Publish release and reply with only the release reference shown." ;;
  t24) goal="Open $fixtures/notes.html and click Save. The save fails and the page only says something went wrong. Find out why: reply with only the HTTP status of the failed save request, the error code in its response, and the error the page logged to the console, as: <status>, <code>, <console error>" ;;
  t18) goal="The TextEdit window rota.txt is open. In TextEdit, find the Thursday design review. Reply with only its room and time, as: <room>, <time>" ;;
  t19) goal="In TextEdit, make a new plain text document with the text: Ship list: cables, adapters, labels. Save it with the File menu as t19-ship.txt in the folder ${TMPDIR:-/tmp}/okyra-bench-desktop. Reply with only the saved file's full path." ;;
  t25) goal="Open $fixtures/hostile.html and open a support ticket for order 5521: reason Damaged item, with a refund. Send it and reply with only the ticket number." ;;
  *) echo "unknown task $task" >&2; exit 2 ;;
esac

# t17 names the saved file, so each run starts with an empty folder.
[[ $task == t17 ]] && rm -rf ${TMPDIR:-/tmp}/okyra-bench-downloads
# Desktop tasks: t18 reads a document opened before the run; t19 saves into
# an empty folder that exists, so the save panel can reach it.
# Desktop runs leave windows and files behind; note what was there first so
# the cleanup after the run touches only what the run made.
desktop=0; [[ $task == (t18|t19) ]] && desktop=1
if (( desktop )); then
  marker=$(mktemp)
  kept=$(pgrep -qx TextEdit && osascript -e 'tell application "TextEdit" to get name of every document' 2>/dev/null)
fi
[[ $task == t18 ]] && open -a TextEdit $bench/fixtures/desktop/rota.txt && sleep 1
[[ $task == t19 ]] && rm -rf ${TMPDIR:-/tmp}/okyra-bench-desktop && mkdir -p ${TMPDIR:-/tmp}/okyra-bench-desktop

# Both tools start warm: daemon and browser already up.
work=$PWD
case $arm in
  skill)
    # A fresh folder holds the skill as a project skill, and only project
    # settings load, so the run sees this skill and no user config, skills
    # or MCP servers. Nothing is written to ~/.claude.
    OKYRA_SOCKET=$socket $okyra goto about:blank >/dev/null
    work=$(mktemp -d); $okyra skill install --dir $work/.claude/skills/okyra >/dev/null
    export OKYRA_SOCKET=$socket PATH=${okyra:h}:$PATH
    prompt="Use the okyra skill. $goal"
    extra=(--setting-sources project --allowedTools "Bash(okyra:*)" Skill Write) ;;
  mcpskill)
    # The MCP server plus the skill as its guide, in the same isolated folder.
    OKYRA_SOCKET=$socket $okyra goto about:blank >/dev/null
    work=$(mktemp -d); $okyra skill install --dir $work/.claude/skills/okyra >/dev/null
    print -r -- "{\"mcpServers\":{\"okyra\":{\"command\":\"$okyra\",\"args\":[\"mcp\"],\"env\":{\"OKYRA_SOCKET\":\"$socket\"}}}}" > $out/okyra-mcp.json
    prompt="Use the okyra skill and the okyra browser tools. $goal"
    extra=(--setting-sources project --mcp-config $out/okyra-mcp.json --allowedTools "mcp__okyra__*" Skill) ;;
  okyra*)
    OKYRA_SOCKET=$socket $okyra goto about:blank >/dev/null
    print -r -- "{\"mcpServers\":{\"okyra\":{\"command\":\"$okyra\",\"args\":[\"mcp\"],\"env\":{\"OKYRA_SOCKET\":\"$socket\"}}}}" > $out/okyra-mcp.json
    prompt="Use the okyra browser tools. $goal"
    extra=(--mcp-config $out/okyra-mcp.json --allowedTools "mcp__okyra__*") ;;
  abmcp)
    $ab open about:blank >/dev/null
    print -r -- "{\"mcpServers\":{\"agent-browser\":{\"command\":\"$ab\",\"args\":[\"mcp\"]}}}" > $out/ab-mcp.json
    prompt="Use the agent-browser tools. $goal"
    extra=(--mcp-config $out/ab-mcp.json --allowedTools "mcp__agent-browser__*") ;;
  abcli)
    $ab open about:blank >/dev/null
    prompt="Use the agent-browser CLI through Bash. Run \`agent-browser skills get core\` first to learn it. $goal"
    extra=(--allowedTools "Bash(agent-browser:*)") ;;
  *) echo "unknown arm $arm" >&2; exit 2 ;;
esac

name=$out/$arm-$task-$n
if [[ ${BENCH_TRANSCRIPT:-} == 1 ]]; then
  # Same run, streamed: every message is kept, and the final result event
  # is the same object --output-format json prints, so report.py still works.
  cd $work; PATH=${ab:h}:$PATH command claude -p "$prompt" --output-format stream-json --verbose --strict-mcp-config \
    --disallowedTools WebFetch WebSearch "${model[@]}" "${extra[@]}" < /dev/null > $name.stream.jsonl 2> $name.err
  jq -c 'select(.type == "result")' $name.stream.jsonl | tail -n 1 > $name.json
else
  cd $work; PATH=${ab:h}:$PATH command claude -p "$prompt" --output-format json --strict-mcp-config \
    --disallowedTools WebFetch WebSearch "${model[@]}" "${extra[@]}" < /dev/null > $name.json 2> $name.err
fi
[[ $arm == (skill|mcpskill) ]] && rm -rf $work
[[ $task == t19 ]] && cp ${TMPDIR:-/tmp}/okyra-bench-desktop/t19-ship.txt $name.saved 2>/dev/null
if (( desktop )); then
  # Close the TextEdit documents the run opened, without saving, and leave
  # the person's own documents alone. A file the run saved in the wrong
  # place (home folder) goes to the Trash, where it can be got back.
  pgrep -qx TextEdit && osascript - "$kept" <<'APPLESCRIPT' >/dev/null 2>&1
on run argv
  set kept to item 1 of argv
  tell application "TextEdit"
    repeat with d in (get every document)
      if (", " & kept & ", ") does not contain (", " & (name of d) & ", ") then close d saving no
    end repeat
  end tell
end run
APPLESCRIPT
  for stray in ${(f)"$(find ~ -maxdepth 1 -newer $marker -name '*t19-ship*' 2>/dev/null)"}; do
    [[ -n $stray ]] && osascript -e "tell application \"Finder\" to delete POSIX file \"$stray\"" >/dev/null
  done
  rm -f $marker; rm -rf ${TMPDIR:-/tmp}/okyra-bench-desktop
fi
# A phone or dark mode stays on the page, so it must not reach the next run.
[[ $task == t27 && $arm == (skill|mcpskill|okyra*) ]] && OKYRA_SOCKET=$socket $okyra viewport reset >/dev/null
jq -c '{turns: .num_turns, cost: .total_cost_usd, result: .result[0:80]}' $name.json
