// Unit tests for the status overlay: the state per tab (status.js), the
// overlay drawn in the page (overlay.js, against a small fake DOM), the
// relay's Okyra.status (relay.js) and the chime (chime.js). Run:
// node --test extension/test/ (cargo test runs it too, see
// crates/okyra/tests/extension_js.rs).

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";

// The extension's files are ES modules with no package.json to say so; a
// data: URL loads each as one on every Node version.
async function load(name) {
  const source = await readFile(new URL(`../${name}`, import.meta.url), "utf8");
  return import(`data:text/javascript;base64,${Buffer.from(source).toString("base64")}`);
}

const { ACTION_HOLD_MS, ACTION_MAX_MS, AGENT_HOLD_MS, cleanUpdate, createStatus, nextStatus, viewOf } = await load("status.js");
const { renderOverlay } = await load("overlay.js");
const { createRelay } = await load("relay.js");
const { chime } = await load("chime.js");

const IDLE = { state: "idle" };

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
      now += ms;
      for (const [id, timer] of [...timers].sort((a, b) => a[1].at - b[1].at)) {
        if (timer.at <= now && timers.delete(id)) timer.fn();
      }
    },
  };
}

/** A status keeper whose draws and chimes the test can read. */
function keeper() {
  const clock = fakeClock();
  const drawn = [];
  let chimes = 0;
  const status = createStatus({
    render: (tabId, view) => drawn.push([tabId, view]),
    chime: () => chimes++,
    now: clock.now,
    setTimer: clock.setTimer,
    clearTimer: clock.clearTimer,
  });
  const settle = () => new Promise((resolve) => setImmediate(resolve));
  return { status, clock, drawn, chimes: () => chimes, settle };
}

test("Okyra.status params are checked and trimmed", () => {
  assert.equal(cleanUpdate({ state: "busy" }), null);
  assert.equal(cleanUpdate(undefined), null);
  assert.deepEqual(cleanUpdate({ state: "waiting", message: "  Click\n Create ", point: { x: "4", y: 5 }, explicit: true }), {
    state: "waiting",
    message: "Click Create",
    group: undefined,
    point: { x: 4, y: 5 },
    explicit: true,
    active: undefined,
  });
  assert.equal(cleanUpdate({ state: "working", active: false }).active, false);
  assert.equal(cleanUpdate({ state: "working", point: { x: "left", y: 1 } }).point, undefined);
  assert.equal(cleanUpdate({ state: "working", message: "x".repeat(500) }).message.length, 120);
});

test("working keeps the task and the dot, waiting takes its message, idle clears all", () => {
  const working = nextStatus(IDLE, cleanUpdate({ state: "working", message: "Book flights", explicit: true }), 0);
  assert.equal(working.task, "Book flights");
  assert.equal(working.until, AGENT_HOLD_MS);

  const clicked = nextStatus(working, cleanUpdate({ state: "working", group: "Travel", point: { x: 10, y: 20 } }), 1_000);
  assert.equal(clicked.task, "Book flights", "an action keeps the agent's task");
  assert.equal(clicked.until, AGENT_HOLD_MS, "and never shortens its hold");
  assert.deepEqual(clicked.point, { x: 10, y: 20 });

  const waiting = nextStatus(clicked, cleanUpdate({ state: "waiting", message: "Click Create" }), 2_000);
  assert.deepEqual(viewOf(waiting), { state: "waiting", text: "Waiting for you: Click Create", point: null });

  const again = nextStatus(waiting, cleanUpdate({ state: "working" }), 3_000);
  assert.equal(again.until, 3_000 + ACTION_HOLD_MS);
  assert.deepEqual(viewOf(again), { state: "working", text: "okyra is working: Book flights", point: { x: 10, y: 20 } });

  assert.deepEqual(nextStatus(again, cleanUpdate({ state: "idle" }), 4_000), IDLE);
  const fresh = nextStatus(IDLE, cleanUpdate({ state: "working" }), 5_000);
  assert.equal(fresh.task, undefined, "a new run starts without the old task");
});

test("the pill names the task, else the group, but not the default group", () => {
  assert.equal(viewOf({ state: "working", group: "Invoices" }).text, "okyra is working: Invoices");
  assert.equal(viewOf({ state: "working", group: "Okyra" }).text, "okyra is working");
  assert.equal(viewOf({ state: "working", task: "Fill the form", group: "Invoices" }).text, "okyra is working: Fill the form");
  assert.equal(viewOf({ state: "waiting" }).text, "Waiting for you");
  assert.deepEqual(viewOf(IDLE), { state: "idle", text: "", point: null });
});

test("a working tab goes idle a few seconds after the last action ended", async () => {
  const { status, clock, drawn, settle } = keeper();
  status.set(7, { state: "working", group: "Invoices", active: true });
  clock.advance(ACTION_HOLD_MS * 4);
  assert.equal(status.state(7).state, "working", "a long goto or wait stays working");
  status.set(7, { state: "working", active: false });
  clock.advance(ACTION_HOLD_MS - 1_000);
  status.set(7, { state: "working", point: { x: 1, y: 2 }, active: true });
  status.set(7, { state: "working", active: false });
  clock.advance(ACTION_HOLD_MS - 1);
  assert.equal(status.state(7).state, "working", "each action restarts the wait");
  clock.advance(1);
  assert.equal(status.state(7).state, "idle");
  await settle();
  assert.deepEqual(
    drawn.map(([tab, view]) => [tab, view.state, view.point]),
    [
      [7, "working", null],
      [7, "working", { x: 1, y: 2 }],
      [7, "idle", null],
    ],
  );
});

test("an action lost mid run (a daemon that died) idles in the end", () => {
  const { status, clock } = keeper();
  status.set(2, { state: "working", active: true });
  clock.advance(ACTION_MAX_MS);
  assert.equal(status.state(2).state, "idle");
});

test("an action that ends after the agent asked for waiting keeps waiting", () => {
  const { status } = keeper();
  status.set(4, { state: "working", active: true });
  status.set(4, { state: "waiting", message: "Click Create", explicit: true });
  status.set(4, { state: "working", active: false });
  assert.equal(status.state(4).state, "waiting");
  status.set(4, { state: "working", active: true });
  assert.equal(status.state(4).state, "working", "the next action clears it");
});

test("waiting stays until the next action or idle, and chimes once", async () => {
  const { status, clock, chimes, settle } = keeper();
  status.set(3, { state: "working" });
  status.set(3, { state: "waiting", message: "Sign in" });
  status.set(3, { state: "waiting", message: "Still waiting" });
  clock.advance(10 * AGENT_HOLD_MS);
  assert.equal(status.state(3).state, "waiting");
  await settle();
  assert.equal(chimes(), 1, "only on entering waiting");

  status.set(3, { state: "working" });
  assert.equal(status.state(3).state, "working");
  status.set(3, { state: "waiting" });
  status.set(3, { state: "idle" });
  assert.equal(status.state(3).state, "idle");
  await settle();
  assert.equal(chimes(), 2);
});

test("a handoff shows Done until the person clicks it, then says okyra carries on", async () => {
  assert.equal(cleanUpdate({ state: "waiting", handoff: true }).handoff, true);
  assert.equal("handoff" in cleanUpdate({ state: "waiting", handoff: "yes" }), false);

  const { status, drawn, settle } = keeper();
  assert.equal(status.finish(1), false, "nothing to finish");
  status.set(1, { state: "waiting", message: "Click Create", explicit: true });
  assert.equal(status.finish(1), false, "a plain waiting has no Done");
  status.set(1, { state: "waiting", message: "Sign in", explicit: true, handoff: true });
  await settle();
  assert.deepEqual(drawn.at(-1), [1, { state: "waiting", text: "Waiting for you: Sign in", point: null, button: "Done" }]);
  assert.equal(status.handedBack(1), false);

  assert.equal(status.finish(1), true);
  assert.equal(status.finish(1), false, "once");
  await settle();
  assert.deepEqual(drawn.at(-1), [1, { state: "waiting", text: "Thanks, okyra carries on", point: null }]);
  assert.equal(status.handedBack(1), true);
  assert.equal(status.handedBack(2), false, "another tab");

  status.set(1, { state: "waiting", message: "Sign in again", explicit: true, handoff: true });
  assert.equal(status.handedBack(1), false, "a new handoff starts over");
  status.set(1, { state: "idle", explicit: true });
  assert.equal(status.handedBack(1), false);
});

test("an action in the tab during a handoff keeps its Done button", async () => {
  const { status, drawn, settle } = keeper();
  status.set(1, { state: "waiting", message: "Sign in", explicit: true, handoff: true });
  status.set(1, { state: "working", active: true });
  status.set(1, { state: "working", active: false });
  await settle();
  assert.deepEqual(drawn.at(-1), [1, { state: "waiting", text: "Waiting for you: Sign in", point: null, button: "Done" }]);
  assert.equal(status.takeOver(1), false, "the person's input does not turn it into Give back");
  assert.equal(status.finish(1), true, "Done still ends it");
});

test("the same view is drawn once; release and navigation draw again", async () => {
  const { status, drawn, settle } = keeper();
  status.set(5, { state: "working" });
  status.set(5, { state: "working" });
  status.refresh(5);
  status.refresh(6);
  status.release(5);
  status.refresh(5);
  status.release(9);
  await settle();
  assert.deepEqual(
    drawn.map(([tab, view]) => [tab, view.state]),
    [
      [5, "working"],
      [5, "working"],
      [5, "idle"],
      [9, "idle"],
    ],
  );
});

test("a failed draw (a page okyra cannot script) is not an error", async () => {
  const status = createStatus({ render: () => Promise.reject(new Error("Cannot access a chrome:// URL")) });
  assert.equal(status.set(1, { state: "working" }), true);
  assert.equal(status.set(1, { state: "busy" }), false);
  status.forget(1);
  await new Promise((resolve) => setImmediate(resolve));
});

// ---- overlay.js against a small fake DOM

class FakeElement {
  constructor(tag) {
    this.tag = tag;
    this.children = [];
    this.parent = null;
    this.attributes = {};
    this.style = {};
    this.className = "";
    this.textContent = "";
  }
  setAttribute(name, value) {
    this.attributes[name] = value;
  }
  addEventListener(type, listener) {
    this.listeners = { ...this.listeners, [type]: listener };
  }
  showPopover() {
    if (this.open) throw new Error("InvalidStateError: already open");
    this.open = true;
    layer.push(this);
  }
  hidePopover() {
    this.open = false;
    layer.splice(layer.indexOf(this), 1);
  }
  matches(selector) {
    return selector === ":popover-open" && this.open === true;
  }
  attachShadow(init) {
    this.shadow = { init, children: [], append: (...kids) => this.shadow.children.push(...kids) };
    return this.shadow;
  }
  append(...kids) {
    for (const kid of kids) {
      kid.parent = this;
      this.children.push(kid);
    }
  }
  remove() {
    if (!this.parent) return;
    this.parent.children = this.parent.children.filter((kid) => kid !== this);
    this.parent = null;
  }
  get isConnected() {
    return this.parent !== null;
  }
}

/** The browser's top layer: last in is drawn on top. */
const layer = [];
const listeners = new Map();

function fire(type, target) {
  for (const listener of listeners.get(type) ?? []) listener({ type, target });
}

function fakePage() {
  const html = new FakeElement("html");
  html.parent = "document";
  layer.length = 0;
  listeners.clear();
  globalThis.document = {
    documentElement: html,
    createElement: (tag) => new FakeElement(tag),
    addEventListener(type, listener, capture) {
      assert.equal(capture, true, "toggle does not bubble, so only capture sees it");
      listeners.set(type, [...(listeners.get(type) ?? []), listener]);
    },
    removeEventListener(type, listener) {
      listeners.set(type, (listeners.get(type) ?? []).filter((l) => l !== listener));
    },
  };
  delete globalThis.__okyraStatusOverlay;
  const host = () => html.children.find((kid) => kid.tag === "okyra-status");
  const part = (name) => host()?.shadow.children.find((kid) => kid.className.split(" ")[0] === name);
  return { html, host, part };
}

test("the overlay sits above the page, takes no clicks, and hides from it", () => {
  const { html, host, part } = fakePage();
  renderOverlay({ state: "working", text: "okyra is working: Invoices", point: null });
  const style = host().attributes.style;
  assert.match(style, /z-index: 2147483647 !important/);
  assert.match(style, /pointer-events: none !important/);
  assert.equal(host().shadow.init.mode, "closed");
  const css = host().shadow.children.find((kid) => kid.tag === "style").textContent;
  assert.match(css, /\* \{ pointer-events: none !important;/);
  assert.match(css, /@media \(prefers-reduced-motion: reduce\)/);
  assert.equal(part("frame").className, "frame working");
  assert.equal(part("pill").textContent, "okyra is working: Invoices");
  assert.equal(part("dot").className, "dot", "no dot before the first point");

  renderOverlay({ state: "working", text: "okyra is working", point: { x: 420, y: 260 } });
  assert.equal(html.children.length, 1, "one overlay per document");
  assert.equal(part("dot").className, "dot on");
  assert.equal(part("dot").style.transform, "translate(420px, 260px)");

  renderOverlay({ state: "waiting", text: "Waiting for you: Click Create", point: null });
  assert.equal(part("frame").className, "frame waiting");
  assert.equal(part("pill").className, "pill waiting");
  assert.equal(part("dot").className, "dot");

  renderOverlay({ state: "idle", text: "", point: null });
  assert.equal(host(), undefined);
  assert.equal(globalThis.__okyraStatusOverlay, undefined);
});

test("the overlay stays above a modal dialog, a popover or fullscreen", () => {
  const { host } = fakePage();
  renderOverlay({ state: "working", text: "okyra is working", point: null });
  assert.equal(host().attributes.popover, "manual");
  assert.deepEqual(layer, [host()], "in the top layer");

  const dialog = new FakeElement("dialog");
  layer.push(dialog); // showModal()
  fire("toggle", dialog);
  assert.equal(layer.at(-1), host(), "back on top of the dialog");

  fire("toggle", host());
  assert.equal(layer.length, 2, "its own toggle does not loop");

  const video = new FakeElement("video");
  layer.push(video); // requestFullscreen()
  fire("fullscreenchange", video);
  assert.equal(layer.at(-1), host());

  renderOverlay({ state: "idle", text: "", point: null });
  assert.deepEqual(listeners.get("toggle"), [], "idle stops listening");
  assert.deepEqual(listeners.get("fullscreenchange"), []);
});

test("the overlay comes back when the page removed it", () => {
  const { host } = fakePage();
  renderOverlay({ state: "working", text: "okyra is working", point: null });
  host().remove();
  renderOverlay({ state: "working", text: "okyra is working", point: null });
  assert.ok(host()?.isConnected);
});

test("the Done button takes clicks and tells the extension", async () => {
  const { host } = fakePage();
  const done = () => host().shadow.children.find((kid) => kid.tag === "button");
  renderOverlay({ state: "waiting", text: "Waiting for you: Click Create", point: null });
  assert.equal(done().className, "done", "hidden on a plain waiting");
  renderOverlay({ state: "waiting", text: "Waiting for you: Sign in", point: null, button: "Done" });
  assert.equal(done().className, "done on");
  const css = host().shadow.children.find((kid) => kid.tag === "style").textContent;
  assert.match(css, /\.done \{[^}]*pointer-events: auto !important;/);

  const messages = [];
  globalThis.chrome = { runtime: { sendMessage: async (message) => messages.push(message) } };
  let stopped = false;
  done().listeners.click({ stopPropagation: () => (stopped = true) });
  await new Promise((resolve) => setImmediate(resolve));
  delete globalThis.chrome;
  assert.deepEqual(messages, [{ okyra: "handoff-done" }]);
  assert.equal(stopped, true, "the page never sees the click");
});

test("while the person has control, the button says Give back and hands the tab back", async () => {
  const { host, part } = fakePage();
  const button = () => host().shadow.children.find((kid) => kid.tag === "button");
  renderOverlay(viewOf({ state: "working" }, true));
  assert.equal(part("frame").className, "frame human");
  assert.equal(part("pill").textContent, "You have control, okyra paused");
  assert.equal(button().className, "done on human");
  assert.equal(button().textContent, "Give back");
  const messages = [];
  globalThis.chrome = { runtime: { sendMessage: async (message) => messages.push(message) } };
  button().listeners.click({ stopPropagation() {} });
  renderOverlay({ state: "waiting", text: "Waiting for you: Sign in", point: null, button: "Done" });
  button().listeners.click({ stopPropagation() {} });
  await new Promise((resolve) => setImmediate(resolve));
  delete globalThis.chrome;
  assert.deepEqual(messages, [{ okyra: "give-back" }, { okyra: "handoff-done" }]);
  assert.equal(button().textContent, "Done");
});

test("renderOverlay needs nothing from its module, as chrome.scripting sends its source alone", () => {
  const alone = new Function(`return (${renderOverlay.toString()})`)();
  const { host } = fakePage();
  alone({ state: "waiting", text: "Waiting for you", point: null });
  assert.ok(host());
});

// ---- relay.js: Okyra.status, and clearing the overlay on release

function relayWithStatus() {
  const updates = [];
  const released = [];
  const sent = [];
  let nextTab = 20;
  const targets = [{ id: "T11", tabId: 11, type: "page", title: "Mine", url: "https://example.com/", attached: false }];
  const relay = createRelay({
    debuggerApi: {
      async attach() {},
      async detach() {},
      async sendCommand() {
        return {};
      },
      async getTargets() {
        return targets;
      },
    },
    tabs: {
      async openTab({ url }) {
        const tabId = nextTab++;
        targets.push({ id: `T${tabId}`, tabId, type: "page", title: "", url, attached: false });
        return tabId;
      },
      async closeTab() {},
      async groupTab() {},
      async version() {
        return {};
      },
    },
    send: (message) => sent.push(message),
    status: {
      set(tabId, params) {
        updates.push([tabId, params]);
        return params.state !== "busy";
      },
      release: (tabId) => released.push(tabId),
      handedBack: (tabId) => tabId === 20,
    },
  });
  let id = 0;
  const call = async (method, params = {}) => {
    sent.length = 0;
    await relay.handle({ id: ++id, method, params });
    return sent[0];
  };
  return { relay, call, updates, released };
}

test("Okyra.status shows only in tabs okyra opened", async () => {
  const { call, updates } = relayWithStatus();
  const { result } = await call("Target.createTarget", { url: "about:blank" });
  assert.deepEqual(await call("Okyra.status", { targetId: result.targetId, state: "waiting", message: "Click Create" }), {
    id: 2,
    result: {},
  });
  assert.deepEqual(updates, [[20, { state: "waiting", message: "Click Create" }]]);

  assert.deepEqual((await call("Okyra.status", { targetId: "T11", state: "working" })).result, {}, "the person's tab");
  assert.deepEqual((await call("Okyra.status", { targetId: "T404", state: "working" })).result, {}, "a closed tab");
  assert.equal(updates.length, 1);

  const bad = await call("Okyra.status", { targetId: result.targetId, state: "busy" });
  assert.equal(bad.error.code, -32602);
});

test("Okyra.handoffDone says whether the person clicked Done, in okyra's tabs only", async () => {
  const { call } = relayWithStatus();
  const { result } = await call("Target.createTarget", { url: "about:blank" });
  assert.deepEqual((await call("Okyra.handoffDone", { targetId: result.targetId })).result, { done: true });
  assert.deepEqual((await call("Okyra.handoffDone", { targetId: "T11" })).result, { done: false }, "the person's tab");
  assert.deepEqual((await call("Okyra.handoffDone", { targetId: "T404" })).result, { done: false }, "a closed tab");
});

test("the overlay goes when okyra lets go of the tab", async () => {
  const { relay, call, released } = relayWithStatus();
  const first = (await call("Target.createTarget", {})).result.targetId;
  const second = (await call("Target.createTarget", {})).result.targetId;
  const a = (await call("Target.attachToTarget", { targetId: first })).result.sessionId;
  const b = (await call("Target.attachToTarget", { targetId: first })).result.sessionId;
  await call("Target.attachToTarget", { targetId: second });

  await call("Target.detachFromTarget", { sessionId: a });
  assert.deepEqual(released, [], "another session still uses the tab");
  await call("Target.detachFromTarget", { sessionId: b });
  assert.deepEqual(released, [20]);

  relay.onDetach({ tabId: 21 }, "canceled_by_user");
  assert.deepEqual(released, [20, 21], "Cancel on the debugging bar");

  await call("Target.attachToTarget", { targetId: first });
  await relay.detachAll();
  assert.deepEqual(released, [20, 21, 20], "okyra stopped");
  assert.deepEqual(relay.ownedTabs(), [20, 21]);
  assert.equal(relay.ownsTab(20), true);
  assert.equal(relay.ownsTab(11), false, "the person's own tab");
});

test("the chime is two short tones", () => {
  const started = [];
  class FakeAudioContext {
    currentTime = 0;
    destination = {};
    createOscillator() {
      return {
        frequency: {},
        connect: (next) => next,
        start: (at) => started.push(at),
        stop() {},
        set type(_) {},
      };
    }
    createGain() {
      return { gain: { setValueAtTime() {}, exponentialRampToValueAtTime() {} }, connect: (next) => next };
    }
    close() {}
  }
  chime(FakeAudioContext);
  assert.equal(started.length, 2);
});
