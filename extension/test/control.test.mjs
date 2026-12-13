// Unit tests for taking over: the input log and watcher (control.js), who
// has a tab in the status keeper (status.js), and the relay's onInput,
// Okyra.control and refusal of input (relay.js). Run: node --test
// extension/test/ (cargo test runs it too, see crates/okyra/tests/extension_js.rs).

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";

// The extension's files are ES modules with no package.json to say so; a
// data: URL loads each as one on every Node version.
async function load(name) {
  const source = await readFile(new URL(`../${name}`, import.meta.url), "utf8");
  return import(`data:text/javascript;base64,${Buffer.from(source).toString("base64")}`);
}

const { AGENT_GRACE_MS, INPUT_EVENTS, createInputLog, isInputMethod, watchInput } = await load("control.js");
const { DEFAULT_TAKEOVER_IDLE_MS, HUMAN_TEXT, createStatus, viewOf } = await load("status.js");
const { HUMAN_IN_CONTROL, createRelay } = await load("relay.js");

/** A clock and timers the test moves by hand. */
function fakeClock() {
  let now = 1_000;
  let nextId = 1;
  const timers = new Map();
  return {
    now: () => now,
    setTimer(fn, ms) {
      const id = nextId++;
      timers.set(id, { fn, at: now + ms });
      return id;
    },
    clearTimer(id) {
      timers.delete(id);
    },
    advance(ms) {
      const end = now + ms;
      for (;;) {
        const due = [...timers].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
        if (!due) break;
        now = Math.max(now, due[1].at);
        timers.delete(due[0]);
        due[1].fn();
      }
      now = end;
    },
  };
}

/** Draws run after a microtask; this lets them. */
const flush = () => new Promise((resolve) => setImmediate(resolve));

function keeper(clock = fakeClock()) {
  const drawn = [];
  const status = createStatus({
    render: (tabId, view) => drawn.push([tabId, view]),
    now: clock.now,
    setTimer: clock.setTimer,
    clearTimer: clock.clearTimer,
  });
  return { status, clock, drawn, last: () => drawn.at(-1)?.[1] };
}

// ---- control.js

test("CDP input and file inputs count as okyra's input; scripts do not", () => {
  assert.ok(isInputMethod("Input.dispatchMouseEvent"));
  assert.ok(isInputMethod("Input.insertText"));
  assert.ok(isInputMethod("DOM.setFileInputFiles"));
  assert.ok(!isInputMethod("Runtime.evaluate"));
  assert.ok(!isInputMethod("Page.navigate"));
});

test("input during okyra's input command, and a short grace after, is okyra's", async () => {
  const clock = fakeClock();
  const log = createInputLog({ now: clock.now });
  assert.equal(log.isAgent(20, "pointerdown"), false, "nothing sent yet");

  let during;
  await log.track(20, "Input.dispatchMouseEvent", async () => {
    during = log.isAgent(20, "pointerdown");
  });
  assert.equal(during, true);
  clock.advance(AGENT_GRACE_MS);
  assert.equal(log.isAgent(20, "keydown"), true, "the page's message may come after the reply");
  clock.advance(1);
  assert.equal(log.isAgent(20, "keydown"), false);
  assert.equal(log.isAgent(21, "keydown"), false, "per tab");

  await log.track(20, "Runtime.evaluate", async () => {
    during = log.isAgent(20, "pointerdown");
  });
  assert.equal(during, false, "a script makes no trusted pointer input");
});

test("a running action makes a trusted input event okyra's, but not a click or a key", () => {
  const clock = fakeClock();
  const log = createInputLog({ now: clock.now });
  log.acting(20, true);
  clock.advance(10_000);
  assert.equal(log.isAgent(20, "input"), true, "execCommand in a paste fires a trusted input");
  assert.equal(log.isAgent(20, "pointerdown"), false);
  assert.equal(log.isAgent(20, "wheel"), false);
  log.acting(20, false);
  clock.advance(AGENT_GRACE_MS + 1);
  assert.equal(log.isAgent(20, "input"), false);
  log.acting(20, false);
  assert.equal(log.isAgent(20, "input"), true, "an end with no start only adds grace");
});

test("the watcher reports trusted input, at most every 250 ms, and never its own overlay", async () => {
  const listeners = new Map();
  const messages = [];
  let at = 0;
  const saved = { add: globalThis.addEventListener, performance: globalThis.performance };
  globalThis.addEventListener = (type, listener, options) => {
    assert.equal(options.capture, true, "seen before the page can stop it");
    listeners.set(type, listener);
  };
  Object.defineProperty(globalThis, "performance", { value: { now: () => at }, configurable: true });
  globalThis.chrome = { runtime: { sendMessage: async (m) => messages.push(m) } };
  try {
    const alone = new Function(`return (${watchInput.toString()})`)();
    alone();
    alone();
    assert.deepEqual([...listeners.keys()], INPUT_EVENTS, "self contained, and the same events");
    const fire = (type, isTrusted = true, target = { localName: "input" }) => listeners.get(type)({ type, isTrusted, target });

    fire("pointerdown", false);
    fire("pointerdown", true, { localName: "okyra-status" });
    fire("keydown");
    at = 100;
    fire("keydown");
    at = 300;
    fire("wheel");
    await new Promise((resolve) => setImmediate(resolve));
    assert.deepEqual(messages, [
      { okyra: "input", type: "keydown" },
      { okyra: "input", type: "wheel" },
    ]);
  } finally {
    globalThis.addEventListener = saved.add;
    Object.defineProperty(globalThis, "performance", { value: saved.performance, configurable: true });
    delete globalThis.chrome;
    delete globalThis.__okyraInputWatch;
  }
});

// ---- status.js

test("the person takes a tab: okyra is paused, then gets it back once they are idle", async () => {
  const { status, clock, last } = keeper();
  status.set(20, { state: "working", active: false });
  assert.deepEqual(status.control(20), { control: "agent" });

  assert.equal(status.takeOver(20), true);
  await flush();
  assert.deepEqual(last(), { state: "human", text: HUMAN_TEXT, point: null, button: "Give back", action: "give-back" });
  clock.advance(3_000);
  assert.deepEqual(status.control(20), { control: "human", idle_ms: 3_000, back_in_ms: DEFAULT_TAKEOVER_IDLE_MS - 3_000 });

  // More input restarts the idle wait.
  status.takeOver(20);
  clock.advance(DEFAULT_TAKEOVER_IDLE_MS - 1);
  assert.equal(status.control(20).control, "human");
  clock.advance(1);
  assert.deepEqual(status.control(20), { control: "agent" });
  await flush();
  assert.equal(last().state, "idle", "the working status ran out meanwhile");
});

test("Give back returns the tab at once; the idle time comes from the options", () => {
  const { status, clock } = keeper();
  assert.equal(status.giveBack(20), false, "nobody took it");
  status.setIdle(2_000);
  status.takeOver(20);
  assert.equal(status.giveBack(20), true);
  assert.equal(status.control(20).control, "agent");

  status.takeOver(20);
  clock.advance(2_000);
  assert.equal(status.control(20).control, "agent", "2 s from the options");
  status.setIdle(Number.NaN);
  status.takeOver(20);
  clock.advance(2_000);
  assert.equal(status.control(20).control, "agent", "a bad value keeps the last one");
});

test("input during a handoff changes nothing, and Done hands the tab back", async () => {
  const { status, last } = keeper();
  status.set(20, { state: "waiting", message: "Sign in", handoff: true, explicit: true });
  assert.equal(status.takeOver(20), false, "the handoff already waits for the person");
  await flush();
  assert.equal(last().button, "Done");
  assert.equal(status.control(20).control, "agent");

  // The person took the tab before okyra handed off: Done gives it back.
  const other = keeper();
  other.status.takeOver(21);
  other.status.set(21, { state: "waiting", message: "Sign in", handoff: true, explicit: true });
  await flush();
  assert.equal(other.last().button, "Done", "the handoff shows over the takeover");
  assert.equal(other.status.finish(21), true);
  assert.equal(other.status.control(21).control, "agent");
});

test("okyra letting go of the tab ends the takeover", () => {
  const { status, clock } = keeper();
  status.takeOver(20);
  status.release(20);
  assert.equal(status.control(20).control, "agent");
  status.takeOver(20);
  status.forget(20);
  clock.advance(DEFAULT_TAKEOVER_IDLE_MS);
  assert.equal(status.control(20).control, "agent");
  assert.equal(viewOf({ state: "idle" }).state, "idle", "no person, no takeover view");
});

// ---- relay.js

function relayWithPerson() {
  const clock = fakeClock();
  const { status } = keeper(clock);
  const inputs = createInputLog({ now: clock.now });
  const commands = [];
  const sent = [];
  let relay;
  const targets = [{ id: "T11", tabId: 11, type: "page", title: "Mine", url: "https://example.com/", attached: false }];
  relay = createRelay({
    debuggerApi: {
      async attach() {},
      async detach() {},
      async getTargets() {
        return targets;
      },
      async sendCommand(_debuggee, method) {
        commands.push(method);
        // The page sees the click while it is dispatched.
        if (method === "Input.dispatchMouseEvent") relay.onInput(20, "pointerdown");
        return {};
      },
    },
    tabs: {
      async openTab({ url }) {
        targets.push({ id: "T20", tabId: 20, type: "page", title: "", url, attached: false });
        return 20;
      },
      async closeTab() {},
      async groupTab() {},
      async version() {
        return {};
      },
    },
    send: (message) => sent.push(message),
    status,
    inputs,
  });
  let id = 0;
  const call = async (method, params = {}, sessionId) => {
    sent.length = 0;
    await relay.handle({ id: ++id, method, params, sessionId });
    return sent[0];
  };
  return { relay, call, clock, status, commands };
}

test("okyra's own clicks never count as the person's; any other input does", async () => {
  const { relay, call, clock } = relayWithPerson();
  await call("Target.createTarget", { url: "about:blank" });
  const { result } = await call("Target.attachToTarget", { targetId: "T20" });
  const session = result.sessionId;

  await call("Input.dispatchMouseEvent", { type: "mousePressed", x: 1, y: 1 }, session);
  assert.equal(relay.onInput(20, "pointerdown"), false, "its message came just after the reply");
  assert.deepEqual((await call("Okyra.control", { targetId: "T20" })).result, { control: "agent" });

  // A paste runs a script that fires a trusted input event.
  await call("Okyra.status", { targetId: "T20", state: "working", active: true });
  assert.equal(relay.onInput(20, "input"), false);
  await call("Okyra.status", { targetId: "T20", state: "working", active: false });

  clock.advance(AGENT_GRACE_MS + 1);
  assert.equal(relay.onInput(11, "keydown"), false, "the person's own tab is not okyra's business");
  assert.equal(relay.onInput(20, "keydown"), true, "the person typed");
  const { result: control } = await call("Okyra.control", { targetId: "T20" });
  assert.equal(control.control, "human");
  assert.deepEqual((await call("Okyra.control", { targetId: "T11" })).result, { control: "agent" });
});

test("the relay refuses okyra's input while the person has the tab, but not its reads", async () => {
  const { relay, call, commands } = relayWithPerson();
  await call("Target.createTarget", { url: "about:blank" });
  const { result } = await call("Target.attachToTarget", { targetId: "T20" });
  relay.onInput(20, "wheel");

  const refused = await call("Input.dispatchKeyEvent", { type: "keyDown", key: "a" }, result.sessionId);
  assert.deepEqual(refused.error, { code: -32000, message: HUMAN_IN_CONTROL });
  assert.match(HUMAN_IN_CONTROL, /^human_in_control: /, "the daemon reads the code");
  assert.ok(!commands.includes("Input.dispatchKeyEvent"));

  const read = await call("Runtime.evaluate", { expression: "document.title" }, result.sessionId);
  assert.deepEqual(read.result, {});
});
