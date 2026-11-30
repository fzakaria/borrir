// Renders borrIR's Graphviz DOT output directly in the browser via @viz-js/viz (Graphviz WASM).

import { esc } from "./text.js";

let vizPromise = null;
let renderSeq = 0;

function getViz() {
  if (!vizPromise) {
    vizPromise = import("../vendor/viz.mjs").then((mod) => mod.instance());
  }
  return vizPromise;
}

// Re-map Graphviz's light-palette hex attributes onto CSS custom properties so the
// rendered DOT graph adapts seamlessly to both light and dark themes.
function themeSvg(svg) {
  const fillMap = {
    "#eef2ff": "var(--node-bg)",
    "#fde8e8": "var(--node-err-bg)",
    "#e8f5e9": "var(--ok-bg)",
    "#ffffff": "transparent",
    white: "transparent",
  };
  const strokeMap = {
    "#4f6bed": "var(--accent)",
    "#c94f4f": "var(--error)",
    "#26733b": "var(--ok)",
    "#b37400": "var(--warn)",
    "#6a6a6a": "var(--muted)",
    "#9a9a9a": "var(--line)",
  };

  // Make the root graph background polygon transparent.
  const bgPoly = svg.querySelector("g.graph > polygon");
  if (bgPoly) {
    bgPoly.setAttribute("fill", "none");
    bgPoly.setAttribute("stroke", "none");
  }

  for (const el of svg.querySelectorAll("[fill]")) {
    const f = (el.getAttribute("fill") || "").toLowerCase();
    if (fillMap[f]) {
      el.setAttribute("fill", fillMap[f]);
    } else if (strokeMap[f]) {
      el.setAttribute("fill", strokeMap[f]);
    } else if (f === "#000000" || f === "black") {
      el.setAttribute("fill", "var(--fg)");
    }
  }
  for (const el of svg.querySelectorAll("[stroke]")) {
    const s = (el.getAttribute("stroke") || "").toLowerCase();
    if (strokeMap[s]) {
      el.setAttribute("stroke", strokeMap[s]);
    } else if (s === "#000000" || s === "black") {
      el.setAttribute("stroke", "var(--fg)");
    }
  }
  for (const text of svg.querySelectorAll("text")) {
    const f = (text.getAttribute("fill") || "").toLowerCase();
    if (!f || f === "#000000" || f === "black") {
      text.setAttribute("fill", "var(--fg)");
    }
    const fam = (text.getAttribute("font-family") || "").toLowerCase();
    if (fam.includes("courier") || fam.includes("mono")) {
      text.setAttribute("font-family", "ui-monospace, SFMono-Regular, Menlo, Consolas, monospace");
      const sz = parseFloat(text.getAttribute("font-size") || "10");
      if (!Number.isNaN(sz)) {
        text.setAttribute("font-size", (sz * 0.92).toFixed(2));
      }
    }
  }

  svg.removeAttribute("width");
  svg.removeAttribute("height");
  svg.classList.add("dot-svg");
  return svg;
}

export async function renderDotInto(container, dot) {
  const seq = ++renderSeq;
  if (!dot || !dot.includes("cluster_")) {
    container.innerHTML = `<p class="muted" style="font-size:13px">No functions parsed yet.</p>`;
    return;
  }
  try {
    const viz = await getViz();
    if (seq !== renderSeq) return;
    const svg = viz.renderSVGElement(dot);
    themeSvg(svg);
    container.replaceChildren(svg);
  } catch (err) {
    if (seq !== renderSeq) return;
    // Graphviz errors quote the DOT they rejected, which contains IR text: escape it.
    container.innerHTML = `<p class="muted" style="font-size:13px">Graphviz render error: ${esc(err.message || err)}</p>`;
  }
}
