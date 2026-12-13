// The offscreen document background.js opens to play the chime.

import { chime } from "./chime.js";

chrome.runtime.onMessage.addListener((message) => {
  if (message?.okyra === "chime") chime();
});
