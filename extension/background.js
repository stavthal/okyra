// okyra's extension. Load it in the one browser profile okyra should use.
// It does two jobs.
//
// Tab groups. okyra's tabs open in this profile and go into a tab group:
// the one a call names (okyra --group, OKYRA_GROUP, a plan's "group"),
// else "Okyra". CDP has no tab group commands, so this worker files them.
//
// The relay (OKYRA_CONNECT=extension). This worker connects to the okyra
// daemon on 127.0.0.1 and runs its CDP through chrome.debugger (relay.js),
// so the browser needs no remote debugging port and shows no Allow prompt.
// It shows its "started debugging this browser" bar instead.
//
// With OKYRA_CONNECT=brave okyra uses the debugging port and asks this
// worker to open each tab; the tab's first URL starts with OKYRA_TAB_MARK
// (crates/okyra-engine/src/page.rs) and it joins "Okyra".
//
// The status overlay (extension mode). In each tab okyra drives, it shows
// whether okyra is working, waiting for the person, or idle (status.js
// keeps the state, overlay.js draws it). On a handoff the person ends the
// wait with Done in the overlay or on the toolbar button.
//
// Taking over (extension mode). In okyra's tabs a small watcher
// (control.js) reports the person's clicks, keys, scrolls and typing. Input
// okyra did not send pauses okyra there: the border turns green, and the
// daemon waits before its next action. The person gives the tab back by
// being idle (8 s, or what the options say), Give back, or a handoff's Done.

import {
  DEFAULT_GROUP,
  DEFAULT_PORT,
  createRelay,
  groupColor,
  handshake,
  ownGroup,
  productName,
  refusal,
} from "./relay.js";
import { createInputLog, watchInput } from "./control.js";
import { renderOverlay } from "./overlay.js";
import { createStatus } from "./status.js";

const MARK = "about:blank#okyra";
const KEEPALIVE_MS = 15_000;
const RETRY_FIRST_MS = 500;
const RETRY_MAX_MS = 2_000;
/** After a refusal (wrong token, another profile connected), try again slowly. */
const REFUSED_RETRY_MS = 30_000;

// ---- Tab groups

// One filing at a time, so tabs opened together share one new group.
let queue = Promise.resolve();
const seen = new Set();
/** Ids of the tab groups okyra made; it never files into the person's own. */
let groupIds = new Set();

function saveGroups() {
  chrome.storage.session.set({ groups: [...groupIds] }).catch((error) => console.warn("okyra:", error));
}

function isMarked(tab) {
  return [tab.url, tab.pendingUrl].some((url) => url?.startsWith(MARK));
}

async function fileTab(tabId, title) {
  await restored;
  const tab = await chrome.tabs.get(tabId);
  const group = ownGroup(await chrome.tabGroups.query({ windowId: tab.windowId }), title, groupIds);
  if (group) {
    await chrome.tabs.group({ groupId: group.id, tabIds: tabId });
    return;
  }
  const groupId = await chrome.tabs.group({ tabIds: tabId, createProperties: { windowId: tab.windowId } });
  groupIds.add(groupId);
  saveGroups();
  // A named group stays open so the task's tabs show; "Okyra" folds away.
  await chrome.tabGroups.update(groupId, { title, color: groupColor(title), collapsed: title === DEFAULT_GROUP });
}

// Grouping fails while the person drags a tab; try again shortly.
async function fileWithRetry(tabId, title) {
  for (let attempt = 0; ; attempt++) {
    try {
      return await fileTab(tabId, title);
    } catch (error) {
      if (attempt >= 9 || !String(error).includes("cannot be edited")) throw error;
      await new Promise((resolve) => setTimeout(resolve, 300));
    }
  }
}

/** Files the tab in the group titled `title`, after any filing before it. */
function fileQueued(tabId, title) {
  const filed = queue.then(() => fileWithRetry(tabId, title));
  queue = filed.catch(() => {});
  return filed;
}

function consider(tab) {
  if (!isMarked(tab) || seen.has(tab.id)) return;
  seen.add(tab.id);
  fileQueued(tab.id, DEFAULT_GROUP).catch((error) => console.warn("okyra:", error));
}

chrome.tabs.onCreated.addListener(consider);
chrome.tabs.onUpdated.addListener((_id, _change, tab) => consider(tab));
chrome.tabGroups.onRemoved.addListener(async (group) => {
  await restored;
  if (groupIds.delete(group.id)) saveGroups();
});

// ---- Tabs the relay opens

/** A tab behind the person's current one, in the window they used last. */
async function openTab({ url, group }) {
  const window = await chrome.windows.getLastFocused({ windowTypes: ["normal"] }).catch(() => null);
  const tab = window
    ? await chrome.tabs.create({ windowId: window.id, url, active: false })
    : (await chrome.windows.create({ url, focused: false })).tabs[0];
  await fileQueued(tab.id, group).catch((error) => console.warn("okyra: could not group the tab:", error));
  return tab.id;
}

async function version() {
  const agent = navigator.userAgent;
  const brands = navigator.userAgentData?.brands ?? [];
  return { protocolVersion: "1.3", product: productName(brands, agent), revision: "", userAgent: agent, jsVersion: "" };
}

// ---- The status overlay

// chrome.scripting needs host access to the tab's site, and okyra may open
// any site with no click from the person (activeTab needs one), so the
// manifest asks for <all_urls>. It is used here only.
async function drawStatus(tabId, view) {
  // relay.js checks this too; never draw in a tab okyra did not open.
  await restored;
  if (!relay.ownsTab(tabId)) return;
  // The toolbar button says Done (or Back) too, also on a page the overlay
  // cannot reach.
  const giveBack = view.action === "give-back";
  const badge = view.button ? (giveBack ? "Back" : "Done") : "";
  const title = !view.button ? "okyra" : giveBack ? "okyra is paused: click to give the tab back" : "okyra: click when you are done";
  chrome.action.setBadgeText({ tabId, text: badge }).catch(() => {});
  chrome.action.setTitle({ tabId, title }).catch(() => {});
  await chrome.scripting.executeScript({ target: { tabId }, world: "ISOLATED", func: renderOverlay, args: [view] });
}

/** Plays the chime when it is on in the options. Only an offscreen
 * document can play sound for a service worker. */
async function playChime() {
  const { chime = false } = await chrome.storage.local.get("chime");
  if (!chime) return;
  if (!(await chrome.offscreen.hasDocument())) {
    await chrome.offscreen.createDocument({
      url: "offscreen.html",
      reasons: ["AUDIO_PLAYBACK"],
      justification: "A chime when okyra waits for you",
    });
  }
  await chrome.runtime.sendMessage({ okyra: "chime" });
}

const status = createStatus({ render: drawStatus, chime: playChime });
const inputs = createInputLog();

// How long the person stays idle before okyra takes a tab back.
const idleFrom = (seconds) => status.setIdle(Number(seconds) * 1000);
chrome.storage.local.get("takeoverIdle").then(({ takeoverIdle }) => idleFrom(takeoverIdle), () => {});
chrome.storage.onChanged.addListener((changes, area) => {
  if (area === "local" && changes.takeoverIdle) idleFrom(changes.takeoverIdle.newValue);
});

/** Puts the input watcher in every frame of one of okyra's tabs. It may
 * fail on a page the extension cannot script; then the person is not seen. */
async function watchTab(tabId) {
  await restored;
  if (!relay.ownsTab(tabId)) return;
  await chrome.scripting
    .executeScript({ target: { tabId, allFrames: true }, world: "ISOLATED", func: watchInput })
    .catch(() => {});
}

// Done on a handoff, Give back, and the person's input in okyra's tabs.
chrome.runtime.onMessage.addListener((message, sender) => {
  const tabId = sender.tab?.id;
  if (tabId === undefined) return;
  if (message?.okyra === "handoff-done") status.finish(tabId);
  else if (message?.okyra === "give-back") status.giveBack(tabId);
  else if (message?.okyra === "input") restored.then(() => relay.onInput(tabId, String(message.type)));
});
// The toolbar button: Done on a handoff, else Give back.
chrome.action.onClicked.addListener((tab) => status.finish(tab.id) || status.giveBack(tab.id));

// A new document has no overlay nor watcher; put them back.
chrome.tabs.onUpdated.addListener((tabId, change) => {
  if (change.status !== "complete") return;
  status.refresh(tabId);
  watchTab(tabId);
});

// ---- The relay

let socket = null;
let live = false;
let connecting = false;
let retryMs = RETRY_FIRST_MS;
let retryTimer = null;

const relay = createRelay({
  debuggerApi: chrome.debugger,
  tabs: { openTab, closeTab: (tabId) => chrome.tabs.remove(tabId), groupTab: fileQueued, version },
  send(message) {
    if (live) socket.send(JSON.stringify(message));
  },
  save(state) {
    chrome.storage.session.set({ relay: state }).catch((error) => console.warn("okyra:", error));
  },
  status,
  downloads: chrome.downloads ? { search: (query) => chrome.downloads.search(query) } : null,
  inputs,
});

// The worker may have stopped and started again with tabs still attached.
const restored = chrome.storage.session
  .get(["relay", "groups"])
  .then(({ relay: saved, groups = [] }) => {
    relay.restore(saved);
    groupIds = new Set(groups);
    // A worker that stopped lost its idle timers; clear what it drew.
    for (const tabId of relay.ownedTabs()) {
      status.release(tabId);
      watchTab(tabId);
    }
  })
  .catch((error) => console.warn("okyra:", error));

function setStatus(state, detail = "") {
  chrome.storage.session.set({ status: { state, detail, at: Date.now() } }).catch(() => {});
}

async function settings() {
  const { token = "", port = DEFAULT_PORT } = await chrome.storage.local.get(["token", "port"]);
  const valid = Number.isInteger(port) && port > 0 && port < 65536;
  return { token: token.trim(), port: valid ? port : DEFAULT_PORT };
}

function retry(ms) {
  clearTimeout(retryTimer);
  retryTimer = setTimeout(connect, ms);
}

async function connect() {
  clearTimeout(retryTimer);
  retryTimer = null;
  if (socket || connecting) return;
  connecting = true;
  try {
    await restored;
    const { token, port } = await settings();
    if (!token) {
      setStatus("no-token", "paste the token from `okyra extension-token` on this page");
      return;
    }
    // An extension API call keeps the worker alive while okyra is away, so
    // it connects within 2 s of okyra starting its relay.
    await chrome.runtime.getPlatformInfo();
    open(token, port);
  } finally {
    connecting = false;
  }
}

function open(token, port) {
  const ws = new WebSocket(`ws://127.0.0.1:${port}/okyra`);
  socket = ws;
  const shake = handshake(token);

  ws.onopen = () => ws.send(JSON.stringify(shake.hello));

  ws.onmessage = async ({ data }) => {
    let message;
    try {
      message = JSON.parse(data);
    } catch {
      return;
    }
    if (shake.stage === "live") {
      relay.handle(message);
      return;
    }
    // Whatever listens must know the token before it may drive the browser.
    const { reply, instance, close } = await shake.step(message);
    if (close) {
      ws.close();
    } else if (reply) {
      await relay.adopt(instance);
      ws.send(JSON.stringify(reply));
    } else if (shake.stage === "live") {
      live = true;
      retryMs = RETRY_FIRST_MS;
      setStatus("connected", `okyra on 127.0.0.1:${port}`);
    }
  };

  ws.onclose = async (event) => {
    if (socket !== ws) return;
    socket = null;
    live = false;
    if (shake.stage === "live") {
      // Keep the tabs attached: if the same okyra takes us back, its pages
      // carry on. If it is gone, the next try fails and lets them go.
      setStatus("reconnecting");
      retry(0);
      return;
    }
    // Never got in, so whoever owned our debugger sessions is gone.
    await relay.detachAll();
    const why = refusal(event.code, shake.stage);
    if (why) {
      setStatus("refused", why);
      retry(REFUSED_RETRY_MS);
      return;
    }
    setStatus("waiting", `okyra is not listening on 127.0.0.1:${port} yet`);
    retry(retryMs);
    retryMs = Math.min(retryMs * 2, RETRY_MAX_MS);
  };
}

chrome.debugger.onEvent.addListener(async (source, method, params) => {
  await restored;
  relay.onEvent(source, method, params);
});

chrome.downloads?.onCreated.addListener(async (item) => {
  await restored;
  relay.onDownloadCreated(item);
});

chrome.downloads?.onChanged.addListener(async (delta) => {
  await restored;
  relay.onDownloadChanged(delta);
});

chrome.debugger.onDetach.addListener(async (source, reason) => {
  await restored;
  relay.onDetach(source, reason);
});

chrome.tabs.onRemoved.addListener(async (tabId) => {
  seen.delete(tabId);
  status.forget(tabId);
  await restored;
  relay.forgetTab(tabId);
});

// A new token or port from the options page: connect again with it.
chrome.storage.onChanged.addListener((changes, area) => {
  if (area !== "local" || !("token" in changes || "port" in changes)) return;
  retryMs = RETRY_FIRST_MS;
  if (socket) socket.close();
  else connect();
});

// Messages keep a worker with an open socket alive (Chrome 116 and later),
// and tell the daemon this end still listens.
setInterval(() => {
  if (live) socket.send(JSON.stringify({ okyra: "ping" }));
}, KEEPALIVE_MS);

// okyra can only reach a running worker, and an idle one stops after 30 s.
// An alarm every 30 s wakes it, and it connects again.
chrome.alarms.create("okyra-keepalive", { periodInMinutes: 0.5 });
chrome.alarms.onAlarm.addListener(() => connect());
chrome.runtime.onStartup.addListener(() => connect());
connect();
