//! Rustc-style diagnostics, JSON serialization, and Graphviz DOT output.

use std::collections::HashMap;

use crate::ast::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecondaryLabel {
    pub span: Span,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub severity: Severity,
    pub function: String,
    pub message: String,
    pub primary_label: String,
    pub span: Span,
    pub secondary: Vec<SecondaryLabel>,
    pub help: Option<String>,
}

/// Summary of a pointer root discovered in a function (used for graph/UI display).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootSummary {
    pub name: String,
    pub kind: String,
    pub line: usize,
    pub final_state: String,
}

/// An ownership/borrow event inside a basic block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnershipEvent {
    pub block: String,
    pub line: usize,
    pub kind: String, // alloc | borrow_shared | borrow_mut | move | free | write | error
    pub root: String,
    pub reg: String,
    pub detail: String,
}

/// A directed CFG edge between basic blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CfgEdge {
    pub from: String,
    pub to: String,
    pub label: Option<String>,
    pub is_back_edge: bool,
}

/// CFG and ownership graph for a single function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionGraph {
    pub name: String,
    pub blocks: Vec<BlockNode>,
    pub edges: Vec<CfgEdge>,
    pub roots: Vec<RootSummary>,
    pub events: Vec<OwnershipEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockNode {
    pub label: String,
    pub start_line: usize,
    pub inst_count: usize,
    pub has_error: bool,
    pub is_exit: bool,
    pub entry_state: Vec<String>,
    pub terminator: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckResult {
    pub file: String,
    pub functions_checked: usize,
    pub instructions_checked: usize,
    pub diagnostics: Vec<Diagnostic>,
    pub graphs: Vec<FunctionGraph>,
}

impl CheckResult {
    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .count()
    }

    pub fn is_ok(&self) -> bool {
        self.error_count() == 0
    }
}

/// Render diagnostics in a rustc-inspired human- and LLM-readable format.
pub fn render_text(result: &CheckResult, color: bool) -> String {
    let mut out = String::new();
    let (red, yellow, blue, bold, reset) = if color {
        (
            "\x1b[1;31m",
            "\x1b[1;33m",
            "\x1b[1;34m",
            "\x1b[1m",
            "\x1b[0m",
        )
    } else {
        ("", "", "", "", "")
    };

    for diag in &result.diagnostics {
        let sev_color = match diag.severity {
            Severity::Error => red,
            Severity::Warning => yellow,
        };
        out.push_str(&format!(
            "{sev_color}{}[{}]{reset}{bold}: {}{reset}\n",
            diag.severity.as_str(),
            diag.code,
            diag.message
        ));
        let line_width = diag
            .secondary
            .iter()
            .map(|s| s.span.line)
            .chain(std::iter::once(diag.span.line))
            .max()
            .unwrap_or(1)
            .to_string()
            .len()
            .max(2);

        let pad = " ".repeat(line_width);
        out.push_str(&format!(
            "{pad}{blue}-->{reset} {}:{}:{} (in {})\n",
            result.file, diag.span.line, diag.span.col, diag.function
        ));
        out.push_str(&format!("{pad} {blue}|{reset}\n"));

        // Print secondary spans that precede the primary span first.
        for sec in &diag.secondary {
            if sec.span.line < diag.span.line {
                render_span_line(
                    &mut out,
                    &sec.span,
                    &sec.message,
                    '-',
                    line_width,
                    blue,
                    blue,
                    reset,
                );
                out.push_str(&format!("{pad} {blue}|{reset}\n"));
            }
        }

        render_span_line(
            &mut out,
            &diag.span,
            &diag.primary_label,
            '^',
            line_width,
            blue,
            sev_color,
            reset,
        );

        for sec in &diag.secondary {
            if sec.span.line >= diag.span.line {
                out.push_str(&format!("{pad} {blue}|{reset}\n"));
                render_span_line(
                    &mut out,
                    &sec.span,
                    &sec.message,
                    '-',
                    line_width,
                    blue,
                    blue,
                    reset,
                );
            }
        }

        out.push_str(&format!("{pad} {blue}|{reset}\n"));
        if let Some(help) = &diag.help {
            out.push_str(&format!("{pad} {blue}={reset} {bold}help{reset}: {help}\n"));
        }
        out.push('\n');
    }

    if result.diagnostics.is_empty() {
        out.push_str(&format!(
            "borrIR: ok ({}: {} functions, {} instructions verified)\n",
            result.file, result.functions_checked, result.instructions_checked
        ));
    } else {
        out.push_str(&format!(
            "borrIR: {} error(s), {} warning(s) in {}\n",
            result.error_count(),
            result.warning_count(),
            result.file
        ));
    }

    out
}

#[allow(clippy::too_many_arguments)]
fn render_span_line(
    out: &mut String,
    span: &Span,
    label: &str,
    marker: char,
    line_width: usize,
    gutter_color: &str,
    mark_color: &str,
    reset: &str,
) {
    let pad = " ".repeat(line_width);
    out.push_str(&format!(
        "{gutter_color}{:>width$} |{reset} {}\n",
        span.line,
        span.text,
        width = line_width
    ));
    let lead = " ".repeat(span.col.saturating_sub(1));
    let carets: String = std::iter::repeat_n(marker, span.len.max(1)).collect();
    out.push_str(&format!(
        "{pad} {gutter_color}|{reset} {lead}{mark_color}{carets} {label}{reset}\n"
    ));
}

/// Emit Graphviz DOT depicting each function's CFG, branch labels, and ownership transitions.
pub fn render_dot(result: &CheckResult) -> String {
    let mut out = String::new();
    out.push_str("digraph borrir {\n");
    out.push_str("  graph [rankdir=TB, bgcolor=\"transparent\", pad=\"0.25\", ranksep=\"0.42\", nodesep=\"0.38\", fontname=\"Helvetica\"];\n");
    out.push_str("  node [shape=box, style=\"rounded,filled\", fontname=\"Courier\", fontsize=10, margin=\"0.20,0.10\"];\n");
    out.push_str("  edge [arrowsize=0.7, fontname=\"Helvetica\", fontsize=9, color=\"#6a6a6a\", fontcolor=\"#6a6a6a\"];\n");

    for (fi, g) in result.graphs.iter().enumerate() {
        out.push_str(&format!("  subgraph cluster_{fi} {{\n"));
        out.push_str(&format!(
            "    label=\"{}\"; style=\"rounded,dashed\"; color=\"#9a9a9a\"; fontname=\"Courier\"; fontsize=11; margin=\"14\";\n",
            escape_dot(&g.name)
        ));

        for (bi, blk) in g.blocks.iter().enumerate() {
            let id = format!("f{fi}_b{bi}");
            let mut lines = vec![format!("{}: ({} inst)", blk.label, blk.inst_count)];
            if !blk.entry_state.is_empty() {
                lines.push(truncate_label(
                    &format!("in: {}", blk.entry_state.join(", ")),
                    36,
                ));
            }
            for ev in g.events.iter().filter(|e| e.block == blk.label) {
                lines.push(truncate_label(&format!("L{}: {}", ev.line, ev.detail), 36));
            }
            if let Some(term) = &blk.terminator {
                lines.push(truncate_label(&format!("-> {term}"), 36));
            }
            let (fill, border, penwidth) = if blk.has_error {
                ("#fde8e8", "#c94f4f", "1.8")
            } else if blk.is_exit {
                ("#e8f5e9", "#26733b", "1.3")
            } else {
                ("#eef2ff", "#4f6bed", "1.2")
            };
            out.push_str(&format!(
                "    {id} [label=\"{}\", fillcolor=\"{fill}\", color=\"{border}\", penwidth={penwidth}];\n",
                escape_dot(&(lines.join("\\l") + "\\l"))
            ));
        }

        let block_ids: HashMap<&str, usize> = g
            .blocks
            .iter()
            .enumerate()
            .map(|(bi, b)| (b.label.as_str(), bi))
            .collect();
        for edge in &g.edges {
            let (Some(&from), Some(&to)) = (
                block_ids.get(edge.from.as_str()),
                block_ids.get(edge.to.as_str()),
            ) else {
                continue;
            };
            let f = format!("f{fi}_b{from}");
            let t = format!("f{fi}_b{to}");
            let mut attrs = Vec::new();
            if let Some(lbl) = &edge.label {
                attrs.push(format!("label=\" {}\"", escape_dot(lbl)));
            }
            if edge.is_back_edge {
                attrs.push("style=dashed".to_string());
                attrs.push("color=\"#4f6bed\"".to_string());
                attrs.push("fontcolor=\"#4f6bed\"".to_string());
                attrs.push("constraint=false".to_string());
            } else if edge.label.as_deref() == Some("true") {
                attrs.push("color=\"#26733b\"".to_string());
                attrs.push("fontcolor=\"#26733b\"".to_string());
            } else if edge.label.as_deref() == Some("false") {
                attrs.push("color=\"#b37400\"".to_string());
                attrs.push("fontcolor=\"#b37400\"".to_string());
            }
            if attrs.is_empty() {
                out.push_str(&format!("    {f} -> {t};\n"));
            } else {
                out.push_str(&format!("    {f} -> {t} [{}];\n", attrs.join(", ")));
            }
        }

        out.push_str("  }\n");
    }

    out.push_str("}\n");
    out
}

fn truncate_label(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(3)).collect();
        out.push_str("...");
        out
    }
}

fn escape_dot(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace("\\\\l", "\\l")
}

/// Hand-rolled zero-dependency JSON serializer for CLI `--format json` and WASM bridge.
pub fn render_json(result: &CheckResult) -> String {
    let mut out = String::with_capacity(1024);
    out.push('{');
    push_kv_str(&mut out, "file", &result.file, false);
    push_kv_bool(&mut out, "ok", result.is_ok(), true);
    push_kv_usize(
        &mut out,
        "functions_checked",
        result.functions_checked,
        true,
    );
    push_kv_usize(
        &mut out,
        "instructions_checked",
        result.instructions_checked,
        true,
    );
    push_kv_usize(&mut out, "error_count", result.error_count(), true);
    push_kv_usize(&mut out, "warning_count", result.warning_count(), true);

    out.push_str(",\"text\":");
    push_json_str(&mut out, &render_text(result, false));

    out.push_str(",\"dot\":");
    push_json_str(&mut out, &render_dot(result));

    out.push_str(",\"diagnostics\":[");
    for (idx, d) in result.diagnostics.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push('{');
        push_kv_str(&mut out, "code", d.code, false);
        push_kv_str(&mut out, "severity", d.severity.as_str(), true);
        push_kv_str(&mut out, "function", &d.function, true);
        push_kv_str(&mut out, "message", &d.message, true);
        push_kv_str(&mut out, "primary_label", &d.primary_label, true);
        out.push_str(",\"span\":");
        push_span_json(&mut out, &d.span);
        out.push_str(",\"secondary\":[");
        for (si, s) in d.secondary.iter().enumerate() {
            if si > 0 {
                out.push(',');
            }
            out.push('{');
            push_kv_str(&mut out, "message", &s.message, false);
            out.push_str(",\"span\":");
            push_span_json(&mut out, &s.span);
            out.push('}');
        }
        out.push(']');
        if let Some(h) = &d.help {
            push_kv_str(&mut out, "help", h, true);
        } else {
            out.push_str(",\"help\":null");
        }
        out.push('}');
    }
    out.push(']');

    out.push_str(",\"graphs\":[");
    for (gi, g) in result.graphs.iter().enumerate() {
        if gi > 0 {
            out.push(',');
        }
        out.push('{');
        push_kv_str(&mut out, "name", &g.name, false);
        out.push_str(",\"blocks\":[");
        for (bi, b) in g.blocks.iter().enumerate() {
            if bi > 0 {
                out.push(',');
            }
            out.push('{');
            push_kv_str(&mut out, "label", &b.label, false);
            push_kv_usize(&mut out, "start_line", b.start_line, true);
            push_kv_usize(&mut out, "inst_count", b.inst_count, true);
            push_kv_bool(&mut out, "has_error", b.has_error, true);
            push_kv_bool(&mut out, "is_exit", b.is_exit, true);
            out.push('}');
        }
        out.push_str("],\"edges\":[");
        for (ei, e) in g.edges.iter().enumerate() {
            if ei > 0 {
                out.push(',');
            }
            out.push('{');
            push_kv_str(&mut out, "from", &e.from, false);
            push_kv_str(&mut out, "to", &e.to, true);
            if let Some(lbl) = &e.label {
                push_kv_str(&mut out, "label", lbl, true);
            } else {
                out.push_str(",\"label\":null");
            }
            push_kv_bool(&mut out, "is_back_edge", e.is_back_edge, true);
            out.push('}');
        }
        out.push_str("],\"roots\":[");
        for (ri, r) in g.roots.iter().enumerate() {
            if ri > 0 {
                out.push(',');
            }
            out.push('{');
            push_kv_str(&mut out, "name", &r.name, false);
            push_kv_str(&mut out, "kind", &r.kind, true);
            push_kv_usize(&mut out, "line", r.line, true);
            push_kv_str(&mut out, "final_state", &r.final_state, true);
            out.push('}');
        }
        out.push_str("],\"events\":[");
        for (evi, ev) in g.events.iter().enumerate() {
            if evi > 0 {
                out.push(',');
            }
            out.push('{');
            push_kv_str(&mut out, "block", &ev.block, false);
            push_kv_usize(&mut out, "line", ev.line, true);
            push_kv_str(&mut out, "kind", &ev.kind, true);
            push_kv_str(&mut out, "root", &ev.root, true);
            push_kv_str(&mut out, "reg", &ev.reg, true);
            push_kv_str(&mut out, "detail", &ev.detail, true);
            out.push('}');
        }
        out.push_str("]}");
    }
    out.push_str("]}");
    out
}

fn push_span_json(out: &mut String, span: &Span) {
    out.push('{');
    push_kv_usize(out, "line", span.line, false);
    push_kv_usize(out, "col", span.col, true);
    push_kv_usize(out, "len", span.len, true);
    push_kv_str(out, "text", &span.text, true);
    out.push('}');
}

fn push_kv_str(out: &mut String, k: &str, v: &str, comma: bool) {
    if comma {
        out.push(',');
    }
    push_json_str(out, k);
    out.push(':');
    push_json_str(out, v);
}

fn push_kv_usize(out: &mut String, k: &str, v: usize, comma: bool) {
    if comma {
        out.push(',');
    }
    push_json_str(out, k);
    out.push(':');
    out.push_str(&v.to_string());
}

fn push_kv_bool(out: &mut String, k: &str, v: bool, comma: bool) {
    if comma {
        out.push(',');
    }
    push_json_str(out, k);
    out.push(':');
    out.push_str(if v { "true" } else { "false" });
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
