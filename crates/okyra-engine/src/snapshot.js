// Compact page snapshot for agents. Called as (lib, nextRef, interactiveOnly)
// where lib is elements.js. Returns { lines, next }: one short line per
// useful element, and the next free ref number. Refs live in window.__okyra
// so click and type can find the element again; an element keeps its ref
// across snapshots.
(lib, nextRef, interactiveOnly) => {
  const state = (window.__okyra ??= { refs: new Map(), ids: new WeakMap() });
  for (const [ref, el] of state.refs) if (!el.isConnected) state.refs.delete(ref);
  const { clean, visible, role, interactive, name } = lib;

  const SKIP = new Set(["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "HEAD", "META", "LINK"]);
  // Landmarks only. Layout tables and lists would add depth, not meaning.
  const GROUPS = { NAV: "nav", MAIN: "main", HEADER: "header", FOOTER: "footer", ASIDE: "aside", FORM: "form", DIALOG: "dialog" };
  const GROUP_ROLES = new Set(["navigation", "main", "banner", "contentinfo", "complementary", "form", "dialog", "alertdialog", "search"]);

  const refFor = (el) => {
    let ref = state.ids.get(el);
    if (!ref || state.refs.get(ref) !== el) {
      ref = "e" + nextRef++;
      state.ids.set(el, ref);
      state.refs.set(ref, el);
    }
    return ref;
  };

  const widgetLine = (el) => {
    const r = role(el);
    let line = `${r} "${name(el)}" @${refFor(el)}`;
    if (el.tagName === "INPUT" && el.type === "password") line += " (password)";
    else if (r === "textbox" || r === "searchbox" || r === "combobox" || r === "slider") {
      const value = el.tagName === "SELECT" ? el.selectedOptions[0]?.text : el.value;
      if (value) line += ` = "${clean(value, 40)}"`;
      else if (el.placeholder && name(el) !== clean(el.placeholder, 80)) line += ` (${clean(el.placeholder, 40)})`;
    }
    if (el.checked || el.getAttribute("aria-checked") === "true") line += " [checked]";
    if (el.disabled || el.getAttribute("aria-disabled") === "true") line += " [disabled]";
    if (el.getAttribute("aria-expanded") === "true") line += " [expanded]";
    return line;
  };

  const ownText = (el) => [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim());

  // Renders a text container as one line: its text with inline widgets
  // written as [role "name" @ref], so a link stays next to the words around
  // it. Plain text is capped at TEXT_BUDGET; widgets are always kept. Block
  // children are handed back to get lines of their own.
  const TEXT_BUDGET = 200;
  const inlineText = (el) => {
    const parts = [];
    const blocks = [];
    const visit = (node) => {
      for (const child of node.childNodes) {
        if (child.nodeType === 3) parts.push({ text: child.textContent });
        else if (child.nodeType !== 1 || SKIP.has(child.tagName) || !visible(child)) continue;
        else if (interactive(child)) parts.push({ widget: `[${widgetLine(child)}]` });
        else if (child.tagName === "BR" || getComputedStyle(child).display.startsWith("inline")) visit(child);
        else blocks.push(child);
      }
    };
    visit(el);
    let budget = TEXT_BUDGET;
    let out = "";
    for (const part of parts) {
      if (part.widget) {
        out += ` ${part.widget} `;
      } else if (budget > 0) {
        const text = part.text.replace(/\s+/g, " ");
        out += text.length > budget ? text.slice(0, budget) + "…" : text;
        budget -= text.length;
      }
    }
    return { text: out.replace(/\s+/g, " ").trim(), blocks };
  };

  // A table cell as text, nested blocks included, widgets inline. Plain
  // text is capped at CELL_BUDGET; widgets are always kept.
  const CELL_BUDGET = 100;
  const cellText = (cell) => {
    let budget = CELL_BUDGET;
    let out = "";
    const visit = (node) => {
      for (const child of node.childNodes) {
        if (child.nodeType === 3) {
          const text = child.textContent.replace(/\s+/g, " ");
          if (budget > 0) out += text.length > budget ? text.slice(0, budget) + "…" : text;
          budget -= text.length;
        } else if (child.nodeType !== 1 || SKIP.has(child.tagName) || !visible(child)) continue;
        else if (interactive(child)) out += ` [${widgetLine(child)}] `;
        else visit(child);
      }
    };
    visit(cell);
    return out.replace(/\s+/g, " ").trim();
  };

  // Chart marks: filled SVG shapes with no text (bars, points, slices) in an
  // SVG of chart size, so an agent can hover or click them without an
  // evaluate to read the markup. Shapes of one tag and class form a run,
  // written as its CSS selector, which works as an `each` target. Each mark
  // shown gets an index, a ref and any aria-label, title or data-* values.
  // A long run without labels shows its first few marks only.
  const MARK_SHAPES = "rect, circle, ellipse, path, polygon";
  const NOT_DRAWN = "defs, clipPath, mask, marker, pattern, symbol";
  const MARK_RUN = 6;
  const MARK_FEW = 3;
  const MARK_LABELLED = 24;
  const marked = new Set();

  const markLabel = (el) => {
    const data = [...el.attributes]
      .filter((a) => a.name.startsWith("data-") && !a.name.startsWith("data-okyra") && a.value.trim())
      .map((a) => `${a.name.slice(5)}=${a.value}`)
      .join(" ");
    return clean(el.getAttribute("aria-label") || el.querySelector(":scope > title")?.textContent || data, 60);
  };

  // The runs of marks in svg, keyed by selector, or null when it is not a chart.
  const markRuns = (svg) => {
    const box = svg.getBoundingClientRect();
    if (box.width < 100 || box.height < 60) return null;
    const runs = new Map();
    for (const el of svg.querySelectorAll(MARK_SHAPES)) {
      const link = el.closest("a");
      if (el.closest(NOT_DRAWN) || (link && svg.contains(link)) || !visible(el)) continue;
      if (getComputedStyle(el).fill === "none") continue;
      // Too thin to point at (axis lines), or the background of the plot.
      const r = el.getBoundingClientRect();
      if (r.width < 2 || r.height < 2 || r.width * r.height > box.width * box.height * 0.8) continue;
      const key = (svg.id ? `#${CSS.escape(svg.id)} ` : "") + el.tagName.toLowerCase() + [...el.classList].map((c) => "." + CSS.escape(c)).join("");
      if (!runs.has(key)) runs.set(key, []);
      runs.get(key).push(el);
    }
    return runs.size ? runs : null;
  };

  const graphics = (svg, depth, runs) => {
    const pad = "  ".repeat(depth);
    for (const marks of runs.values()) marks.forEach((m) => marked.add(m));
    const label = svg.getAttribute("aria-label") || svg.querySelector(":scope > title")?.textContent;
    const lines = [`${pad}graphics${label ? ` "${clean(label, 60)}"` : ""}:`, ...children(svg, depth + 1)];
    for (const [key, marks] of runs) {
      const labels = marks.map(markLabel);
      const shown = marks.length <= MARK_RUN ? marks.length : labels.some(Boolean) ? MARK_LABELLED : MARK_FEW;
      lines.push(`${pad}  marks ${key} (${marks.length}):`);
      marks.slice(0, shown).forEach((m, i) => {
        lines.push(`${pad}    mark ${i + 1} @${refFor(m)}${labels[i] ? ` "${labels[i]}"` : ""}`);
      });
      if (marks.length > shown) lines.push(`${pad}    … ${marks.length - shown} more, each "${key}" visits all`);
    }
    return lines;
  };

  // Each call returns the lines for el and its subtree; groups that end up
  // empty are dropped so the output carries no hollow structure.
  const walk = (el, depth) => {
    if (SKIP.has(el.tagName) || marked.has(el) || !visible(el)) return [];
    const pad = "  ".repeat(depth);
    if (!interactiveOnly && el instanceof SVGSVGElement && !el.ownerSVGElement) {
      const runs = markRuns(el);
      if (runs) return graphics(el, depth, runs);
    }
    if (interactive(el)) return [pad + widgetLine(el)];
    // A label is already the name of its control, so only a control nested
    // inside it is kept.
    if (el.tagName === "LABEL" && el.control) return el.contains(el.control) ? walk(el.control, depth) : [];

    const group = GROUPS[el.tagName] || (GROUP_ROLES.has(el.getAttribute("role")) ? el.getAttribute("role") : null);
    if (group) {
      const inner = children(el, depth + 1);
      const label = el.getAttribute("aria-label");
      return inner.length ? [`${pad}${group}${label ? ` "${clean(label, 40)}"` : ""}:`, ...inner] : [];
    }
    if (interactiveOnly) return children(el, depth);

    // A data row reads as one line, not one line per cell.
    if (el.tagName === "TR") {
      const cells = [...el.cells].filter(visible).map(cellText);
      return cells.some(Boolean) ? [`${pad}row "${cells.join(" | ")}"`] : [];
    }

    const level = /^H[1-6]$/.test(el.tagName) ? el.tagName[1] : el.getAttribute("role") === "heading" ? el.getAttribute("aria-level") || "2" : null;
    if (level || ownText(el)) {
      const { text, blocks } = inlineText(el);
      const line = level ? `${pad}heading "${text}" [h${level}]` : `${pad}text "${text}"`;
      return (text ? [line] : []).concat(blocks.flatMap((b) => walk(b, depth)));
    }
    if (el.tagName === "IMG" && el.alt) return [`${pad}img "${clean(el.alt, 80)}"`];
    return children(el, depth);
  };

  const children = (el, depth) => {
    const kids = [...(el.shadowRoot?.children || []), ...el.children];
    return kids.flatMap((child) => walk(child, depth));
  };

  return { lines: walk(document.body, 0), next: nextRef };
}
