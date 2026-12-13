// The okyra relay core: runs the CDP the okyra daemon sends through
// chrome.debugger and the tab APIs, so the browser needs no remote
// debugging port. No chrome.* globals here: background.js passes them in,
// and extension/test/relay.test.mjs runs this file in Node against fakes.
//
// The daemon side is crates/okyra-cdp/src/relay.rs. Keep the handshake
// (proof, PROTOCOL_VERSION) the same on both sides.

export const DEFAULT_GROUP = "Okyra";
export const DEFAULT_PORT = 47823;
export const PROTOCOL_VERSION = 1;
const DEBUGGER_VERSION = "1.3";
const COLORS = ["grey", "blue", "red", "yellow", "green", "pink", "purple", "cyan", "orange"];

/** One tab group color per title, the same every time. "Okyra" stays cyan. */
export function groupColor(title) {
  if (title === DEFAULT_GROUP) return "cyan";
  let hash = 0x811c9dc5;
  for (let i = 0; i < title.length; i++) {
    hash ^= title.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return COLORS[(hash >>> 0) % COLORS.length];
}

/** The group to file a tab in: one okyra made (its id is in `ours`) with
 * this title. The person's own group of the same title is never used. */
export function ownGroup(groups, title, ours) {
  return groups.find((g) => g.title === title && ours.has(g.id));
}

/** CDP's TargetInfo for one of chrome.debugger.getTargets(). */
export function toTargetInfo(target) {
  return {
    targetId: target.id,
    type: target.type,
    title: target.title,
    url: target.url,
    attached: target.attached,
    canAccessOpener: false,
  };
}

/** A CDP error for a failed call. Chrome puts CDP's own error, as JSON, in the message. */
export function cdpError(error) {
  if (Number.isInteger(error?.code) && typeof error.message === "string") {
    return { code: error.code, message: error.message };
  }
  const message = String(error?.message ?? error);
  try {
    const parsed = JSON.parse(message);
    if (Number.isInteger(parsed?.code)) return { code: parsed.code, message: String(parsed.message) };
  } catch {
    // Not JSON: a plain message such as "Debugger is not attached".
  }
  return { code: -32000, message };
}

/** "Brave/141.0.0.0" from navigator.userAgentData.brands and the user agent. */
export function productName(brands, userAgent) {
  const version = /Chrome\/([\d.]+)/.exec(userAgent)?.[1] ?? "";
  const brand = brands.find((b) => !/Chromium|Not.?A.?Brand/i.test(b.brand))?.brand ?? "Chrome";
  return `${brand}/${version}`;
}

const encoder = new TextEncoder();

function hex(bytes) {
  return [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
}

function unhex(text) {
  if (typeof text !== "string" || text.length % 2 || /[^0-9a-f]/i.test(text)) return null;
  return new Uint8Array(text.match(/../g)?.map((pair) => parseInt(pair, 16)) ?? []);
}

export function randomHex(bytes) {
  return hex(crypto.getRandomValues(new Uint8Array(bytes)));
}

function hmacKey(token, use) {
  return crypto.subtle.importKey("raw", encoder.encode(token), { name: "HMAC", hash: "SHA-256" }, false, [use]);
}

function proofText(role, extensionNonce, daemonNonce) {
  return encoder.encode(`${role}\n${extensionNonce}\n${daemonNonce}`);
}

/** What one side sends to show it knows the token: HMAC-SHA256 of "role\nE\nD", in hex. */
export async function proof(token, role, extensionNonce, daemonNonce) {
  const mac = await crypto.subtle.sign("HMAC", await hmacKey(token, "sign"), proofText(role, extensionNonce, daemonNonce));
  return hex(new Uint8Array(mac));
}

/** Checks the other side's proof, in constant time. */
export async function proofMatches(token, role, extensionNonce, daemonNonce, given) {
  const bytes = unhex(given);
  if (!bytes) return false;
  return crypto.subtle.verify("HMAC", await hmacKey(token, "verify"), bytes, proofText(role, extensionNonce, daemonNonce));
}

/** Close codes from crates/okyra-cdp/src/relay.rs, as the person should read them. */
const REFUSALS = {
  4000: "okyra did not understand this extension; reload it from your okyra version",
  4001: "okyra refused the token; paste the one `okyra extension-token` prints",
  4002: "another browser profile is connected to okyra; it drives one profile at a time",
  4003: "this extension is older than okyra; reload it from your okyra version",
};
const STRANGER = "the okyra on this port has another token; paste the one `okyra extension-token` prints";

/** Why a socket closed before the handshake ended, or null when nobody
 * answered (okyra is not running). */
export function refusal(code, stage) {
  return REFUSALS[code] ?? (stage === "stranger" ? STRANGER : null);
}

/**
 * The extension's half of the handshake. Send `hello`, then pass each
 * message from the daemon to `step` until `stage` is "live". `step` gives
 * `reply` to send once the daemon `instance` is adopted, or `close` when
 * the daemon does not know the token: it must not drive this browser.
 * Stages: hello, proof, live, or stranger.
 */
export function handshake(token, nonce = randomHex(32)) {
  let stage = "hello";
  return {
    get stage() {
      return stage;
    },
    hello: { okyra: "hello", version: PROTOCOL_VERSION, nonce },
    async step(message) {
      if (stage === "hello" && message?.okyra === "challenge") {
        stage = "proof";
        if (!(await proofMatches(token, "okyra-daemon", nonce, message.nonce, message.proof))) {
          stage = "stranger";
          return { close: true };
        }
        const mine = await proof(token, "okyra-extension", nonce, message.nonce);
        return { instance: message.instance, reply: { okyra: "proof", proof: mine } };
      }
      if (stage === "proof" && message?.okyra === "ready") stage = "live";
      return {};
    },
  };
}

/** The last part of a path or URL path. */
export function baseName(path = "") {
  const last = String(path).split(/[\\/]/).pop() || "";
  try {
    return decodeURIComponent(last);
  } catch {
    return last;
  }
}

function failure(code, message) {
  return Object.assign(new Error(message), { code });
}

const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Why the relay refuses input to a tab the person controls. The daemon
 * reads the leading code (crates/okyra-engine/src/page/control.rs). */
export const HUMAN_IN_CONTROL =
  "human_in_control: the person is using this tab, so okyra is paused there; wait, then try again";

/** The commands `okyra viewport` sends; a tab that got one is emulated. */
const EMULATION = new Set([
  "Emulation.setDeviceMetricsOverride",
  "Emulation.setTouchEmulationEnabled",
  "Emulation.setEmulatedMedia",
  "Emulation.setUserAgentOverride",
]);

/** What puts an emulated tab back to the person's own screen. */
export const EMULATION_RESET = [
  ["Emulation.clearDeviceMetricsOverride", {}],
  ["Emulation.setTouchEmulationEnabled", { enabled: false }],
  ["Emulation.setEmulatedMedia", { features: [] }],
  ["Emulation.setUserAgentOverride", { userAgent: "" }],
];

/**
 * Relays one daemon's CDP.
 *
 * - debuggerApi: chrome.debugger (attach, detach, sendCommand, getTargets).
 * - tabs: openTab({ url, group }) gives a tab id, closeTab(id),
 *   groupTab(id, title), version() gives Browser.getVersion's result.
 * - send(message) writes one message to the daemon.
 * - save(state) keeps the state across service worker restarts.
 * - status: createStatus() from status.js, for Okyra.status and to clear
 *   the overlay of a tab okyra lets go of. Optional.
 * - downloads: chrome.downloads (search), to report downloads as CDP's
 *   Browser.download* events. Optional; without it `download` says so.
 * - inputs: createInputLog() from control.js, to tell okyra's input from
 *   the person's (onInput). Optional; without it the person is never seen.
 *   relay.js imports nothing, so its tests load it alone.
 *
 * Browser level commands are emulated; anything with a sessionId goes to
 * chrome.debugger.sendCommand. It lists, attaches to, moves and closes only
 * the tabs okyra opened, never the person's own.
 */
export function createRelay({ debuggerApi, tabs, send, save = () => {}, status = null, downloads = null, inputs = null }) {
  /** Our session id: { targetId, tabId, debuggee }. */
  let sessions = new Map();
  /** Chrome's id for a child session (a frame or worker attached under a
   * page): our session id it hangs off. */
  let children = new Map();
  /** Tabs okyra opened. Only these move between groups. */
  let owned = new Set();
  /** The daemon these sessions belong to. */
  let instance = null;
  /** Set by Browser.setDownloadBehavior: the daemon waits for a download. */
  let watchingDownloads = false;
  /** Targets with a size, phone or dark mode from `okyra viewport`. The
   * emulation is only for okyra's run: it is undone when okyra lets go. */
  let emulated = new Set();

  const snapshot = () => ({
    instance,
    sessions: [...sessions],
    children: [...children],
    owned: [...owned],
    emulated: [...emulated],
  });
  const changed = () => save(snapshot());

  function matches(record, source) {
    return (
      (source.targetId !== undefined && source.targetId === record.targetId) ||
      (source.tabId !== undefined && source.tabId === record.tabId)
    );
  }

  const sessionsOf = (source) => [...sessions].filter(([, record]) => matches(record, source)).map(([id]) => id);

  function forgetSession(sessionId) {
    sessions.delete(sessionId);
    for (const [child, root] of children) if (root === sessionId) children.delete(child);
  }

  /** The tab of one of our sessions or of a child session under one. */
  function tabOfSession(sessionId) {
    return (sessions.get(sessionId) ?? sessions.get(children.get(sessionId)))?.tabId;
  }

  function route(sessionId) {
    const own = sessions.get(sessionId);
    if (own) return { ...own.debuggee };
    const root = sessions.get(children.get(sessionId));
    return root ? { ...root.debuggee, sessionId } : null;
  }

  async function findTarget(targetId) {
    const target = (await debuggerApi.getTargets()).find((t) => t.id === targetId);
    if (!target) throw failure(-32602, `No target with given id found: ${targetId}`);
    return target;
  }

  async function tabIdOf(targetId) {
    const known = [...sessions.values()].find((s) => s.targetId === targetId)?.tabId;
    if (known !== undefined && known !== null) return known;
    const { tabId } = await findTarget(targetId);
    if (tabId === undefined) throw failure(-32602, `Target ${targetId} is not a tab`);
    return tabId;
  }

  /** The tab of a target okyra opened; any other tab is refused. */
  async function ownTab(targetId) {
    const tabId = await tabIdOf(targetId);
    if (!owned.has(tabId)) throw failure(-32000, `okyra only drives tabs it opened, and ${targetId} is not one`);
    return tabId;
  }

  async function createTarget({ url = "about:blank", group }) {
    const tabId = await tabs.openTab({ url, group: group || DEFAULT_GROUP });
    owned.add(tabId);
    changed();
    // A tab shows up as a debugger target right away, but give it a moment.
    for (let tries = 0; tries < 40; tries++) {
      const target = (await debuggerApi.getTargets()).find((t) => t.tabId === tabId);
      if (target) return { targetId: target.id };
      await delay(50);
    }
    await tabs.closeTab(tabId).catch(() => {});
    throw failure(-32000, `tab ${tabId} did not show up as a debugger target`);
  }

  async function attach(targetId) {
    if (typeof targetId !== "string") throw failure(-32602, "targetId is required");
    let record = [...sessions.values()].find((s) => s.targetId === targetId);
    if (!record) {
      const tabId = await ownTab(targetId);
      const debuggee = { targetId };
      await debuggerApi.attach(debuggee, DEBUGGER_VERSION);
      record = { targetId, tabId, debuggee };
    }
    const sessionId = `okyra-${crypto.randomUUID()}`;
    sessions.set(sessionId, { ...record });
    changed();
    return { sessionId };
  }

  /** Undoes `okyra viewport` before a tab is let go. Chrome drops the
   * emulation with the debugger too; this makes sure, whatever it does. */
  async function release(targetId, debuggee) {
    if (emulated.delete(targetId)) {
      changed();
      for (const [method, params] of EMULATION_RESET) {
        await debuggerApi.sendCommand(debuggee, method, params).catch(() => {});
      }
    }
    await debuggerApi.detach(debuggee).catch(() => {});
  }

  async function detach(sessionId) {
    const record = sessions.get(sessionId);
    if (!record) throw failure(-32602, `No session with given id: ${sessionId}`);
    forgetSession(sessionId);
    changed();
    // Another session of ours may still use the same target.
    if (![...sessions.values()].some((s) => s.targetId === record.targetId)) {
      status?.release(record.tabId);
      await release(record.targetId, record.debuggee);
    }
    return {};
  }

  async function group(targetId, title) {
    // A closed tab has nothing to move; the next call on its page says so.
    if ((await tabIdOf(targetId).catch(() => null)) === null) return {};
    await tabs.groupTab(await ownTab(targetId), title || DEFAULT_GROUP);
    return {};
  }

  /** Shows what okyra does in one of its tabs; any other tab is left alone. */
  async function showStatus({ targetId, ...params }) {
    const tabId = await tabIdOf(targetId).catch(() => null);
    if (!status || !owned.has(tabId)) return {};
    if (!status.set(tabId, params)) throw failure(-32602, "state must be working, waiting or idle");
    if (typeof params.active === "boolean") inputs?.acting(tabId, params.active);
    return {};
  }

  /** Who has one of okyra's tabs: okyra ("agent"), or the person ("human"). */
  async function control({ targetId }) {
    const tabId = await tabIdOf(targetId).catch(() => null);
    return status && owned.has(tabId) ? status.control(tabId) : { control: "agent" };
  }

  /** Whether the person clicked Done on the handoff in one of its tabs. */
  async function handedBack({ targetId }) {
    const tabId = await tabIdOf(targetId).catch(() => null);
    return { done: Boolean(status && owned.has(tabId) && status.handedBack(tabId)) };
  }

  async function browserCommand(method, params) {
    switch (method) {
      case "Browser.getVersion":
        return tabs.version();
      case "Target.getTargets":
        return { targetInfos: (await debuggerApi.getTargets()).filter((t) => owned.has(t.tabId)).map(toTargetInfo) };
      case "Target.createTarget":
        return createTarget(params);
      case "Target.attachToTarget":
        return attach(params.targetId);
      case "Target.detachFromTarget":
        return detach(params.sessionId);
      case "Target.closeTarget":
        await tabs.closeTab(await ownTab(params.targetId));
        return { success: true };
      case "Okyra.groupTarget":
        return group(params.targetId, params.group);
      case "Okyra.status":
        return showStatus(params);
      case "Okyra.handoffDone":
        return handedBack(params);
      case "Okyra.control":
        return control(params);
      case "Browser.setDownloadBehavior":
        // The person's own download settings stay; okyra only listens.
        if (!downloads) throw failure(-32601, "this okyra extension reports no downloads; reload it on brave://extensions to get 0.5.0");
        watchingDownloads = true;
        return {};
      default:
        throw failure(-32601, `${method} is not available through the okyra extension`);
    }
  }

  async function sessionCommand(sessionId, method, params) {
    const gone = () => failure(-32001, `Session with given id not found: ${sessionId}`);
    const debuggee = route(sessionId);
    if (!debuggee) throw gone();
    const tabId = tabOfSession(sessionId);
    // A last guard: the daemon waits before it acts, but the person may
    // have taken the tab since.
    if (inputs?.isInputMethod(method) && status?.control(tabId).control === "human") {
      throw failure(-32000, HUMAN_IN_CONTROL);
    }
    const run = () => debuggerApi.sendCommand(debuggee, method, params);
    try {
      const result = await (inputs ? inputs.track(tabId, method, run) : run());
      const targetId = sessions.get(sessionId)?.targetId;
      if (EMULATION.has(method) && targetId && !emulated.has(targetId)) {
        emulated.add(targetId);
        changed();
      }
      return result;
    } catch (error) {
      // Chrome let go of the tab and the onDetach never came, as when the
      // worker was stopped then. okyra opens a new tab on -32001.
      if (sessions.has(sessionId) && /not attached/i.test(String(error?.message ?? error))) {
        forgetSession(sessionId);
        changed();
        throw gone();
      }
      throw error;
    }
  }

  /** Lets go of every tab, which also hides the debugging bar. */
  async function detachAll() {
    const debuggees = new Map([...sessions.values()].map((s) => [s.targetId, s.debuggee]));
    for (const tabId of new Set([...sessions.values()].map((s) => s.tabId))) status?.release(tabId);
    sessions.clear();
    children.clear();
    changed();
    await Promise.all([...debuggees].map(([targetId, debuggee]) => release(targetId, debuggee)));
  }

  function trackChildren(root, method, params) {
    if (method === "Target.attachedToTarget" && params.sessionId) {
      children.set(params.sessionId, root);
      changed();
    } else if (method === "Target.detachedFromTarget" && children.delete(params.sessionId)) {
      changed();
    }
  }

  return {
    /** Answers one command from the daemon. */
    async handle(message) {
      const { id, method, params = {}, sessionId } = message;
      if (typeof id !== "number" || typeof method !== "string") return;
      try {
        const result =
          sessionId == null ? await browserCommand(method, params) : await sessionCommand(sessionId, method, params);
        send({ id, result: result ?? {} });
      } catch (error) {
        send({ id, error: cdpError(error) });
      }
    },

    /** chrome.debugger.onEvent: the same event, under our session id. */
    onEvent(source, method, params = {}) {
      if (source.sessionId) {
        const root = children.get(source.sessionId);
        if (root === undefined) return;
        trackChildren(root, method, params);
        send({ method, params, sessionId: source.sessionId });
        return;
      }
      for (const sessionId of sessionsOf(source)) {
        trackChildren(sessionId, method, params);
        send({ method, params, sessionId });
      }
    },

    /** chrome.debugger.onDetach: the tab closed, or the person pressed Cancel on the bar. */
    onDetach(source, reason) {
      for (const sessionId of sessionsOf(source)) {
        const { targetId, tabId } = sessions.get(sessionId);
        status?.release(tabId);
        // Chrome let go, and dropped the emulation with it.
        emulated.delete(targetId);
        forgetSession(sessionId);
        send({ method: "Target.detachedFromTarget", params: { sessionId, targetId, reason } });
      }
      changed();
    },

    /** chrome.downloads.onCreated, as CDP's Browser.downloadWillBegin. The
     * download API names no tab, so the event carries no frameId. */
    onDownloadCreated(item) {
      if (!watchingDownloads) return;
      const url = item.finalUrl || item.url || "";
      const named = baseName(item.filename) || (URL.canParse(url) ? baseName(new URL(url).pathname) : "");
      send({ method: "Browser.downloadWillBegin", params: { guid: String(item.id), url, suggestedFilename: named } });
    },

    /** chrome.downloads.onChanged, as Browser.downloadProgress once it ends. */
    async onDownloadChanged(delta) {
      const state = delta.state?.current;
      if (!watchingDownloads || (state !== "complete" && state !== "interrupted")) return;
      const guid = String(delta.id);
      if (state === "interrupted") {
        send({ method: "Browser.downloadProgress", params: { guid, state: "canceled" } });
        return;
      }
      const [item] = await downloads.search({ id: delta.id });
      const params = { guid, state: "completed", filePath: item?.filename ?? "" };
      send({ method: "Browser.downloadProgress", params });
    },

    detachAll,

    /** On every handshake: sessions belong to the daemon that made them,
     * so another daemon's are let go. */
    async adopt(daemon) {
      if (daemon === instance) return;
      await detachAll();
      instance = daemon;
      changed();
    },

    forgetTab(tabId) {
      inputs?.forget(tabId);
      if (owned.delete(tabId)) changed();
    },

    /** Trusted input of `type` in a tab (control.js's watchInput). Input
     * okyra did not send means the person took the tab over; true then. */
    onInput(tabId, type) {
      if (!status || !inputs || !owned.has(tabId) || inputs.isAgent(tabId, type)) return false;
      return status.takeOver(tabId);
    },

    /** Tabs okyra opened and has not seen close. */
    ownedTabs() {
      return [...owned];
    },

    ownsTab(tabId) {
      return owned.has(tabId);
    },

    snapshot,

    restore(saved) {
      if (!saved) return;
      instance = saved.instance ?? null;
      sessions = new Map(saved.sessions ?? []);
      children = new Map(saved.children ?? []);
      owned = new Set(saved.owned ?? []);
      emulated = new Set(saved.emulated ?? []);
    },
  };
}
