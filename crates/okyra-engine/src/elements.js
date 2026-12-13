// Element helpers shared by snapshots and targets, so a role and name an
// agent reads in a snapshot line finds the same element again. Evaluates to
// an object; callers embed it, nothing is left on the page.
(() => {
  const WIDGET_ROLES = new Set(["button", "link", "checkbox", "radio", "tab", "menuitem", "menuitemcheckbox", "menuitemradio", "switch", "option", "combobox", "textbox", "searchbox", "slider", "spinbutton", "treeitem"]);

  const INTERACTIVE_SELECTOR =
    "a[href], button, input:not([type=hidden]), select, textarea, summary, [tabindex], [onclick], [contenteditable=true], " +
    [...WIDGET_ROLES].map((r) => `[role=${r}]`).join(", ");

  const clean = (s, max) => {
    s = (s || "").replace(/\s+/g, " ").trim();
    return s.length > max ? s.slice(0, max - 1) + "…" : s;
  };

  const toggle = (el) => el.tagName === "INPUT" && (el.type === "checkbox" || el.type === "radio");

  // Custom styled checkboxes often keep the real input at opacity 0 on top of
  // the drawing. It still takes the click, so it counts as visible.
  const visible = (el) => {
    if (el.getAttribute("aria-hidden") === "true") return false;
    if (!el.checkVisibility) return el.offsetParent !== null;
    if (el.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })) return true;
    return toggle(el) && el.checkVisibility({ checkVisibilityCSS: true });
  };

  const role = (el) => {
    const explicit = (el.getAttribute("role") || "").split(" ")[0];
    if (explicit) return explicit;
    const tag = el.tagName;
    if (tag === "A") return "link";
    if (tag === "BUTTON" || tag === "SUMMARY") return "button";
    if (tag === "SELECT") return "combobox";
    if (tag === "TEXTAREA") return "textbox";
    if (tag === "INPUT") {
      const type = (el.type || "text").toLowerCase();
      if (type === "checkbox" || type === "radio") return type;
      if (["submit", "button", "reset", "image"].includes(type)) return "button";
      if (type === "range") return "slider";
      if (type === "search") return "searchbox";
      return "textbox";
    }
    if (el.isContentEditable) return "textbox";
    return "clickable";
  };

  const interactive = (el) => {
    const tag = el.tagName;
    if (tag === "A") return el.hasAttribute("href");
    if (tag === "INPUT") return el.type !== "hidden";
    if (["BUTTON", "SELECT", "TEXTAREA", "SUMMARY"].includes(tag)) return true;
    if (WIDGET_ROLES.has(el.getAttribute("role"))) return true;
    if (el.isContentEditable && !el.parentElement?.isContentEditable) return true;
    // Script driven controls (tabindex, onclick, a pointer cursor it does not
    // just inherit) only count when nothing inside is interactive. Otherwise
    // a focusable page region would swallow everything in it as one line.
    const scripted =
      el.tabIndex >= 0 ||
      el.hasAttribute("onclick") ||
      (getComputedStyle(el).cursor === "pointer" && getComputedStyle(el.parentElement || el).cursor !== "pointer");
    return scripted && !el.querySelector(INTERACTIVE_SELECTOR);
  };

  // A label's words without the controls inside it, so a dropdown nested in
  // its label is not named after its own options.
  const labelText = (label) => {
    const copy = label.cloneNode(true);
    copy.querySelectorAll("select, textarea, button, input").forEach((c) => c.remove());
    return copy.textContent;
  };

  const name = (el) => {
    const aria = el.getAttribute("aria-label");
    if (aria) return clean(aria, 80);
    const by = el.getAttribute("aria-labelledby");
    if (by) {
      const text = by.split(" ").map((id) => document.getElementById(id)?.innerText || "").join(" ");
      if (text.trim()) return clean(text, 80);
    }
    if (el.labels?.length) return clean([...el.labels].map(labelText).join(" "), 80);
    if (el.tagName === "INPUT" && ["submit", "button", "reset"].includes(el.type)) return clean(el.value, 80);
    const text = el.innerText || el.getAttribute("alt") || el.querySelector?.("img[alt]")?.alt;
    const named = clean(text || el.getAttribute("placeholder") || el.getAttribute("title"), 80);
    if (named) return named;
    // An unlabelled checkbox in a list row is named by its row, so the agent
    // can tell which row it toggles.
    if (toggle(el)) {
      for (let up = el.parentElement, i = 0; up && i < 3; up = up.parentElement, i++) {
        const row = clean(up.innerText, 60);
        if (row) return row;
      }
    }
    if (!el.href) return "";
    // Icon links with no text: the last path part of the URL says the most.
    try {
      const url = new URL(el.href);
      return clean(url.pathname.split("/").filter(Boolean).pop() || url.hostname, 40);
    } catch {
      return "";
    }
  };

  // Every match under root, inside open shadow roots too: LinkedIn draws its
  // Easy Apply dialog in one, and querySelectorAll stops at the boundary.
  // `inner` is the selector used inside shadow roots, which have no body.
  const deepAll = (root, selector, inner = selector) => {
    const out = [...root.querySelectorAll(selector)];
    for (const host of root.querySelectorAll("*")) {
      if (host.shadowRoot) out.push(...deepAll(host.shadowRoot, inner));
    }
    return out;
  };

  // While a modal dialog is open the rest of the page is inert, so a target
  // that matches both resolves inside the dialog.
  const scope = () => [...document.querySelectorAll("dialog[open]")].find((d) => d.matches(":modal")) || document;

  // Finds a target written like a snapshot line: role "name". Exact name
  // (or placeholder or title) first, then one that contains it; the given role first, then any
  // interactive role, since agents guess button where the page has a link.
  // The role `text` finds the innermost elements whose text contains it.
  // Returns every element of the first of those tiers that matches, in page order.
  const allByRoleAndName = (wanted, words) => {
    const want = clean(words, Infinity).toLowerCase();
    const root = scope();
    if (wanted === "text") {
      // textContent is cheap and a superset of innerText, so it filters first.
      const has = (text) => clean(text, Infinity).toLowerCase().includes(want);
      const hits = deepAll(root, "body *", "*").filter(
        (el) => has(el.textContent) && visible(el) && has(el.innerText),
      );
      return hits.filter((el) => !hits.some((other) => other !== el && el.contains(other)));
    }
    if (wanted === "heading") {
      // Snapshots print headings, so agents target them, as a drop target
      // for a column or a section to scroll to. With no such heading, the
      // controls below are tried, as for any other role.
      const heads = deepAll(root, "h1, h2, h3, h4, h5, h6, [role=heading]").filter(visible);
      const text = (el) => clean(el.textContent, Infinity).toLowerCase();
      const exact = heads.filter((el) => text(el) === want);
      const hits = exact.length ? exact : heads.filter((el) => text(el).includes(want));
      if (hits.length) return hits;
    }
    const all = wanted === "clickable" ? deepAll(root, "body *", "*") : deepAll(root, INTERACTIVE_SELECTOR);
    const pool = all.filter(
      (el) => interactive(el) && visible(el) && !el.closest("[inert]"),
    );
    // The placeholder and title count too: a snapshot shows the placeholder
    // in brackets, and agents often write it as the name.
    const named = pool.map((el) => [
      el,
      [name(el), el.getAttribute("placeholder"), el.getAttribute("title")].filter(Boolean).map((n) => clean(n, Infinity).toLowerCase()),
    ]);
    const tests = [(n) => n === want, (n) => n.includes(want)];
    for (const sameRole of [true, false]) {
      for (const test of tests) {
        const hits = named.filter(([el, names]) => (!sameRole || role(el) === wanted) && names.some(test));
        if (hits.length) return hits.map(([el]) => el);
      }
    }
    return [];
  };

  const ROLE_AND_NAME = /^([a-z]+)\s+"(.*)"$/s;
  const POINT = /^\s*(\d+(?:\.\d+)?)\s*,\s*(\d+(?:\.\d+)?)\s*$/;

  // The innermost element drawn at a viewport point, inside open shadow roots too.
  const atPoint = (x, y) => {
    let el = document.elementFromPoint(x, y);
    while (el?.shadowRoot) {
      const inner = el.shadowRoot.elementFromPoint(x, y);
      if (!inner || inner === el) break;
      el = inner;
    }
    return el;
  };

  // A target is a snapshot ref (@e7), a role and name (button "Next"), a
  // viewport point in CSS pixels (420,260, as read off a screenshot), or a
  // CSS selector. `@item` is the item an `each` step is on now, in its click mode.
  // A bare role (`textbox`) is the first visible element with that role, as
  // in `each`.
  // A bare ref number (12) or ref name (e12) means the ref @e12, so the
  // CLI can take `click 12`. Neither is a CSS selector anyone writes.
  const BARE_REF = /^\s*e?(\d+)\s*$/;
  const asRef = (target) => {
    const bare = BARE_REF.exec(target);
    return bare ? "@e" + bare[1] : target;
  };

  const find = (target) => {
    target = asRef(target);
    if (target === "@item") return document.querySelector("[data-okyra-item]");
    if (target.startsWith("@")) return window.__okyra?.refs.get(target.slice(1));
    const point = POINT.exec(target);
    if (point) return atPoint(Number(point[1]), Number(point[2]));
    const roleAndName = ROLE_AND_NAME.exec(target.trim());
    if (roleAndName) return allByRoleAndName(roleAndName[1], roleAndName[2])[0] || null;
    if (WIDGET_ROLES.has(target.trim())) return findAll(target)[0] || null;
    return document.querySelector(target) || deepAll(document, target)[0] || null;
  };

  // Every element a target matches: one for a ref, every visible match for a
  // role and name or a CSS selector. A bare role (`link`) that matches no
  // visible tag gives every element with that role, since agents write it
  // meaning "all the links".
  const findAll = (target) => {
    target = asRef(target);
    if (target.startsWith("@") || POINT.test(target)) return [find(target)].filter((el) => el?.isConnected);
    const roleAndName = ROLE_AND_NAME.exec(target.trim());
    if (roleAndName) return allByRoleAndName(roleAndName[1], roleAndName[2]);
    const css = deepAll(document, target).filter(visible);
    const bare = target.trim();
    if (css.length || !WIDGET_ROLES.has(bare)) return css;
    return deepAll(scope(), INTERACTIVE_SELECTOR).filter(
      (el) => role(el) === bare && interactive(el) && visible(el) && !el.closest("[inert]"),
    );
  };

  return { WIDGET_ROLES, INTERACTIVE_SELECTOR, clean, visible, role, interactive, labelText, name, atPoint, find, findAll };
})()
