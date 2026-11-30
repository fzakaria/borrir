import { checkIr, initWasm } from "./wasm.js";
import { LIBIR_CATALOG, PRESETS } from "./presets.js";
import { renderDotInto } from "./graph.js";
import { highlightLlvmIr } from "./highlight.js";
import { esc } from "./text.js";

// Stamped by nix/site.nix at build time.
const STORE_PATH = "__STORE_PATH__";
const COMMIT = "__COMMIT__";
const REPO_URL = "https://github.com/fzakaria/borrir";

const irInput = document.getElementById("ir-input");
const irHighlight = document.getElementById("ir-highlight");
const gutter = document.getElementById("gutter");
const statusEl = document.getElementById("status");
const diagOut = document.getElementById("diag-output");
const dotOut = document.getElementById("dot-output");
const rootsBar = document.getElementById("roots-bar");
const graphSvg = document.getElementById("graph-svg");
const strictToggle = document.getElementById("strict-toggle");
const presetCaption = document.getElementById("preset-caption");
const presetsEl = document.getElementById("presets");
const copyLinkBtn = document.getElementById("copy-link");

const diagPanel = document.getElementById("diag-panel");
const graphPanel = document.getElementById("graph-panel");

let ready = false;

function repoBlobUrl(path) {
  const ref = COMMIT && !COMMIT.startsWith("__") ? COMMIT : "main";
  return `${REPO_URL}/blob/${ref}/${path}`;
}

function colorizeDiagText(text) {
  return text
    .split("\n")
    .map((line) => {
      if (line.startsWith("error[")) {
        return `<span class="diag-err">${esc(line)}</span>`;
      }
      if (line.startsWith("warning[")) {
        return `<span class="diag-warn">${esc(line)}</span>`;
      }
      if (line.startsWith("borrIR: ok")) {
        return `<span class="diag-ok">${esc(line)}</span>`;
      }
      if (line.includes("= help:")) {
        return `<span class="diag-help">${esc(line)}</span>`;
      }
      if (/^\s*-->/.test(line) || /^\s*\d*\s*\|/.test(line)) {
        const pipe = line.indexOf("|");
        if (pipe !== -1) {
          const left = line.slice(0, pipe + 1);
          const right = line.slice(pipe + 1);
          if (right.includes("^^^")) {
            return `<span class="diag-gutter">${esc(left)}</span><span class="diag-err">${esc(right)}</span>`;
          }
          if (right.includes("---")) {
            return `<span class="diag-gutter">${esc(left)}</span><span class="diag-gutter">${esc(right)}</span>`;
          }
          return `<span class="diag-gutter">${esc(left)}</span>${esc(right)}`;
        }
        return `<span class="diag-gutter">${esc(line)}</span>`;
      }
      return esc(line);
    })
    .join("\n");
}

function renderEditor(source, diags) {
  const errLines = new Set();
  const warnLines = new Set();
  for (const d of diags) {
    if (d.severity === "error") errLines.add(d.span.line);
    else warnLines.add(d.span.line);
  }
  const lines = source.split("\n").length;
  let html = "";
  for (let i = 1; i <= lines; i++) {
    const cls = errLines.has(i) ? "ln err" : warnLines.has(i) ? "ln warn" : "ln";
    html += `<div class="${cls}">${i}</div>`;
  }
  gutter.innerHTML = html;
  irHighlight.innerHTML = highlightLlvmIr(source, errLines, warnLines);
}

function renderRoots(graphs) {
  const chips = [];
  for (const g of graphs || []) {
    for (const r of g.roots || []) {
      chips.push(
        `<span class="root-chip state-${esc(r.final_state)}"><strong>${esc(r.name)}</strong> · ${esc(r.kind)} · <em>${esc(r.final_state)}</em></span>`,
      );
    }
  }
  rootsBar.innerHTML = chips.join("");
}

function runCheck() {
  const source = irInput.value;
  if (!ready) {
    renderEditor(source, []);
    return;
  }
  const t0 = performance.now();
  const res = checkIr(source, strictToggle.checked);
  const dt = (performance.now() - t0).toFixed(2);

  renderEditor(source, res.diagnostics || []);
  diagOut.innerHTML = colorizeDiagText(res.text || "");
  dotOut.textContent = res.dot || "";
  renderRoots(res.graphs || []);
  renderDotInto(graphSvg, res.dot || "");

  if (res.ok) {
    statusEl.className = "status-pill ok";
    statusEl.textContent = `ok · ${res.functions_checked} fn · ${res.instructions_checked} inst · ${dt} ms`;
  } else {
    statusEl.className = "status-pill err";
    const w = res.warning_count ? `, ${res.warning_count} warn` : "";
    statusEl.textContent = `${res.error_count} error(s)${w} · ${dt} ms`;
  }
}

function selectPreset(id) {
  const p = PRESETS.find((x) => x.id === id) || PRESETS[0];
  irInput.value = p.code;
  presetCaption.textContent = p.caption;
  for (const a of presetsEl.querySelectorAll("a")) {
    a.classList.toggle("active", a.dataset.preset === p.id);
  }
  runCheck();
}

function setupPresets() {
  for (const p of PRESETS) {
    const a = document.createElement("a");
    a.href = `#${p.id}`;
    a.dataset.preset = p.id;
    a.className = `kind-${p.kind}`;
    a.textContent = p.label;
    a.addEventListener("click", (e) => {
      e.preventDefault();
      selectPreset(p.id);
      history.replaceState(null, "", `#${p.id}`);
    });
    presetsEl.appendChild(a);
    presetsEl.append(" ");
  }
}

function switchLane(name) {
  for (const a of document.querySelectorAll("#lanes a")) {
    a.classList.toggle("active", a.dataset.lane === name);
  }
  for (const s of document.querySelectorAll("section.lane")) {
    s.hidden = s.dataset.lane !== name;
  }
}

function setupLanes() {
  for (const a of document.querySelectorAll("#lanes a")) {
    a.addEventListener("click", (e) => {
      e.preventDefault();
      switchLane(a.dataset.lane);
      history.replaceState(null, "", `#${a.dataset.lane}`);
    });
  }
}

function setupOutTabs() {
  const tabs = document.querySelectorAll("#out-tabs a");
  for (const a of tabs) {
    a.addEventListener("click", (e) => {
      e.preventDefault();
      const mode = a.dataset.out;
      for (const t of tabs) t.classList.toggle("active", t === a);
      diagPanel.hidden = mode === "graph";
      graphPanel.hidden = mode === "diag";
    });
  }
}

// Fetched module sources, keyed by path: the explorer shows the repo's own files.
const moduleCache = new Map();

async function fetchModule(path) {
  if (!moduleCache.has(path)) {
    const resp = await fetch(path);
    if (!resp.ok) {
      throw new Error(`HTTP ${resp.status}`);
    }
    moduleCache.set(path, await resp.text());
  }
  return moduleCache.get(path);
}

function setupLibir() {
  const listEl = document.getElementById("libir-list");
  const titleEl = document.getElementById("libir-title");
  const codeEl = document.getElementById("libir-code");
  const openBtn = document.getElementById("libir-open");
  let active = LIBIR_CATALOG[0];
  let activeSource = "";

  async function select(mod) {
    active = mod;
    activeSource = "";
    titleEl.textContent = mod.path;
    titleEl.href = repoBlobUrl(mod.path);
    titleEl.title = `View ${mod.path} on GitHub`;
    for (const b of listEl.querySelectorAll("button")) {
      b.classList.toggle("active", b.dataset.id === mod.id);
    }
    codeEl.textContent = "loading…";
    try {
      const source = await fetchModule(mod.path);
      if (active !== mod) {
        return; // another module was selected while this one loaded
      }
      activeSource = source;
      codeEl.innerHTML = highlightLlvmIr(source);
    } catch (err) {
      codeEl.textContent = `could not load ${mod.path}: ${err.message}`;
    }
  }

  for (const mod of LIBIR_CATALOG) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "libir-item";
    btn.dataset.id = mod.id;
    btn.innerHTML = `<strong>${esc(mod.id)}</strong><small>${esc(mod.desc)}</small>`;
    btn.addEventListener("click", () => select(mod));
    listEl.appendChild(btn);
  }

  openBtn.addEventListener("click", () => {
    if (!activeSource) {
      return;
    }
    irInput.value = activeSource;
    presetCaption.textContent = `${active.id} — ${active.desc}`;
    for (const a of presetsEl.querySelectorAll("a")) a.classList.remove("active");
    switchLane("playground");
    runCheck();
  });

  select(LIBIR_CATALOG[0]);
}

function setupFooter() {
  if (STORE_PATH && !STORE_PATH.startsWith("__")) {
    const storeDiv = document.getElementById("store");
    const storeCode = document.getElementById("store-path-footer");
    storeCode.textContent = STORE_PATH;
    storeDiv.hidden = false;
  }
}

function loadFromUrl() {
  const params = new URLSearchParams(location.search);
  const codeParam = params.get("code");
  if (codeParam) {
    try {
      irInput.value = decodeURIComponent(escape(atob(codeParam)));
      presetCaption.textContent = "loaded from shared URL";
      return;
    } catch {
      // fall through to preset
    }
  }
  const hash = location.hash.replace(/^#/, "");
  if (hash === "libir" || hash === "rules") {
    switchLane(hash);
    selectPreset("loop-free");
    return;
  }
  if (PRESETS.some((p) => p.id === hash)) {
    selectPreset(hash);
  } else {
    selectPreset("loop-free");
  }
}

setupPresets();
setupLanes();
setupOutTabs();
setupLibir();
setupFooter();

irInput.addEventListener("input", () => {
  presetCaption.textContent = "edited";
  runCheck();
});
strictToggle.addEventListener("change", runCheck);

copyLinkBtn.addEventListener("click", async () => {
  const encoded = btoa(unescape(encodeURIComponent(irInput.value)));
  const url = `${location.origin}${location.pathname}?code=${encodeURIComponent(encoded)}`;
  try {
    await navigator.clipboard.writeText(url);
    copyLinkBtn.textContent = "Copied!";
    setTimeout(() => {
      copyLinkBtn.textContent = "Share URL";
    }, 1400);
  } catch {
    history.replaceState(null, "", `?code=${encodeURIComponent(encoded)}`);
    copyLinkBtn.textContent = "URL updated";
    setTimeout(() => {
      copyLinkBtn.textContent = "Share URL";
    }, 1400);
  }
});

initWasm()
  .then(() => {
    ready = true;
    loadFromUrl();
    runCheck();
  })
  .catch((err) => {
    statusEl.className = "status-pill err";
    statusEl.textContent = `wasm load failed: ${err.message}`;
  });
