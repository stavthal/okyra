// Who controls each of okyra's tabs: okyra, or the person. In the person's
// own browser they may take a tab over at any time; okyra must then wait,
// not fight them for the mouse.
//
// watchInput runs in each tab okyra opened and reports trusted input
// (pointerdown, keydown, wheel, input) to background.js. Input okyra sends
// through CDP is trusted too, so the relay keeps an InputLog of when it
// sends some: input inside one of those windows is okyra's, any other is
// the person's. No chrome.* globals here but the runtime message in
// watchInput: extension/test/control.test.mjs runs this file in Node.

/** Trusted events that say a person is using the tab. A pointer that only
 * moves over it does not count. */
export const INPUT_EVENTS = ["pointerdown", "keydown", "wheel", "input"];

/** CDP methods that make the page see trusted input. */
export function isInputMethod(method) {
  return method.startsWith("Input.") || method === "DOM.setFileInputFiles";
}

/** Input this long after okyra's own ends is still okyra's: the page's
 * message about it may come after the CDP reply. */
export const AGENT_GRACE_MS = 500;

/**
 * When okyra sends input to each tab. Two kinds of window:
 * - "input": a CDP input command (isInputMethod) is running;
 * - "action": an action that changes the page is running (Okyra.status
 *   active true to false). Its scripts may fire trusted `input` events
 *   (execCommand, as a paste into a rich editor does), but never a trusted
 *   pointerdown, keydown or wheel.
 */
export function createInputLog({ now = Date.now } = {}) {
  /** tabId: { input: { busy, until }, action: { busy, until } } */
  const tabs = new Map();

  function windowOf(tabId, kind) {
    let tab = tabs.get(tabId);
    if (!tab) {
      tab = { input: { busy: 0, until: 0 }, action: { busy: 0, until: 0 } };
      tabs.set(tabId, tab);
    }
    return tab[kind];
  }

  const open = (w) => w.busy > 0 || now() <= w.until;

  function begin(tabId, kind) {
    windowOf(tabId, kind).busy++;
  }

  function end(tabId, kind) {
    const w = windowOf(tabId, kind);
    w.busy = Math.max(0, w.busy - 1);
    w.until = now() + AGENT_GRACE_MS;
  }

  return {
    begin,

    end,

    /** An action starts (true) or ends (false), from Okyra.status. An end
     * with no start (a worker that restarted mid action) only adds grace. */
    acting(tabId, active) {
      if (active) windowOf(tabId, "action").busy = 1;
      else end(tabId, "action");
    },

    /** True when an event of `type` seen now in the tab is okyra's own. */
    isAgent(tabId, type) {
      const tab = tabs.get(tabId);
      if (!tab) return false;
      return open(tab.input) || (type === "input" && open(tab.action));
    },

    /** Runs `send`, a CDP command to the tab, inside an input window
     * when `method` makes input. */
    async track(tabId, method, send) {
      if (!isInputMethod(method)) return send();
      begin(tabId, "input");
      try {
        return await send();
      } finally {
        end(tabId, "input");
      }
    },

    isInputMethod,

    forget(tabId) {
      tabs.delete(tabId);
    },
  };
}

/**
 * Runs in the tab, every frame, in the extension's isolated world (like
 * overlay.js), and sends { okyra: "input", type } for trusted input. At
 * most one message each 250 ms, so typing costs little. Clicks on okyra's
 * own overlay (its Done and Give back buttons) are not the page's input.
 * It must stay self contained: chrome.scripting sends its source alone.
 */
export function watchInput() {
  const KEY = "__okyraInputWatch";
  if (globalThis[KEY]) return;
  globalThis[KEY] = true;
  let last = -Infinity;
  const seen = (event) => {
    if (!event.isTrusted || event.target?.localName === "okyra-status") return;
    const at = performance.now();
    if (at - last < 250) return;
    last = at;
    Promise.resolve(globalThis.chrome?.runtime?.sendMessage?.({ okyra: "input", type: event.type })).catch(() => {});
  };
  for (const type of ["pointerdown", "keydown", "wheel", "input"]) {
    addEventListener(type, seen, { capture: true, passive: true });
  }
}
