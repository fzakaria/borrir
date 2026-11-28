// Zero-dependency LLVM IR syntax highlighter for the playground and libir viewer.

function esc(s) {
  return s.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
}

const KEYWORDS = new Set([
  "define",
  "declare",
  "target",
  "triple",
  "datalayout",
  "private",
  "internal",
  "external",
  "unnamed_addr",
  "local_unnamed_addr",
  "constant",
  "global",
  "align",
  "alloca",
  "load",
  "store",
  "getelementptr",
  "inbounds",
  "call",
  "tail",
  "musttail",
  "invoke",
  "ret",
  "br",
  "switch",
  "phi",
  "select",
  "icmp",
  "fcmp",
  "eq",
  "ne",
  "slt",
  "sgt",
  "sle",
  "sge",
  "ult",
  "ugt",
  "ule",
  "uge",
  "add",
  "sub",
  "mul",
  "udiv",
  "sdiv",
  "urem",
  "srem",
  "xor",
  "and",
  "or",
  "shl",
  "lshr",
  "ashr",
  "zext",
  "sext",
  "trunc",
  "bitcast",
  "addrspacecast",
  "inttoptr",
  "ptrtoint",
  "unreachable",
  "asm",
  "sideeffect",
  "to",
  "label",
  "true",
  "false",
  "null",
  "undef",
  "poison",
]);

const ATTRS = new Set([
  "noalias",
  "readonly",
  "readnone",
  "writeonly",
  "nocapture",
  "noundef",
  "nonnull",
  "noreturn",
  "nobuiltin",
  "nounwind",
]);

const TYPES = new Set(["ptr", "void", "i1", "i8", "i16", "i32", "i64", "i128", "float", "double"]);

const TOKEN_RE =
  /;.*$|c?"(?:\\.|[^"\\])*"|![\w.-]+|@[\w.-]+|%[\w.-]+|\b[A-Za-z_][\w.-]*:|\b-?\d+\b|\b[A-Za-z_][\w.]*\b/g;

function highlightLine(line) {
  let out = "";
  let last = 0;
  TOKEN_RE.lastIndex = 0;
  let m;
  while ((m = TOKEN_RE.exec(line)) !== null) {
    if (m.index > last) {
      out += esc(line.slice(last, m.index));
    }
    const tok = m[0];
    let cls = null;
    if (tok.startsWith(";")) {
      cls = "hl-com";
    } else if (tok.startsWith('"') || tok.startsWith('c"')) {
      cls = tok.includes("borrir.") ? "hl-attr" : "hl-str";
    } else if (tok.startsWith("!")) {
      cls = "hl-attr";
    } else if (tok.startsWith("@")) {
      cls = "hl-sym";
    } else if (tok.startsWith("%")) {
      cls = "hl-reg";
    } else if (tok.endsWith(":")) {
      cls = "hl-lbl";
    } else if (/^-?\d+$/.test(tok)) {
      cls = "hl-num";
    } else if (ATTRS.has(tok)) {
      cls = "hl-attr";
    } else if (TYPES.has(tok)) {
      cls = "hl-typ";
    } else if (KEYWORDS.has(tok)) {
      cls = "hl-kw";
    }
    out += cls ? `<span class="${cls}">${esc(tok)}</span>` : esc(tok);
    last = m.index + tok.length;
  }
  if (last < line.length) {
    out += esc(line.slice(last));
  }
  return out;
}

export function highlightLlvmIr(source, errLines = null, warnLines = null) {
  const lines = source.split("\n");
  return lines
    .map((line, idx) => {
      const ln = idx + 1;
      const html = highlightLine(line) || " ";
      if (errLines && errLines.has(ln)) {
        return `<span class="hl-line hl-line-err">${html}</span>`;
      }
      if (warnLines && warnLines.has(ln)) {
        return `<span class="hl-line hl-line-warn">${html}</span>`;
      }
      return `<span class="hl-line">${html}</span>`;
    })
    .join("\n");
}
