// Crisp inline SVG renderer for `borrir-core` CFG + ownership graphs.

function esc(s) {
  return String(s)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function trunc(s, max = 44) {
  return s.length > max ? s.slice(0, max - 1) + "…" : s;
}

export function renderGraphsSvg(graphs) {
  if (!graphs || graphs.length === 0) {
    return `<p class="muted" style="font-size:13px">No functions parsed yet.</p>`;
  }

  return graphs.map(renderOneGraph).join("");
}

function renderOneGraph(g) {
  const blocks = g.blocks || [];
  if (blocks.length === 0) return "";

  // Assign topological layers via BFS from block 0.
  const idxByLabel = new Map(blocks.map((b, i) => [b.label, i]));
  const adj = blocks.map(() => []);
  for (const [from, to] of g.edges || []) {
    const fi = idxByLabel.get(from);
    const ti = idxByLabel.get(to);
    if (fi !== undefined && ti !== undefined) adj[fi].push(ti);
  }

  const layer = new Array(blocks.length).fill(0);
  const visited = new Set([0]);
  const queue = [0];
  while (queue.length) {
    const u = queue.shift();
    for (const v of adj[u]) {
      if (!visited.has(v)) {
        visited.add(v);
        layer[v] = layer[u] + 1;
        queue.push(v);
      }
    }
  }

  const rows = new Map();
  blocks.forEach((b, i) => {
    const l = layer[i];
    if (!rows.has(l)) rows.set(l, []);
    rows.get(l).push({ b, i });
  });

  const boxW = 270;
  const gapX = 24;
  const gapY = 34;
  const padX = 16;
  const padY = 34;

  // Measure each block's height based on its ownership events.
  const eventsByBlk = new Map();
  for (const ev of g.events || []) {
    if (!eventsByBlk.has(ev.block)) eventsByBlk.set(ev.block, []);
    eventsByBlk.get(ev.block).push(ev);
  }

  const coords = new Map();
  let curY = padY;
  let maxW = 0;

  const sortedLayers = [...rows.keys()].sort((a, b) => a - b);
  for (const l of sortedLayers) {
    const items = rows.get(l);
    const rowW = items.length * boxW + (items.length - 1) * gapX;
    if (rowW > maxW) maxW = rowW;
  }
  const totalW = Math.max(maxW + padX * 2, 340);

  for (const l of sortedLayers) {
    const items = rows.get(l);
    const rowW = items.length * boxW + (items.length - 1) * gapX;
    let startX = (totalW - rowW) / 2;
    let rowH = 0;
    for (const { b } of items) {
      const evs = eventsByBlk.get(b.label) || [];
      const h = 32 + Math.max(evs.length, 1) * 16 + 8;
      if (h > rowH) rowH = h;
    }
    for (const { b } of items) {
      const evs = eventsByBlk.get(b.label) || [];
      const h = 32 + Math.max(evs.length, 1) * 16 + 8;
      coords.set(b.label, { x: startX, y: curY, w: boxW, h, evs, b });
      startX += boxW + gapX;
    }
    curY += rowH + gapY;
  }

  const totalH = Math.max(curY - gapY + 16, 90);
  const parts = [];
  parts.push(
    `<svg viewBox="0 0 ${totalW} ${totalH}" width="${totalW}" height="${totalH}" role="img" aria-label="Control-flow and ownership graph for ${esc(g.name)}" style="font-family:ui-monospace,monospace">`,
  );
  parts.push(
    `<defs><marker id="arr-${esc(g.name.replace(/[^a-z0-9]/gi, ""))}" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse"><path d="M0,1 L9,5 L0,9 z" fill="var(--muted)"/></marker></defs>`,
  );
  const markerId = `arr-${esc(g.name.replace(/[^a-z0-9]/gi, ""))}`;

  parts.push(
    `<text x="${padX}" y="20" font-size="12" font-weight="700" fill="var(--fg)">${esc(g.name)}</text>`,
  );

  // Edges first so boxes draw cleanly on top.
  for (const [from, to] of g.edges || []) {
    const a = coords.get(from);
    const b = coords.get(to);
    if (!a || !b) continue;
    const x1 = a.x + a.w / 2;
    const y1 = a.y + a.h;
    const x2 = b.x + b.w / 2;
    const y2 = b.y;
    if (y2 >= y1) {
      const midY = (y1 + y2) / 2;
      parts.push(
        `<path d="M${x1},${y1} C${x1},${midY} ${x2},${midY} ${x2},${y2 - 2}" fill="none" stroke="var(--muted)" stroke-width="1.4" marker-end="url(#${markerId})"/>`,
      );
    } else {
      // Back-edge (loop): curve along the right margin.
      const rx = Math.max(a.x + a.w, b.x + b.w) + 14;
      parts.push(
        `<path d="M${a.x + a.w},${a.y + a.h / 2} C${rx},${a.y + a.h / 2} ${rx},${b.y + b.h / 2} ${b.x + b.w + 2},${b.y + b.h / 2}" fill="none" stroke="var(--accent)" stroke-width="1.3" stroke-dasharray="4 3" marker-end="url(#${markerId})"/>`,
      );
    }
  }

  // Block nodes.
  for (const { x, y, w, h, evs, b } of coords.values()) {
    const fill = b.has_error ? "var(--node-err-bg)" : "var(--node-bg)";
    const stroke = b.has_error ? "var(--error)" : "var(--accent)";
    parts.push(
      `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="6" fill="${fill}" stroke="${stroke}" stroke-width="${b.has_error ? 1.8 : 1.3}"/>`,
    );
    parts.push(
      `<text x="${x + 10}" y="${y + 18}" font-size="11.5" font-weight="700" fill="${stroke}">${esc(b.label)}:</text>`,
    );
    parts.push(
      `<text x="${x + w - 10}" y="${y + 18}" text-anchor="end" font-size="10" fill="var(--muted)">${b.inst_count} inst</text>`,
    );

    if (evs.length === 0) {
      parts.push(
        `<text x="${x + 10}" y="${y + 36}" font-size="10.5" fill="var(--muted)">(no ownership events)</text>`,
      );
    } else {
      evs.forEach((ev, idx) => {
        const ey = y + 36 + idx * 16;
        const color =
          ev.kind === "error"
            ? "var(--error)"
            : ev.kind === "free" || ev.kind === "move"
              ? "var(--accent)"
              : "var(--fg)";
        parts.push(
          `<text x="${x + 10}" y="${ey}" font-size="10.5" fill="${color}">L${ev.line} ${esc(trunc(ev.detail, 36))}</text>`,
        );
      });
    }
  }

  parts.push(`</svg>`);
  return parts.join("");
}
