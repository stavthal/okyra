// The status overlay okyra draws in a tab it drives: an orange border, a
// pill and a moving dot while it works, a pulsing blue border and pill
// while it waits for the person, a green border while the person has
// control (control.js), nothing when idle. On a handoff (`okyra handoff`)
// a Done button sits above the pill, and while the person has control a
// Give back button; its click goes to background.js as a runtime message.
//
// background.js runs renderOverlay in the tab with chrome.scripting, in the
// extension's isolated world. That world keeps the overlay's state out of
// the page's reach, and chrome.scripting needs no CDP call, so nothing
// shows up in the daemon's event stream or its settle tracking. It must
// stay self contained: chrome.scripting sends the function's source alone.
//
// Page safety:
// - pointer-events none everywhere but the button, so it never takes a
//   click meant for the page;
// - a closed shadow root, so page CSS and scripts cannot reach inside, and
//   okyra's snapshots (which read open shadow roots under <body>) skip it;
// - one element under <html>, outside <body>, so page text reads leave it
//   out; changes after that stay inside the shadow root, where the page's
//   MutationObservers (and okyra's settle observer) do not see them;
// - prefers-reduced-motion stops the pulse and the dot's glide;
// - a manual popover, so it sits in the browser's top layer, above even a
//   modal dialog, a popover or a fullscreen element. The top layer stacks
//   in the order things enter it, so when the page puts something there
//   (a toggle or fullscreenchange event), the overlay enters it again.

export function renderOverlay(view) {
  const KEY = "__okyraStatusOverlay";
  const CSS = `
    :host { all: initial; }
    /* A popover has a backdrop that page rules such as ::backdrop may paint. */
    :host::backdrop { display: none !important; }
    * { pointer-events: none !important; box-sizing: border-box; }
    .frame { position: fixed; inset: 0; border: 3px solid transparent; transition: border-color 0.2s, box-shadow 0.2s; }
    .frame.working { border-color: #f97316; box-shadow: inset 0 0 12px rgba(249, 115, 22, 0.35); }
    .frame.waiting { border-color: #3b82f6; animation: okyra-pulse 1.6s ease-in-out infinite; }
    @keyframes okyra-pulse {
      0%, 100% { border-color: rgba(59, 130, 246, 1); box-shadow: inset 0 0 16px rgba(59, 130, 246, 0.5); }
      50% { border-color: rgba(59, 130, 246, 0.35); box-shadow: inset 0 0 4px rgba(59, 130, 246, 0.15); }
    }
    .pill { position: fixed; right: 14px; bottom: 14px; max-width: min(440px, calc(100vw - 28px));
      padding: 6px 12px; border-radius: 999px; color: #fff; background: #c2410c;
      font: 500 12px/1.4 system-ui, -apple-system, "Segoe UI", sans-serif; letter-spacing: normal;
      white-space: nowrap; overflow: hidden; text-overflow: ellipsis; box-shadow: 0 2px 10px rgba(0, 0, 0, 0.3); }
    .pill.waiting { background: #1d4ed8; }
    .frame.human { border-color: #16a34a; box-shadow: inset 0 0 12px rgba(22, 163, 74, 0.35); }
    .pill.human { background: #15803d; }
    .done { display: none; position: fixed; right: 14px; bottom: 48px; padding: 6px 16px; border: 0; border-radius: 999px;
      color: #1d4ed8; background: #fff; font: 600 13px/1.4 system-ui, -apple-system, "Segoe UI", sans-serif; cursor: pointer;
      box-shadow: 0 0 0 2px #1d4ed8, 0 2px 10px rgba(0, 0, 0, 0.3); pointer-events: auto !important; }
    .done.on { display: block; }
    .done.human { color: #15803d; box-shadow: 0 0 0 2px #15803d, 0 2px 10px rgba(0, 0, 0, 0.3); }
    .dot { position: fixed; left: 0; top: 0; width: 16px; height: 16px; margin: -8px 0 0 -8px; border-radius: 50%;
      background: #f97316; border: 2px solid #fff; box-shadow: 0 0 0 4px rgba(249, 115, 22, 0.3), 0 1px 4px rgba(0, 0, 0, 0.4);
      opacity: 0; transition: transform 0.35s cubic-bezier(0.2, 0.8, 0.2, 1), opacity 0.2s; }
    .dot.on { opacity: 1; }
    @media (prefers-reduced-motion: reduce) {
      .frame, .dot { transition: none; }
      .frame.waiting { animation: none; }
    }`;

  let ui = globalThis[KEY];
  if (!view || view.state === "idle") {
    if (ui) {
      for (const type of ["toggle", "fullscreenchange"]) document.removeEventListener(type, ui.raise, true);
      ui.host.remove();
    }
    delete globalThis[KEY];
    return;
  }
  if (!ui || !ui.host.isConnected) {
    const host = document.createElement("okyra-status");
    // Set before the host is in the page, so no page observer sees it.
    host.setAttribute("popover", "manual");
    // Inline !important beats any page rule, and a style change is the one
    // mutation okyra's settle observer ignores.
    host.setAttribute(
      "style",
      "all: initial !important; display: block !important; position: fixed !important; inset: 0 !important; " +
        "z-index: 2147483647 !important; pointer-events: none !important; contain: strict !important;",
    );
    const root = host.attachShadow({ mode: "closed" });
    const part = (name) => {
      const element = document.createElement("div");
      element.className = name;
      return element;
    };
    const style = document.createElement("style");
    style.textContent = CSS;
    const done = document.createElement("button");
    done.type = "button";
    done.textContent = "Done";
    done.addEventListener("click", (event) => {
      event.stopPropagation();
      const okyra = globalThis[KEY]?.action ?? "handoff-done";
      Promise.resolve(globalThis.chrome?.runtime?.sendMessage?.({ okyra })).catch(() => {});
    });
    ui = { host, frame: part("frame"), dot: part("dot"), pill: part("pill"), done };
    root.append(style, ui.frame, ui.dot, ui.pill, ui.done);
    document.documentElement.append(host);
    // Back on top of whatever the page put in the top layer after it.
    ui.raise = (event) => {
      if (event?.target === host || typeof host.showPopover !== "function") return;
      try {
        if (host.matches(":popover-open")) host.hidePopover();
        host.showPopover();
      } catch {
        // Not in a document that allows popovers; it stays a fixed element.
      }
    };
    // Capture sees toggle, which does not bubble, from any element.
    for (const type of ["toggle", "fullscreenchange"]) document.addEventListener(type, ui.raise, true);
    globalThis[KEY] = ui;
  }
  ui.raise();
  ui.frame.className = `frame ${view.state}`;
  ui.pill.className = `pill ${view.state}`;
  ui.pill.textContent = view.text;
  ui.done.className = !view.button ? "done" : view.state === "human" ? "done on human" : "done on";
  if (view.button) ui.done.textContent = view.button;
  ui.action = view.action ?? "handoff-done";
  const point = view.state === "working" ? view.point : null;
  ui.dot.className = point ? "dot on" : "dot";
  if (point) ui.dot.style.transform = `translate(${point.x}px, ${point.y}px)`;
}
