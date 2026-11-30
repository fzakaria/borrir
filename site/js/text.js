// HTML escaping for text interpolated into markup. One copy, three consumers: the IR
// highlighter, the playground panes, and the Graphviz error path.

export function esc(s) {
  return String(s).replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
}
