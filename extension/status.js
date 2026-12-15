// What okyra is doing in each of its tabs: working, waiting for the
// person, or idle. The daemon sends Okyra.status (relay.js); this keeps the
// state per tab, idles a working tab a few seconds after okyra's last
// action on it finished,
// and asks `render` to draw the overlay (overlay.js). It also keeps who
// controls the tab: once the person uses it (control.js tells the relay),
// okyra is paused there until they are idle for a while, click Give back,
// or click Done on a handoff. No chrome.* globals:
// background.js passes them in, and extension/test/status.test.mjs runs
// this file in Node with a fake clock.

export const STATES = ["working", "waiting", "idle"];
/** A working tab goes idle this long after okyra's last action on it ended. */
export const ACTION_HOLD_MS = 5_000;
/** An action still running after this is taken as lost (a daemon that died). */
export const ACTION_MAX_MS = 120_000;
/** After `okyra status working`, so an agent thinking between calls keeps it. */
export const AGENT_HOLD_MS = 60_000;
/** The person gives a tab back to okyra after this long with no input. */
export const DEFAULT_TAKEOVER_IDLE_MS = 8_000;
export const HUMAN_TEXT = "You have control, okyra paused";
const MESSAGE_MAX = 120;
const DEFAULT_GROUP = "Okyra";

const IDLE = Object.freeze({ state: "idle" });

function clean(text) {
  if (typeof text !== "string") return undefined;
  const one = text.replace(/\s+/g, " ").trim();
  if (!one) return undefined;
  return one.length > MESSAGE_MAX ? `${one.slice(0, MESSAGE_MAX - 1)}…` : one;
}

/** Okyra.status params as the daemon sent them, checked; null when unusable. */
export function cleanUpdate(params) {
  if (!STATES.includes(params?.state)) return null;
  const point = params.point;
  const x = Number(point?.x);
  const y = Number(point?.y);
  return {
    state: params.state,
    message: clean(params.message),
    group: clean(params.group),
    point: point && Number.isFinite(x) && Number.isFinite(y) ? { x, y } : undefined,
    explicit: params.explicit === true,
    // true: an action starts, false: it ended, absent: the agent spoke.
    active: typeof params.active === "boolean" ? params.active : undefined,
    // `okyra handoff`: waiting shows a Done button.
    ...(params.handoff === true && { handoff: true }),
  };
}

/**
 * The state after `update`, at time `now`. A working update keeps the
 * task named by an earlier `okyra status working "<task>"` and the dot's
 * last point; waiting stays until the next action starts. A running action
 * keeps working however long it takes; the idle wait starts when it ends.
 */
export function nextStatus(previous, update, now) {
  if (update.state === "idle") return IDLE;
  const busy = previous.state !== "idle";
  const working = previous.state === "working";
  // An action that ended after the agent asked for waiting changes nothing.
  if (update.state === "working" && update.active === false && !working) return previous;
  // An open handoff keeps its Done button until Done, idle or a new waiting.
  if (update.state === "working" && handingOff(previous)) return previous;
  const group = update.group ?? previous.group;
  const point = update.point ?? previous.point;
  if (update.state === "waiting") {
    const waiting = { state: "waiting", message: update.message, task: busy ? previous.task : undefined, group, point };
    return update.handoff ? { ...waiting, handoff: true, done: false } : waiting;
  }
  const held = Math.max(working ? previous.held : 0, update.explicit ? now + AGENT_HOLD_MS : 0);
  let until;
  if (update.active === true) until = now + ACTION_MAX_MS;
  else if (update.active === false || !working) until = now + ACTION_HOLD_MS;
  else until = previous.until;
  return {
    state: "working",
    task: update.message ?? (busy ? previous.task : undefined),
    group,
    point,
    held,
    until: Math.max(until, held),
  };
}

/** True while a handoff waits for the person's Done. */
const handingOff = (status) => status.handoff === true && !status.done;

/** What the overlay shows for a state: its state, pill text and dot point.
 * `human`: the person has control, which an open handoff already gives. */
export function viewOf(status, human = false) {
  if (human && !handingOff(status)) {
    return { state: "human", text: HUMAN_TEXT, point: null, button: "Give back", action: "give-back" };
  }
  if (status.state === "working") {
    const name = status.task ?? (status.group === DEFAULT_GROUP ? undefined : status.group);
    return { state: "working", text: name ? `okyra is working: ${name}` : "okyra is working", point: status.point ?? null };
  }
  if (status.state === "waiting" && status.done) {
    return { state: "waiting", text: "Thanks, okyra carries on", point: null };
  }
  if (status.state === "waiting") {
    const text = status.message ? `Waiting for you: ${status.message}` : "Waiting for you";
    return status.handoff ? { state: "waiting", text, point: null, button: "Done" } : { state: "waiting", text, point: null };
  }
  return { state: "idle", text: "", point: null };
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/**
 * Status of every tab okyra drives.
 *
 * - render(tabId, view) draws `view` in the tab; it may fail on a page the
 *   extension cannot script, and is not awaited.
 * - chime() runs when a tab starts waiting for the person.
 */
export function createStatus({
  render,
  chime = () => {},
  now = Date.now,
  setTimer = setTimeout,
  clearTimer = clearTimeout,
  idleMs = DEFAULT_TAKEOVER_IDLE_MS,
}) {
  /** tabId: { status, shown, timer, human, humanTimer }. `human` is the
   * time of the person's last input while they have control, else null. */
  const tabs = new Map();

  function entry(tabId) {
    let tab = tabs.get(tabId);
    if (!tab) {
      tab = { status: IDLE, shown: null, timer: null, human: null, humanTimer: null };
      tabs.set(tabId, tab);
    }
    return tab;
  }

  /** Gives the tab back to okyra; true when the person had it. */
  function handBack(tab) {
    clearTimer(tab.humanTimer);
    tab.humanTimer = null;
    if (tab.human === null) return false;
    tab.human = null;
    return true;
  }

  /** Gives the tab back once the person has been idle for `idleMs`. */
  function watchIdle(tabId, tab) {
    clearTimer(tab.humanTimer);
    tab.humanTimer = setTimer(() => {
      tab.humanTimer = null;
      if (tab.human === null) return;
      if (now() - tab.human < idleMs) return watchIdle(tabId, tab);
      handBack(tab);
      draw(tabId, tab);
    }, Math.max(0, tab.human + idleMs - now()));
  }

  function draw(tabId, tab, force = false) {
    const view = viewOf(tab.status, tab.human !== null);
    if (!force && same(view, tab.shown)) return;
    tab.shown = view;
    Promise.resolve()
      .then(() => render(tabId, view))
      .catch(() => {});
  }

  function schedule(tabId, tab) {
    clearTimer(tab.timer);
    tab.timer = null;
    if (tab.status.state !== "working") return;
    tab.timer = setTimer(() => {
      tab.timer = null;
      if (tab.status.state !== "working") return;
      if (now() < tab.status.until) return schedule(tabId, tab);
      tab.status = IDLE;
      draw(tabId, tab);
    }, Math.max(0, tab.status.until - now()));
  }

  return {
    /** Applies Okyra.status params to the tab; false when they are unusable. */
    set(tabId, params) {
      const update = cleanUpdate(params);
      if (!update) return false;
      const tab = entry(tabId);
      const before = tab.status.state;
      tab.status = nextStatus(tab.status, update, now());
      schedule(tabId, tab);
      draw(tabId, tab);
      if (tab.status.state === "waiting" && before !== "waiting") {
        Promise.resolve()
          .then(chime)
          .catch(() => {});
      }
      return true;
    },

    /** okyra let go of the tab: no overlay. Draws even when the state is
     * unknown, as after the service worker restarted. */
    release(tabId) {
      const tab = entry(tabId);
      handBack(tab);
      tab.status = IDLE;
      schedule(tabId, tab);
      draw(tabId, tab, true);
    },

    /** The tab closed. */
    forget(tabId) {
      const tab = tabs.get(tabId);
      if (tab) {
        clearTimer(tab.timer);
        handBack(tab);
      }
      tabs.delete(tabId);
    },

    /** The tab loaded a new document, which has no overlay yet. */
    refresh(tabId) {
      const tab = tabs.get(tabId);
      if (tab && (tab.status.state !== "idle" || tab.human !== null)) draw(tabId, tab, true);
    },

    state(tabId) {
      return tabs.get(tabId)?.status ?? IDLE;
    },

    /** The person clicked Done on a handoff in this tab; false when the
     * tab is not handing off. */
    finish(tabId) {
      const tab = tabs.get(tabId);
      if (!tab || !handingOff(tab.status)) return false;
      handBack(tab);
      tab.status = { ...tab.status, done: true };
      draw(tabId, tab);
      return true;
    },

    /** The person used the tab: okyra is paused there until they are idle
     * for `idleMs`. Input during a handoff changes nothing, as the handoff
     * already waits for them. */
    takeOver(tabId) {
      const tab = entry(tabId);
      if (handingOff(tab.status)) return false;
      tab.human = now();
      // A running timer finds the later input when it fires and waits on.
      if (tab.humanTimer === null) watchIdle(tabId, tab);
      draw(tabId, tab);
      return true;
    },

    /** Give back, from the overlay or the toolbar button; false when the
     * person did not have the tab. */
    giveBack(tabId) {
      const tab = tabs.get(tabId);
      if (!tab || !handBack(tab)) return false;
      draw(tabId, tab);
      return true;
    },

    /** Okyra.control's answer: who has the tab, and for a person, how long
     * they have been idle and when it comes back at the latest. */
    control(tabId) {
      const human = tabs.get(tabId)?.human ?? null;
      if (human === null) return { control: "agent" };
      const idle = now() - human;
      return { control: "human", idle_ms: idle, back_in_ms: Math.max(0, idleMs - idle) };
    },

    /** The idle time from the options page, in ms. */
    setIdle(ms) {
      if (Number.isFinite(ms) && ms > 0) idleMs = ms;
    },

    /** True once the person clicked Done on this tab's handoff. */
    handedBack(tabId) {
      return tabs.get(tabId)?.status.done === true;
    },
  };
}
