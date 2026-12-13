// The okyra extension's own relay.js, run in Node against a real okyra
// daemon: the same handshake and relay core as background.js, with only
// chrome.debugger and the tab APIs faked. Run by extension_js.rs.
//
// Usage: node extension_peer.mjs <relay.js> <port> <token>

import { readFile } from "node:fs/promises";

const [relayPath, port, token] = process.argv.slice(2);
const source = await readFile(relayPath, "utf8");
const { createRelay, handshake } = await import(`data:text/javascript;base64,${Buffer.from(source).toString("base64")}`);

const targets = [];
const debuggerApi = {
  async attach() {},
  async detach() {},
  async getTargets() {
    return targets;
  },
  async sendCommand(_debuggee, method, params) {
    if (method !== "Runtime.evaluate") return {};
    return params.expression === "6*7" ? { result: { type: "number", value: 42 } } : { result: { type: "undefined" } };
  },
};
const tabs = {
  async openTab({ url, group }) {
    const tabId = targets.length + 1;
    targets.push({ id: `T${tabId}`, tabId, type: "page", title: group, url, attached: false });
    return tabId;
  },
  async closeTab() {},
  async groupTab() {},
  async version() {
    return { protocolVersion: "1.3", product: "NodePeer/1", userAgent: "Mozilla/5.0 Chrome/1" };
  },
};

// The daemon starts its relay on first use; try until it listens.
for (;;) {
  const ws = new WebSocket(`ws://127.0.0.1:${port}/okyra`);
  const shake = handshake(token);
  const relay = createRelay({ debuggerApi, tabs, send: (message) => ws.send(JSON.stringify(message)) });
  const closed = new Promise((resolve) => {
    ws.onclose = resolve;
  });
  ws.onopen = () => ws.send(JSON.stringify(shake.hello));
  ws.onmessage = async ({ data }) => {
    const message = JSON.parse(data);
    if (shake.stage === "live") return relay.handle(message);
    const { reply, close } = await shake.step(message);
    if (close) ws.close();
    if (reply) ws.send(JSON.stringify(reply));
    if (shake.stage === "live") console.log("live");
  };
  await closed;
  if (shake.stage === "live") break;
  if (shake.stage === "stranger") {
    console.log("stranger");
    process.exit(1);
  }
  await new Promise((resolve) => setTimeout(resolve, 50));
}
// The daemon stopped; that ends the test.
process.exit(0);
