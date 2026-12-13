// The options page: where the token from `okyra extension-token` goes, and
// what the relay in background.js is doing.

import { chime } from "./chime.js";
import { DEFAULT_PORT } from "./relay.js";
import { DEFAULT_TAKEOVER_IDLE_MS } from "./status.js";

const STATES = {
  connected: "Connected",
  waiting: "Waiting for okyra",
  reconnecting: "Reconnecting",
  refused: "Refused",
  "no-token": "No token yet",
};

const field = (id) => document.getElementById(id);

function show(status) {
  const element = field("status");
  element.dataset.state = status?.state ?? "";
  element.textContent = status
    ? `${STATES[status.state] ?? status.state}${status.detail ? `: ${status.detail}` : ""}`
    : "starting";
}

field("form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const port = Number(field("port").value) || DEFAULT_PORT;
  await chrome.storage.local.set({ token: field("token").value.trim(), port });
  field("saved").textContent = "Saved";
});

// Saved as soon as it changes; background.js reads it on each chime.
field("chime").addEventListener("change", (event) => chrome.storage.local.set({ chime: event.target.checked }));
field("try").addEventListener("click", () => chime());
field("takeover-idle").addEventListener("change", (event) => {
  const seconds = Number(event.target.value);
  if (Number.isFinite(seconds) && seconds >= 2) chrome.storage.local.set({ takeoverIdle: seconds });
});

chrome.storage.onChanged.addListener((changes, area) => {
  if (area === "session" && changes.status) show(changes.status.newValue);
});

const {
  token = "",
  port = DEFAULT_PORT,
  chime: on = false,
  takeoverIdle = DEFAULT_TAKEOVER_IDLE_MS / 1000,
} = await chrome.storage.local.get(["token", "port", "chime", "takeoverIdle"]);
field("takeover-idle").value = takeoverIdle;
field("token").value = token;
field("chime").checked = on;
field("port").value = port;
show((await chrome.storage.session.get("status")).status);
