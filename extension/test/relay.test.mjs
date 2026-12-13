// Unit tests for extension/relay.js against a fake chrome.debugger and tab
// helpers. Run: node --test extension/test/ (cargo test runs it too, see
// crates/okyra/tests/extension_js.rs).

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";

// relay.js is an ES module with no package.json to say so; a data: URL
// loads it as one on every Node version.
const source = await readFile(new URL("../relay.js", import.meta.url), "utf8");
const {
  DEFAULT_GROUP,
  EMULATION_RESET,
  baseName,
  cdpError,
  createRelay,
  groupColor,
  handshake,
  ownGroup,
  productName,
  proof,
  proofMatches,
  refusal,
  toTargetInfo,
} =
  await import(`data:text/javascript;base64,${Buffer.from(source).toString("base64")}`);

function fakeBrowser({ downloads = null } = {}) {
  const calls = [];
  const sent = [];
  let saved = null;
  let nextTab = 20;
  const targets = [{ id: "T11", tabId: 11, type: "page", title: "Mine", url: "https://example.com/", attached: false }];
  const debuggerApi = {
    async attach(debuggee, version) {
      calls.push(["attach", debuggee, version]);
    },
    async detach(debuggee) {
      calls.push(["detach", debuggee]);
    },
    async sendCommand(session, method, params) {
      calls.push(["send", session, method, params]);
      if (method === "Nope.nope") throw new Error(JSON.stringify({ code: -32601, message: "'Nope.nope' wasn't found" }));
      if (session.targetId === "T404") throw new Error("Debugger is not attached to the target with id: T404.");
      return method === "Page.enable" ? undefined : { echoed: method };
    },
    async getTargets() {
      return targets;
    },
  };
  const tabs = {
    async openTab({ url, group }) {
      const tabId = nextTab++;
      targets.push({ id: `T${tabId}`, tabId, type: "page", title: "", url, attached: false });
      calls.push(["open", url, group]);
      return tabId;
    },
    async closeTab(tabId) {
      calls.push(["close", tabId]);
    },
    async groupTab(tabId, title) {
      calls.push(["group", tabId, title]);
    },
    async version() {
      return { product: "Fake/1" };
    },
  };
  const relay = createRelay({ debuggerApi, tabs, send: (m) => sent.push(m), save: (s) => (saved = s), downloads });
  const call = async (message) => {
    sent.length = 0;
    await relay.handle(message);
    return sent[0];
  };
  return { relay, calls, sent, call, targets, saved: () => saved };
}

test("each group title gets one color, and Okyra stays cyan", () => {
  assert.equal(groupColor(DEFAULT_GROUP), "cyan");
  assert.equal(groupColor("Akova accounts"), groupColor("Akova accounts"));
  const colors = new Set(["grey", "blue", "red", "yellow", "green", "pink", "purple", "cyan", "orange"]);
  const used = new Set(["Akova accounts", "Invoices", "Job hunt", "Research", "a", "b"].map(groupColor));
  for (const color of used) assert.ok(colors.has(color), color);
  assert.ok(used.size > 1, "titles spread over colors");
});

test("tabs join only a group okyra made, never the person's own of the same title", () => {
  const groups = [
    { id: 1, title: "Invoices" },
    { id: 2, title: "Invoices" },
    { id: 3, title: "Okyra" },
  ];
  assert.equal(ownGroup(groups, "Invoices", new Set([2])).id, 2);
  assert.equal(ownGroup(groups, "Okyra", new Set([2])), undefined, "a person's Okyra group is theirs");
  assert.equal(ownGroup(groups, "Invoices", new Set()), undefined);
});

test("targets, errors and the product name map to CDP", () => {
  assert.deepEqual(toTargetInfo({ id: "T1", tabId: 3, type: "page", title: "t", url: "u", attached: true }), {
    targetId: "T1",
    type: "page",
    title: "t",
    url: "u",
    attached: true,
    canAccessOpener: false,
  });
  assert.deepEqual(cdpError(new Error('{"code":-32000,"message":"Cannot navigate"}')), {
    code: -32000,
    message: "Cannot navigate",
  });
  assert.deepEqual(cdpError(new Error("Debugger is not attached")), {
    code: -32000,
    message: "Debugger is not attached",
  });
  const brave = [{ brand: "Brave", version: "141" }, { brand: "Not?A_Brand", version: "8" }, { brand: "Chromium", version: "141" }];
  assert.equal(productName(brave, "Mozilla/5.0 Chrome/141.0.0.0 Safari/537.36"), "Brave/141.0.0.0");
  assert.equal(productName([], "Mozilla/5.0 Chrome/141.0.0.0"), "Chrome/141.0.0.0");
});

test("proofs match the daemon's (crates/okyra-cdp/src/relay.rs)", async () => {
  const [token, e, d] = ["okyra-test-token", "a".repeat(64), "b".repeat(64)];
  const daemon = "822d380c9eb3a22caafa0ee67b04d3525a56d7885429167a917032a5fdb1395b";
  assert.equal(await proof(token, "okyra-daemon", e, d), daemon);
  assert.equal(
    await proof(token, "okyra-extension", e, d),
    "07380a4c3d26ec02820c5e335ef6bc4f8c9ca72f3e1937bbb4b03f16b8ea95e7",
  );
  assert.equal(await proofMatches(token, "okyra-daemon", e, d, daemon), true);
  assert.equal(await proofMatches("other", "okyra-daemon", e, d, daemon), false);
  assert.equal(await proofMatches(token, "okyra-daemon", e, d, "not hex"), false);
  assert.equal(await proofMatches(token, "okyra-daemon", e, d, undefined), false);
});

test("the handshake goes hello, proof, live", async () => {
  const [token, e, d] = ["okyra-test-token", "a".repeat(64), "b".repeat(64)];
  const shake = handshake(token, e);
  assert.deepEqual(shake.hello, { okyra: "hello", version: 1, nonce: e });
  assert.deepEqual(await shake.step({ okyra: "ready" }), {}, "ready before the challenge means nothing");
  assert.equal(shake.stage, "hello");

  const challenge = { okyra: "challenge", nonce: d, proof: await proof(token, "okyra-daemon", e, d), instance: "I1" };
  assert.deepEqual(await shake.step(challenge), {
    instance: "I1",
    reply: { okyra: "proof", proof: "07380a4c3d26ec02820c5e335ef6bc4f8c9ca72f3e1937bbb4b03f16b8ea95e7" },
  });
  assert.equal(shake.stage, "proof");
  assert.deepEqual(await shake.step(challenge), {}, "a second challenge is ignored");
  await shake.step({ okyra: "ready" });
  assert.equal(shake.stage, "live");
});

test("a daemon without the token is a stranger, and refusals read plainly", async () => {
  const shake = handshake("mine", "a".repeat(64));
  const theirs = await proof("theirs", "okyra-daemon", "a".repeat(64), "b".repeat(64));
  assert.deepEqual(await shake.step({ okyra: "challenge", nonce: "b".repeat(64), proof: theirs, instance: "I" }), {
    close: true,
  });
  assert.equal(shake.stage, "stranger");
  assert.match(refusal(1005, "stranger"), /another token/);
  assert.match(refusal(4001, "proof"), /refused the token/);
  assert.match(refusal(4002, "proof"), /another browser profile/);
  assert.match(refusal(4003, "hello"), /older than okyra/);
  assert.match(refusal(4000, "hello"), /did not understand/);
  assert.equal(refusal(1006, "hello"), null, "nothing listening is no refusal");
});

/** Opens a tab through the relay (T20, tab 20) and attaches to it. */
async function openTab(call) {
  const { targetId } = (await call({ id: 100, method: "Target.createTarget", params: {} })).result;
  const { sessionId } = (await call({ id: 101, method: "Target.attachToTarget", params: { targetId, flatten: true } })).result;
  return { targetId, sessionId };
}

test("attaching gives a session; its commands and events use that id", async () => {
  const { relay, calls, sent, call } = fakeBrowser();
  const { targetId, sessionId } = await openTab(call);
  assert.equal(targetId, "T20");
  assert.match(sessionId, /^okyra-/);
  assert.deepEqual(calls.at(-1), ["attach", { targetId: "T20" }, "1.3"]);

  assert.deepEqual(await call({ id: 2, method: "Page.enable", params: {}, sessionId }), { id: 2, result: {} });
  assert.deepEqual(await call({ id: 3, method: "Runtime.evaluate", params: { expression: "1" }, sessionId }), {
    id: 3,
    result: { echoed: "Runtime.evaluate" },
  });
  assert.deepEqual(calls.at(-1), ["send", { targetId: "T20" }, "Runtime.evaluate", { expression: "1" }]);
  assert.deepEqual(await call({ id: 4, method: "Nope.nope", sessionId }), {
    id: 4,
    error: { code: -32601, message: "'Nope.nope' wasn't found" },
  });

  sent.length = 0;
  relay.onEvent({ targetId: "T20" }, "Page.loadEventFired", { timestamp: 1 });
  relay.onEvent({ tabId: 20 }, "Page.frameNavigated", {});
  relay.onEvent({ targetId: "T11" }, "Page.loadEventFired", {});
  assert.deepEqual(sent, [
    { method: "Page.loadEventFired", params: { timestamp: 1 }, sessionId },
    { method: "Page.frameNavigated", params: {}, sessionId },
  ]);
});

test("JavaScript dialogs pass through: the opening event and the answer", async () => {
  const { relay, calls, sent, call } = fakeBrowser();
  const { sessionId } = await openTab(call);
  sent.length = 0;
  const opening = { type: "confirm", message: "Delete it?", url: "https://example.com/", defaultPrompt: "" };
  relay.onEvent({ targetId: "T20" }, "Page.javascriptDialogOpening", opening);
  assert.deepEqual(sent, [{ method: "Page.javascriptDialogOpening", params: opening, sessionId }]);

  const answer = { accept: true, promptText: "Ana" };
  const reply = await call({ id: 5, method: "Page.handleJavaScriptDialog", params: answer, sessionId });
  assert.deepEqual(reply, { id: 5, result: { echoed: "Page.handleJavaScriptDialog" } });
  assert.deepEqual(calls.at(-1), ["send", { targetId: "T20" }, "Page.handleJavaScriptDialog", answer]);
});

test("okyra lists, attaches to and closes only the tabs it opened", async () => {
  const { calls, call } = fakeBrowser();
  const before = await call({ id: 1, method: "Target.getTargets" });
  assert.deepEqual(before.result.targetInfos, [], "the person's own tab is not listed");
  await openTab(call);
  const after = await call({ id: 2, method: "Target.getTargets" });
  assert.deepEqual(after.result.targetInfos.map((t) => t.targetId), ["T20"]);

  const refusal = "okyra only drives tabs it opened, and T11 is not one";
  assert.deepEqual(await call({ id: 3, method: "Target.attachToTarget", params: { targetId: "T11" } }), {
    id: 3,
    error: { code: -32000, message: refusal },
  });
  assert.equal((await call({ id: 4, method: "Target.closeTarget", params: { targetId: "T11" } })).error.message, refusal);
  assert.equal(
    (await call({ id: 5, method: "Okyra.groupTarget", params: { targetId: "T11", group: "Mine now" } })).error.message,
    refusal,
  );
  assert.deepEqual(
    calls.filter(([kind]) => ["attach", "close", "group"].includes(kind)),
    [["attach", { targetId: "T20" }, "1.3"]],
    "only its own tab was attached, and nothing was closed or moved",
  );
});

test("child sessions route through the page they hang off", async () => {
  const { relay, calls, sent, call } = fakeBrowser();
  await openTab(call);
  relay.onEvent({ targetId: "T20" }, "Target.attachedToTarget", { sessionId: "CHILD", targetInfo: { type: "iframe" } });
  await call({ id: 2, method: "Runtime.enable", params: {}, sessionId: "CHILD" });
  assert.deepEqual(calls.at(-1), ["send", { targetId: "T20", sessionId: "CHILD" }, "Runtime.enable", {}]);

  sent.length = 0;
  relay.onEvent({ targetId: "T20", sessionId: "CHILD" }, "Runtime.consoleAPICalled", { type: "log" });
  relay.onEvent({ targetId: "T20", sessionId: "STRANGER" }, "Runtime.consoleAPICalled", {});
  assert.deepEqual(sent, [{ method: "Runtime.consoleAPICalled", params: { type: "log" }, sessionId: "CHILD" }]);
});

test("a closed tab or a press on Cancel ends its session", async () => {
  const { relay, sent, call } = fakeBrowser();
  const { sessionId } = await openTab(call);
  sent.length = 0;
  relay.onDetach({ targetId: "T20" }, "canceled_by_user");
  assert.deepEqual(sent, [
    { method: "Target.detachedFromTarget", params: { sessionId, targetId: "T20", reason: "canceled_by_user" } },
  ]);
  assert.deepEqual(await call({ id: 2, method: "Page.enable", sessionId }), {
    id: 2,
    error: { code: -32001, message: `Session with given id not found: ${sessionId}` },
  });
  const again = await call({ id: 3, method: "Target.attachToTarget", params: { targetId: "T20" } });
  assert.match(again.result.sessionId, /^okyra-/, "okyra may take its tab back");
});

test("a tab Chrome let go of without telling answers like a gone session", async () => {
  const { relay, call } = fakeBrowser();
  relay.restore({ instance: "d", sessions: [["okyra-1", { targetId: "T404", tabId: 4, debuggee: { targetId: "T404" } }]] });
  assert.deepEqual(await call({ id: 1, method: "Page.enable", sessionId: "okyra-1" }), {
    id: 1,
    error: { code: -32001, message: "Session with given id not found: okyra-1" },
  });
  assert.equal(relay.snapshot().sessions.length, 0, "forgotten");
});

test("new tabs open in the named group, or Okyra, and close by target", async () => {
  const { calls, call } = fakeBrowser();
  assert.deepEqual(await call({ id: 1, method: "Target.createTarget", params: { url: "about:blank", group: "Akova accounts" } }), {
    id: 1,
    result: { targetId: "T20" },
  });
  assert.deepEqual(calls.at(-1), ["open", "about:blank", "Akova accounts"]);
  await call({ id: 2, method: "Target.createTarget", params: { url: "about:blank", group: null } });
  assert.deepEqual(calls.at(-1), ["open", "about:blank", "Okyra"]);

  assert.deepEqual(await call({ id: 3, method: "Okyra.groupTarget", params: { targetId: "T20", group: "Invoices" } }), {
    id: 3,
    result: {},
  });
  assert.deepEqual(calls.at(-1), ["group", 20, "Invoices"]);

  assert.deepEqual(await call({ id: 4, method: "Target.closeTarget", params: { targetId: "T20" } }), {
    id: 4,
    result: { success: true },
  });
  assert.deepEqual(calls.at(-1), ["close", 20]);
});

test("unknown calls fail like CDP, and a closed tab has nothing to move", async () => {
  const { call } = fakeBrowser();
  const closed = await call({ id: 1, method: "Okyra.groupTarget", params: { targetId: "T404", group: "x" } });
  assert.deepEqual(closed, { id: 1, result: {} });
  const unknown = await call({ id: 2, method: "Target.setAutoAttach", params: {} });
  assert.equal(unknown.error.code, -32601);
  const missing = await call({ id: 3, method: "Target.attachToTarget", params: { targetId: "T404" } });
  assert.equal(missing.error.code, -32602);
  const version = await call({ id: 4, method: "Browser.getVersion" });
  assert.deepEqual(version, { id: 4, result: { product: "Fake/1" } });
});

test("sessions survive a reconnect to the same daemon only", async () => {
  const { relay, calls, call } = fakeBrowser();
  await relay.adopt("daemon-1");
  const { sessionId } = await openTab(call);
  await relay.adopt("daemon-1");
  assert.equal((await call({ id: 2, method: "Page.reload", sessionId })).result.echoed, "Page.reload");

  await relay.adopt("daemon-2");
  assert.deepEqual(calls.at(-1), ["detach", { targetId: "T20" }]);
  assert.equal((await call({ id: 3, method: "Page.reload", sessionId })).error.code, -32001);
});

test("state survives a service worker restart", async () => {
  const first = fakeBrowser();
  await first.relay.adopt("daemon-1");
  const { sessionId } = await openTab(first.call);

  const second = fakeBrowser();
  second.relay.restore(JSON.parse(JSON.stringify(first.saved())));
  assert.equal((await second.call({ id: 3, method: "Page.reload", sessionId })).result.echoed, "Page.reload");
  second.targets.push({ id: "T20", tabId: 20, type: "page", title: "", url: "about:blank", attached: false });
  const moved = await second.call({ id: 5, method: "Okyra.groupTarget", params: { targetId: "T20", group: "x" } });
  assert.deepEqual(moved.result, {}, "the tab it opened before the restart is still okyra's");
  await second.relay.adopt("daemon-1");
  assert.ok(!second.calls.some(([kind]) => kind === "detach"), "same daemon, nothing let go");
});

test("a viewport is undone before okyra lets go of the tab, and only then", async () => {
  const { relay, calls, call } = fakeBrowser();
  await relay.adopt("daemon-1");
  const { sessionId } = await openTab(call);
  const phone = { width: 390, height: 844, deviceScaleFactor: 0, mobile: true };
  await call({ id: 2, method: "Emulation.setDeviceMetricsOverride", params: phone, sessionId });
  await call({ id: 3, method: "Emulation.setEmulatedMedia", params: { features: [] }, sessionId });
  assert.deepEqual(relay.snapshot().emulated, ["T20"]);

  // The same daemon coming back keeps its phone.
  await relay.adopt("daemon-1");
  assert.ok(!calls.some(([kind]) => kind === "detach"));

  // Another daemon: every reset goes out, then the detach.
  calls.length = 0;
  await relay.adopt("daemon-2");
  const resets = EMULATION_RESET.map(([method, params]) => ["send", { targetId: "T20" }, method, params]);
  assert.deepEqual(calls, [...resets, ["detach", { targetId: "T20" }]]);
  assert.deepEqual(relay.snapshot().emulated, []);
});

test("a tab with no viewport, or one Chrome let go of, gets no reset", async () => {
  const { relay, calls, call } = fakeBrowser();
  const first = await openTab(call);
  calls.length = 0;
  await call({ id: 2, method: "Target.detachFromTarget", params: { sessionId: first.sessionId } });
  assert.deepEqual(calls, [["detach", { targetId: "T20" }]]);

  const second = await call({ id: 3, method: "Target.attachToTarget", params: { targetId: "T20" } });
  const sessionId = second.result.sessionId;
  await call({ id: 4, method: "Emulation.setTouchEmulationEnabled", params: { enabled: true }, sessionId });
  relay.onDetach({ targetId: "T20" }, "canceled_by_user");
  assert.deepEqual(relay.snapshot().emulated, [], "Chrome dropped it with the debugger");
});

test("the emulated tabs survive a service worker restart", async () => {
  const first = fakeBrowser();
  await first.relay.adopt("daemon-1");
  const { sessionId } = await openTab(first.call);
  await first.call({ id: 2, method: "Emulation.setUserAgentOverride", params: { userAgent: "Phone" }, sessionId });
  const second = fakeBrowser();
  second.relay.restore(JSON.parse(JSON.stringify(first.saved())));
  await second.relay.detachAll();
  assert.ok(second.calls.some(([, , method]) => method === "Emulation.clearDeviceMetricsOverride"));
});

test("downloads become Browser.download events only while the daemon waits", async () => {
  const items = { 7: { id: 7, filename: "/Users/me/Downloads/invoice 7.pdf" } };
  const { relay, sent, call } = fakeBrowser({ downloads: { search: async ({ id }) => [items[id]] } });
  relay.onDownloadCreated({ id: 6, url: "https://shop.example/mine.zip", filename: "" });
  assert.equal(sent.length, 0, "the person's own download before any wait is not reported");

  assert.deepEqual(await call({ id: 1, method: "Browser.setDownloadBehavior", params: { behavior: "default" } }), {
    id: 1,
    result: {},
  });
  sent.length = 0;
  relay.onDownloadCreated({ id: 7, url: "https://shop.example/files/invoice%207.pdf", filename: "" });
  await relay.onDownloadChanged({ id: 7, state: { current: "in_progress" } });
  await relay.onDownloadChanged({ id: 7, state: { current: "complete" } });
  await relay.onDownloadChanged({ id: 8, state: { current: "interrupted" } });
  assert.deepEqual(sent, [
    {
      method: "Browser.downloadWillBegin",
      params: { guid: "7", url: "https://shop.example/files/invoice%207.pdf", suggestedFilename: "invoice 7.pdf" },
    },
    {
      method: "Browser.downloadProgress",
      params: { guid: "7", state: "completed", filePath: "/Users/me/Downloads/invoice 7.pdf" },
    },
    { method: "Browser.downloadProgress", params: { guid: "8", state: "canceled" } },
  ]);
});

test("an extension without the downloads API says to reload it", async () => {
  const { call } = fakeBrowser();
  const reply = await call({ id: 2, method: "Browser.setDownloadBehavior", params: {} });
  assert.equal(reply.error.code, -32601);
  assert.match(reply.error.message, /0\.5\.0/);
  assert.equal(baseName("a/b/c%20d.pdf"), "c d.pdf");
  assert.equal(baseName("bad%E0.pdf"), "bad%E0.pdf");
});
