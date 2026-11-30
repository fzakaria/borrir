//! Affine ownership, borrow checking, and Non-Lexical Lifetimes (NLL) over LLVM IR CFGs.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use crate::ast::{Function, FunctionDecl, InstKind, Instruction, Module, PtrAttrs, Span};
use crate::diag::{
    BlockNode, CfgEdge, CheckResult, Diagnostic, FunctionGraph, OwnershipEvent, RootSummary,
    SecondaryLabel, Severity,
};

#[derive(Debug, Clone, Default)]
pub struct CheckOptions {
    /// Treat warnings (e.g. `inttoptr`) as errors.
    pub deny_warnings: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RootKind {
    StackAlloca,
    HeapAlloc,
    ParamOwned,
    ParamMut,
    ParamShared,
    GlobalConst,
    GlobalMut,
}

impl RootKind {
    fn label(&self) -> &'static str {
        match self {
            RootKind::StackAlloca => "stack alloca",
            RootKind::HeapAlloc => "owned heap allocation",
            RootKind::ParamOwned => "owned parameter",
            RootKind::ParamMut => "mutable borrow (&mut)",
            RootKind::ParamShared => "shared borrow (&)",
            RootKind::GlobalConst => "immutable global",
            RootKind::GlobalMut => "mutable global",
        }
    }

    fn is_readonly(&self) -> bool {
        matches!(self, RootKind::ParamShared | RootKind::GlobalConst)
    }

    fn requires_drop(&self) -> bool {
        matches!(self, RootKind::HeapAlloc | RootKind::ParamOwned)
    }
}

#[derive(Debug, Clone)]
struct RootInfo {
    name: String,
    kind: RootKind,
    span: Span,
}

/// Abstract ownership state of a pointer root at a given program point.
#[derive(Debug, Clone, PartialEq, Eq)]
enum OwnState {
    Live,
    Moved { at: Span, by: String },
    Freed { at: Span, by: String },
    MaybeMoved { at: Span, by: String },
    MaybeFreed { at: Span, by: String },
}

impl OwnState {
    fn label(&self) -> &'static str {
        match self {
            OwnState::Live => "live",
            OwnState::Moved { .. } => "moved",
            OwnState::Freed { .. } => "freed",
            OwnState::MaybeMoved { .. } => "maybe-moved",
            OwnState::MaybeFreed { .. } => "maybe-freed",
        }
    }

    fn join(a: &OwnState, b: &OwnState) -> OwnState {
        use OwnState::*;
        match (a, b) {
            (Live, Live) => Live,
            (Moved { at, by }, Moved { .. }) => Moved {
                at: at.clone(),
                by: by.clone(),
            },
            (Freed { at, by }, Freed { .. }) => Freed {
                at: at.clone(),
                by: by.clone(),
            },
            (Live, Moved { at, by })
            | (Moved { at, by }, Live)
            | (Live, MaybeMoved { at, by })
            | (MaybeMoved { at, by }, Live)
            | (MaybeMoved { at, by }, Moved { .. })
            | (Moved { at, by }, MaybeMoved { .. })
            | (MaybeMoved { at, by }, MaybeMoved { .. }) => MaybeMoved {
                at: at.clone(),
                by: by.clone(),
            },
            (Live, Freed { at, by })
            | (Freed { at, by }, Live)
            | (Live, MaybeFreed { at, by })
            | (MaybeFreed { at, by }, Live)
            | (MaybeFreed { at, by }, Freed { .. })
            | (Freed { at, by }, MaybeFreed { .. })
            | (MaybeFreed { at, by }, MaybeFreed { .. }) => MaybeFreed {
                at: at.clone(),
                by: by.clone(),
            },
            (Freed { at, by }, Moved { .. })
            | (Moved { .. }, Freed { at, by })
            | (Freed { at, by }, MaybeMoved { .. })
            | (MaybeMoved { .. }, Freed { at, by })
            | (MaybeFreed { at, by }, _)
            | (_, MaybeFreed { at, by }) => MaybeFreed {
                at: at.clone(),
                by: by.clone(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Provenance {
    roots: BTreeSet<String>,
    readonly: bool,
    /// Constant GEP offset signature if known (e.g. `0,1`), used to allow disjoint struct fields.
    field_path: Option<String>,
}

impl Provenance {
    fn single(root: String, readonly: bool) -> Self {
        let mut roots = BTreeSet::new();
        roots.insert(root);
        Self {
            roots,
            readonly,
            field_path: None,
        }
    }

    fn merged(a: &Provenance, b: &Provenance) -> Self {
        let mut roots = a.roots.clone();
        roots.extend(b.roots.iter().cloned());
        Self {
            roots,
            readonly: a.readonly || b.readonly,
            field_path: if a.field_path == b.field_path {
                a.field_path.clone()
            } else {
                None
            },
        }
    }
}

#[derive(Debug, Clone)]
struct Loan {
    borrower: String,
    root: String,
    is_mut: bool,
    field_path: Option<String>,
    created_at: Span,
}

#[derive(Debug, Clone, Default)]
struct CalleeSummary {
    ret_is_alloc: bool,
    frees_param: Option<usize>,
    param_attrs: Vec<PtrAttrs>,
}

pub fn check_parsed_module(file: &str, module: &Module, opts: &CheckOptions) -> CheckResult {
    let callees = build_callee_table(module);
    let globals: HashMap<String, bool> = module
        .globals
        .iter()
        .map(|g| (g.name.clone(), g.is_constant))
        .collect();

    let mut diagnostics = Vec::new();
    let mut graphs = Vec::new();
    let mut instructions_checked = 0usize;

    for func in &module.functions {
        instructions_checked += func
            .blocks
            .iter()
            .map(|b| b.instructions.len())
            .sum::<usize>();
        let (f_diags, f_graph) = check_function(func, &callees, &globals, opts);
        diagnostics.extend(f_diags);
        graphs.push(f_graph);
    }

    CheckResult {
        file: file.to_string(),
        functions_checked: module.functions.len(),
        instructions_checked,
        diagnostics,
        graphs,
    }
}

fn build_callee_table(module: &Module) -> HashMap<String, CalleeSummary> {
    let mut table = HashMap::new();

    // Known built-in allocators / deallocators (C and pure-IR `libir`).
    for alloc_name in [
        "@libir_alloc",
        "@sys_mmap",
        "@malloc",
        "@calloc",
        "@aligned_alloc",
    ] {
        table.insert(
            alloc_name.to_string(),
            CalleeSummary {
                ret_is_alloc: true,
                frees_param: None,
                param_attrs: Vec::new(),
            },
        );
    }
    for free_name in ["@libir_free", "@free", "@sys_munmap"] {
        table.insert(
            free_name.to_string(),
            CalleeSummary {
                ret_is_alloc: false,
                frees_param: Some(0),
                param_attrs: vec![PtrAttrs {
                    frees: true,
                    moves: true,
                    ..Default::default()
                }],
            },
        );
    }

    let register = |table: &mut HashMap<String, CalleeSummary>, decl: &FunctionDecl| {
        let existing = table.get(&decl.name).cloned().unwrap_or_default();
        let ret_is_alloc = existing.ret_is_alloc
            || (decl.ret_is_ptr
                && (decl.ret_attrs.allocs || decl.ret_attrs.owned || decl.ret_attrs.noalias));
        let frees_param = existing
            .frees_param
            .or_else(|| decl.params.iter().position(|p| p.attrs.frees));
        let param_attrs = decl.params.iter().map(|p| p.attrs.clone()).collect();
        table.insert(
            decl.name.clone(),
            CalleeSummary {
                ret_is_alloc,
                frees_param,
                param_attrs,
            },
        );
    };

    for d in &module.decls {
        register(&mut table, d);
    }
    for f in &module.functions {
        let decl = FunctionDecl {
            name: f.name.clone(),
            ret_is_ptr: f.ret_is_ptr,
            ret_attrs: f.ret_attrs.clone(),
            params: f.params.clone(),
            span: f.span.clone(),
        };
        register(&mut table, &decl);
    }

    table
}

fn check_function(
    func: &Function,
    callees: &HashMap<String, CalleeSummary>,
    globals: &HashMap<String, bool>,
    opts: &CheckOptions,
) -> (Vec<Diagnostic>, FunctionGraph) {
    let mut diagnostics = Vec::new();
    let mut events = Vec::new();
    let mut error_blocks: HashSet<String> = HashSet::new();

    // Skip borrow checking for functions explicitly marked `!borrir.unsafe` (e.g. raw syscall wrappers).
    if func.fn_attrs.unsafe_ok {
        let blocks = func
            .blocks
            .iter()
            .map(|b| BlockNode {
                label: b.label.clone(),
                start_line: b.span.line,
                inst_count: b.instructions.len(),
                has_error: false,
                is_exit: b
                    .instructions
                    .last()
                    .map(|i| matches!(i.kind, InstKind::Ret { .. }))
                    .unwrap_or(false),
                entry_state: Vec::new(),
                terminator: b.instructions.last().and_then(|i| i.terminator_summary()),
            })
            .collect();
        let edges = collect_cfg_edges(func);
        return (
            diagnostics,
            FunctionGraph {
                name: func.name.clone(),
                blocks,
                edges,
                roots: Vec::new(),
                events,
            },
        );
    }

    // 1. Build CFG index & edges.
    let block_index: HashMap<String, usize> = func
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.clone(), i))
        .collect();
    let edges = collect_cfg_edges(func);
    let mut succs: Vec<Vec<usize>> = vec![Vec::new(); func.blocks.len()];
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); func.blocks.len()];
    for edge in &edges {
        if let (Some(&fi), Some(&ti)) = (block_index.get(&edge.from), block_index.get(&edge.to)) {
            succs[fi].push(ti);
            preds[ti].push(fi);
        }
    }

    // 2. Compute SSA backward liveness per instruction (for Non-Lexical Lifetimes!).
    let live_after = compute_liveness(func, &succs);

    // 3. Register pointer roots and static provenance (SSA form makes provenance flow-insensitive!).
    let mut roots: BTreeMap<String, RootInfo> = BTreeMap::new();
    let mut prov: HashMap<String, Provenance> = HashMap::new();
    // BTreeMap keeps loan iteration order stable across runs (diagnostics must be deterministic).
    let mut loans_by_reg: BTreeMap<String, Loan> = BTreeMap::new();
    let mut use_spans: HashMap<String, Span> = HashMap::new();

    for (gname, &is_const) in globals {
        let kind = if is_const {
            RootKind::GlobalConst
        } else {
            RootKind::GlobalMut
        };
        roots.insert(
            gname.clone(),
            RootInfo {
                name: gname.clone(),
                kind,
                span: func.span.clone(),
            },
        );
        prov.insert(gname.clone(), Provenance::single(gname.clone(), is_const));
    }

    for param in &func.params {
        if param.is_ptr {
            let kind = if param.attrs.owned {
                RootKind::ParamOwned
            } else if param.attrs.readonly || param.attrs.shared {
                RootKind::ParamShared
            } else {
                RootKind::ParamMut
            };
            roots.insert(
                param.name.clone(),
                RootInfo {
                    name: param.name.clone(),
                    kind,
                    span: param.span.clone(),
                },
            );
            prov.insert(
                param.name.clone(),
                Provenance::single(param.name.clone(), kind.is_readonly()),
            );
        }
    }

    // Pre-scan definitions and uses so provenance handles forward/back-edge phis cleanly.
    for blk in &func.blocks {
        for inst in &blk.instructions {
            for u in inst.used_values() {
                use_spans.insert(u.to_string(), inst.span.clone());
            }
            match &inst.kind {
                InstKind::Alloca { .. } => {
                    if let Some(res) = &inst.result {
                        roots.insert(
                            res.clone(),
                            RootInfo {
                                name: res.clone(),
                                kind: RootKind::StackAlloca,
                                span: inst.span.clone(),
                            },
                        );
                        prov.insert(res.clone(), Provenance::single(res.clone(), false));
                        events.push(OwnershipEvent {
                            block: blk.label.clone(),
                            line: inst.span.line,
                            kind: "alloc".to_string(),
                            root: res.clone(),
                            reg: res.clone(),
                            detail: format!("{res} = alloca (stack)"),
                        });
                    }
                }
                InstKind::Call {
                    callee,
                    ret_is_ptr,
                    ret_attrs,
                    attrs,
                    ..
                } => {
                    if let Some(res) = &inst.result {
                        let summary = callees.get(callee);
                        let is_alloc = (*ret_is_ptr
                            && (ret_attrs.allocs || ret_attrs.owned || ret_attrs.noalias))
                            || attrs.allocs
                            || attrs.owned
                            || summary.map(|s| s.ret_is_alloc).unwrap_or(false);
                        if is_alloc {
                            roots.insert(
                                res.clone(),
                                RootInfo {
                                    name: res.clone(),
                                    kind: RootKind::HeapAlloc,
                                    span: inst.span.clone(),
                                },
                            );
                            prov.insert(res.clone(), Provenance::single(res.clone(), false));
                            events.push(OwnershipEvent {
                                block: blk.label.clone(),
                                line: inst.span.line,
                                kind: "alloc".to_string(),
                                root: res.clone(),
                                reg: res.clone(),
                                detail: format!("{res} = {callee} (heap)"),
                            });
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // A stack slot that ever receives exactly one pointer value carries that value's
    // provenance back out of `load` (single-assignment slot). Slots reused for several
    // different pointers are ambiguous and stay untracked rather than guessed.
    // ponytail: no points-to analysis; multi-value slots are simply not followed.
    let mut slot_value: HashMap<String, Option<String>> = HashMap::new();
    for blk in &func.blocks {
        for inst in &blk.instructions {
            if let InstKind::Store {
                val,
                val_is_ptr: true,
                ptr,
            } = &inst.kind
            {
                let entry = slot_value
                    .entry(ptr.clone())
                    .or_insert_with(|| Some(val.clone()));
                if entry.as_deref() != Some(val.as_str()) {
                    *entry = None;
                }
            }
        }
    }

    // Propagate derived provenance to a fixed point (handles GEP, bitcast, select, phi).
    // A chain of dependencies can be as deep as the instruction count (e.g. a long chain of
    // loop-carried `phi`s), so bound the iteration by program size instead of a fixed 8.
    let n_insts: usize = func
        .blocks
        .iter()
        .map(|b| b.instructions.len())
        .sum::<usize>();
    for _ in 0..(2 * n_insts + 2) {
        let mut changed = false;
        for blk in &func.blocks {
            for inst in &blk.instructions {
                let Some(res) = &inst.result else { continue };
                let derived = match &inst.kind {
                    InstKind::Load {
                        ptr,
                        loads_ptr: true,
                    } => {
                        let is_stack_slot = roots
                            .get(ptr)
                            .map(|ri| ri.kind == RootKind::StackAlloca)
                            .unwrap_or(false);
                        match slot_value.get(ptr) {
                            Some(Some(v)) if is_stack_slot => prov.get(v).cloned(),
                            _ => None,
                        }
                    }
                    InstKind::GetElementPtr { base, indices } => prov.get(base).map(|p| {
                        let mut np = p.clone();
                        if inst.meta.shared || inst.meta.readonly {
                            np.readonly = true;
                        }
                        let const_path = constant_index_path(indices);
                        np.field_path = match (&p.field_path, const_path) {
                            (Some(a), Some(b)) => Some(format!("{a}.{b}")),
                            (None, Some(b)) => Some(b),
                            _ => None,
                        };
                        np
                    }),
                    InstKind::BitCast {
                        src, dst_is_ptr, ..
                    } if *dst_is_ptr => prov.get(src).cloned(),
                    InstKind::Select {
                        true_val,
                        false_val,
                        is_ptr,
                        ..
                    } if *is_ptr => match (prov.get(true_val), prov.get(false_val)) {
                        (Some(a), Some(b)) => Some(Provenance::merged(a, b)),
                        (Some(a), None) => Some(a.clone()),
                        (None, Some(b)) => Some(b.clone()),
                        (None, None) => None,
                    },
                    InstKind::Phi { is_ptr, incoming } if *is_ptr => {
                        let mut acc: Option<Provenance> = None;
                        for (val, _) in incoming {
                            if let Some(p) = prov.get(val) {
                                acc = Some(match acc {
                                    None => p.clone(),
                                    Some(prev) => Provenance::merged(&prev, p),
                                });
                            }
                        }
                        acc
                    }
                    _ => None,
                };
                if let Some(new_p) = derived
                    && prov.get(res) != Some(&new_p)
                {
                    prov.insert(res.clone(), new_p);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }

    // Identify which derived registers are written to (so we know whether a GEP is a mutable borrow vs shared borrow).
    let mut mutated_regs: HashSet<String> = HashSet::new();
    for blk in &func.blocks {
        for inst in &blk.instructions {
            match &inst.kind {
                InstKind::Store { ptr, .. } => {
                    mutated_regs.insert(ptr.clone());
                }
                InstKind::Call {
                    callee,
                    is_asm,
                    args,
                    ..
                } => {
                    let summary = callees.get(callee);
                    for (idx, arg) in args.iter().enumerate() {
                        if !arg.is_ptr {
                            continue;
                        }
                        let is_ro = arg.attrs.readonly
                            || arg.attrs.shared
                            || summary
                                .and_then(|s| s.param_attrs.get(idx))
                                .map(|pa| pa.readonly || pa.shared)
                                .unwrap_or(false)
                            || (callee.starts_with("@llvm.memcpy") && idx == 1)
                            || (callee.starts_with("@llvm.memmove") && idx == 1);
                        if !is_ro && !*is_asm {
                            mutated_regs.insert(arg.value.clone());
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // Build loan entries for derived borrows (GEP / bitcast). A `phi`/`select` copy of a
    // pointer is a second owner, not a borrow, so it is deliberately not a loan (that model
    // would report clang's pointer-copy-through-phi code as aliasing violations).
    for blk in &func.blocks {
        for inst in &blk.instructions {
            if let Some(res) = &inst.result
                && matches!(
                    inst.kind,
                    InstKind::GetElementPtr { .. }
                        | InstKind::BitCast {
                            dst_is_ptr: true,
                            ..
                        }
                )
                && let Some(p) = prov.get(res)
                && p.roots.len() == 1
            {
                let root = p.roots.iter().next().unwrap().clone();
                if root != *res {
                    let is_mut = (mutated_regs.contains(res) || inst.meta.mutable) && !p.readonly;
                    loans_by_reg.insert(
                        res.clone(),
                        Loan {
                            borrower: res.clone(),
                            root: root.clone(),
                            is_mut,
                            field_path: p.field_path.clone(),
                            created_at: inst.span.clone(),
                        },
                    );
                }
            }
        }
    }

    // Roots whose pointer is stored into memory this frame does not own (unknown provenance,
    // heap, or a caller-visible pointer). Ownership left with that memory, so these roots are
    // no longer leaks here. ponytail: only single-assignment stack slots are followed back out
    // of `load`, so a pointer stashed in multi-value memory is dropped from leak tracking.
    let mut escaped_roots: HashSet<String> = HashSet::new();
    for blk in &func.blocks {
        for inst in &blk.instructions {
            if let InstKind::Store {
                val,
                val_is_ptr: true,
                ptr,
            } = &inst.kind
            {
                let dest_escapes = store_dest_escapes(&prov, &roots, ptr);
                if dest_escapes && let Some(vp) = prov.get(val) {
                    for r in &vp.roots {
                        if roots
                            .get(r)
                            .map(|ri| ri.kind.requires_drop())
                            .unwrap_or(false)
                        {
                            escaped_roots.insert(r.clone());
                        }
                    }
                }
            }
        }
    }

    // 4. Forward CFG dataflow analysis for ownership state of every root.
    let mut init_state: BTreeMap<String, OwnState> = BTreeMap::new();
    for name in roots.keys() {
        init_state.insert(name.clone(), OwnState::Live);
    }

    let nblocks = func.blocks.len();
    let mut in_states: Vec<Option<BTreeMap<String, OwnState>>> = vec![None; nblocks];
    let mut out_states: Vec<Option<BTreeMap<String, OwnState>>> = vec![None; nblocks];

    if nblocks > 0 {
        in_states[0] = Some(init_state.clone());
        let mut worklist: VecDeque<usize> = VecDeque::new();
        worklist.push_back(0);

        let mut iter_guard = 0usize;
        while let Some(bi) = worklist.pop_front() {
            iter_guard += 1;
            if iter_guard > nblocks * 32 + 64 {
                break;
            }
            let Some(mut state) = in_states[bi].clone() else {
                continue;
            };
            for inst in &func.blocks[bi].instructions {
                transfer_ownership_only(inst, &prov, callees, &mut state);
            }
            if out_states[bi].as_ref() != Some(&state) {
                out_states[bi] = Some(state.clone());
                for &si in &succs[bi] {
                    let merged = match &in_states[si] {
                        None => state.clone(),
                        Some(existing) => join_state_maps(existing, &state),
                    };
                    if in_states[si].as_ref() != Some(&merged) {
                        in_states[si] = Some(merged);
                        worklist.push_back(si);
                    }
                }
            }
        }
    }

    // 5. Diagnostic verification pass using converged CFG entry states + NLL liveness!
    // One instruction is reported once per (code, label): several roots of the same pointer
    // (e.g. a `phi` merging two allocations) are one error, but two allocations leaking at the
    // same `ret` carry distinct labels and are both reported. The message is deliberately not
    // part of the key — it names the register/root and would split one error per root.
    let mut seen_diags: HashSet<(usize, &'static str, String)> = HashSet::new();
    let mut error_events: Vec<OwnershipEvent> = Vec::new();
    let mut push_diag = |diag: Diagnostic, blk_label: &str| {
        let key = (diag.span.line, diag.code, diag.primary_label.clone());
        if seen_diags.insert(key) {
            if diag.severity == Severity::Error {
                error_blocks.insert(blk_label.to_string());
                error_events.push(OwnershipEvent {
                    block: blk_label.to_string(),
                    line: diag.span.line,
                    kind: "error".to_string(),
                    root: String::new(),
                    reg: diag.code.to_string(),
                    detail: format!("{}: {}", diag.code, diag.primary_label),
                });
            }
            diagnostics.push(diag);
        }
    };

    for (bi, blk) in func.blocks.iter().enumerate() {
        let mut state = in_states[bi].clone().unwrap_or_else(|| init_state.clone());

        for (ii, inst) in blk.instructions.iter().enumerate() {
            if inst.meta.unsafe_ok {
                transfer_ownership_only(inst, &prov, callees, &mut state);
                continue;
            }

            let live_set = &live_after[bi][ii];
            // A loan is active exactly while its borrower is live (Non-Lexical Lifetimes!).
            // Derived from liveness rather than a per-block list, so a borrow stays active
            // across block boundaries instead of being forgotten at each label.
            let active_loans: Vec<Loan> = loans_by_reg
                .values()
                .filter(|loan| live_set.contains(&loan.borrower) || inst_uses(inst, &loan.borrower))
                .cloned()
                .collect();

            match &inst.kind {
                InstKind::IntToPtr { .. } => {
                    let sev = if opts.deny_warnings {
                        Severity::Error
                    } else {
                        Severity::Warning
                    };
                    push_diag(
                        Diagnostic {
                            code: "W0001",
                            severity: sev,
                            function: func.name.clone(),
                            message: "pointer provenance lost via `inttoptr`".to_string(),
                            primary_label: "untracked pointer synthesized from integer".to_string(),
                            span: inst.span.clone(),
                            secondary: Vec::new(),
                            help: Some(
                                "prefer `getelementptr` on an existing pointer root, or annotate the instruction with `!borrir.unsafe`"
                                    .to_string(),
                            ),
                        },
                        &blk.label,
                    );
                }
                InstKind::Load { ptr, .. } => {
                    check_ptr_readable(
                        ptr,
                        &inst.span,
                        func,
                        &prov,
                        &state,
                        &blk.label,
                        &mut push_diag,
                    );
                }
                InstKind::Store {
                    val,
                    val_is_ptr,
                    ptr,
                } => {
                    // Storing a pointer reads it: catch use-after-move/-free of the value itself.
                    if *val_is_ptr {
                        check_ptr_readable(
                            val,
                            &inst.span,
                            func,
                            &prov,
                            &state,
                            &blk.label,
                            &mut push_diag,
                        );
                    }

                    // Check destination pointer is live and writable.
                    check_ptr_writable(
                        ptr,
                        &inst.span,
                        func,
                        &prov,
                        &roots,
                        &state,
                        &active_loans,
                        &use_spans,
                        &blk.label,
                        &mut push_diag,
                    );

                    // Check if storing a local stack `alloca` pointer into an escaping location
                    // (caller-visible pointer, heap, global, or memory we cannot attribute).
                    if *val_is_ptr {
                        let stores_stack = prov.get(val).and_then(|vp| {
                            vp.roots.iter().find(|r| {
                                roots
                                    .get(*r)
                                    .map(|ri| ri.kind == RootKind::StackAlloca)
                                    .unwrap_or(false)
                            })
                        });
                        let dest_escapes = store_dest_escapes(&prov, &roots, ptr);
                        if let Some(stack_root) = stores_stack
                            && dest_escapes
                        {
                            let alloc_span = roots[stack_root].span.clone();
                            push_diag(
                                Diagnostic {
                                    code: "E0005",
                                    severity: Severity::Error,
                                    function: func.name.clone(),
                                    message: format!(
                                        "stack pointer `{val}` escapes current function via store into `{ptr}`"
                                    ),
                                    primary_label: "local stack address stored into escaping memory"
                                        .to_string(),
                                    span: inst.span.clone(),
                                    secondary: vec![SecondaryLabel {
                                        span: alloc_span,
                                        message: format!(
                                            "`{stack_root}` allocated on stack here (invalid after `ret`)"
                                        ),
                                    }],
                                    help: Some(
                                        "allocate with `@libir_alloc` if the value must outlive this stack frame"
                                            .to_string(),
                                    ),
                                },
                                &blk.label,
                            );
                        }
                    }
                }
                InstKind::GetElementPtr { base, .. } => {
                    check_ptr_readable(
                        base,
                        &inst.span,
                        func,
                        &prov,
                        &state,
                        &blk.label,
                        &mut push_diag,
                    );
                    if let Some(res) = &inst.result
                        && let Some(loan) = loans_by_reg.get(res)
                    {
                        // Check against active loans on the same root!
                        if let Some(conflict) = find_conflicting_loan(&active_loans, loan) {
                            let use_sp = use_spans
                                .get(&conflict.borrower)
                                .cloned()
                                .unwrap_or_else(|| conflict.created_at.clone());
                            push_diag(
                                Diagnostic {
                                    code: "E0003",
                                    severity: Severity::Error,
                                    function: func.name.clone(),
                                    message: format!(
                                        "cannot borrow `{}` as {} because it is already borrowed as {}",
                                        loan.root,
                                        if loan.is_mut { "mutable" } else { "immutable" },
                                        if conflict.is_mut { "mutable" } else { "immutable" }
                                    ),
                                    primary_label: format!(
                                        "conflicting {} borrow `{res}` created here",
                                        if loan.is_mut { "mutable" } else { "shared" }
                                    ),
                                    span: inst.span.clone(),
                                    secondary: vec![
                                        SecondaryLabel {
                                            span: conflict.created_at.clone(),
                                            message: format!(
                                                "prior borrow `{}` created here",
                                                conflict.borrower
                                            ),
                                        },
                                        SecondaryLabel {
                                            span: use_sp,
                                            message: format!(
                                                "prior borrow `{}` still live here",
                                                conflict.borrower
                                            ),
                                        },
                                    ],
                                    help: Some(
                                        "finish using the first borrow before creating an overlapping mutable borrow"
                                            .to_string(),
                                    ),
                                },
                                &blk.label,
                            );
                        }
                        if live_set.contains(res) {
                            events.push(OwnershipEvent {
                                block: blk.label.clone(),
                                line: inst.span.line,
                                kind: if loan.is_mut {
                                    "borrow_mut"
                                } else {
                                    "borrow_shared"
                                }
                                .to_string(),
                                root: loan.root.clone(),
                                reg: res.clone(),
                                detail: format!(
                                    "{res} borrows {} ({})",
                                    loan.root,
                                    if loan.is_mut { "&mut" } else { "&" }
                                ),
                            });
                        }
                    }
                }
                InstKind::Call {
                    callee,
                    is_asm,
                    args,
                    attrs,
                    ..
                } => {
                    let summary = callees.get(callee);
                    // 5a. Check each pointer argument for validity + mutability + active loans.
                    let mut arg_uses: Vec<(usize, String, bool, BTreeSet<String>, Option<String>)> =
                        Vec::new();

                    for (idx, arg) in args.iter().enumerate() {
                        if !arg.is_ptr {
                            continue;
                        }
                        let param_attr = summary.and_then(|s| s.param_attrs.get(idx));
                        let is_free = summary.and_then(|s| s.frees_param) == Some(idx)
                            || arg.attrs.frees
                            || attrs.frees
                            || param_attr.map(|p| p.frees).unwrap_or(false);
                        let is_move = is_free
                            || arg.attrs.moves
                            || arg.attrs.owned
                            || (attrs.moves && idx == 0)
                            || param_attr.map(|p| p.moves || p.owned).unwrap_or(false);
                        let is_readonly = !is_move
                            && (arg.attrs.readonly
                                || arg.attrs.shared
                                || param_attr.map(|p| p.readonly || p.shared).unwrap_or(false)
                                || (callee.starts_with("@llvm.memcpy") && idx == 1)
                                || (callee.starts_with("@llvm.memmove") && idx == 1)
                                || *is_asm);

                        if is_free {
                            check_ptr_freeable(
                                &arg.value,
                                callee,
                                &inst.span,
                                func,
                                &prov,
                                &state,
                                &active_loans,
                                &use_spans,
                                &blk.label,
                                &mut push_diag,
                            );
                        } else if is_move {
                            check_ptr_movable(
                                &arg.value,
                                callee,
                                &inst.span,
                                func,
                                &prov,
                                &state,
                                &active_loans,
                                &use_spans,
                                &blk.label,
                                &mut push_diag,
                            );
                        } else if is_readonly {
                            check_ptr_readable(
                                &arg.value,
                                &inst.span,
                                func,
                                &prov,
                                &state,
                                &blk.label,
                                &mut push_diag,
                            );
                        } else {
                            check_ptr_writable(
                                &arg.value,
                                &inst.span,
                                func,
                                &prov,
                                &roots,
                                &state,
                                &active_loans,
                                &use_spans,
                                &blk.label,
                                &mut push_diag,
                            );
                        }

                        if let Some(p) = prov.get(&arg.value) {
                            arg_uses.push((
                                idx,
                                arg.value.clone(),
                                !is_readonly,
                                p.roots.clone(),
                                p.field_path.clone(),
                            ));
                        }
                    }

                    // 5b. Pairwise mutable aliasing check across call arguments (`noalias` / Rust XOR rule!).
                    for a in 0..arg_uses.len() {
                        for b in (a + 1)..arg_uses.len() {
                            let (_, ref val_a, mut_a, ref roots_a, ref fp_a) = arg_uses[a];
                            let (_, ref val_b, mut_b, ref roots_b, ref fp_b) = arg_uses[b];
                            if !mut_a && !mut_b {
                                continue;
                            }
                            if let (Some(fa), Some(fb)) = (fp_a, fp_b)
                                && fa != fb
                            {
                                continue;
                            }
                            if let Some(shared_root) = roots_a.intersection(roots_b).next() {
                                push_diag(
                                    Diagnostic {
                                        code: "E0003",
                                        severity: Severity::Error,
                                        function: func.name.clone(),
                                        message: format!(
                                            "mutable aliasing violation in call to `{callee}`: `{val_a}` and `{val_b}` both alias `{shared_root}`"
                                        ),
                                        primary_label: format!(
                                            "overlapping {} borrow of `{shared_root}` in same call",
                                            if mut_a && mut_b { "mutable" } else { "shared/mutable" }
                                        ),
                                        span: inst.span.clone(),
                                        secondary: roots.get(shared_root).map(|r| {
                                            vec![SecondaryLabel {
                                                span: r.span.clone(),
                                                message: format!("root `{shared_root}` originates here"),
                                            }]
                                        }).unwrap_or_default(),
                                        help: Some(
                                            "Rust's aliasing rule forbids passing two pointers to the same object when either is mutable (or mark both `readonly`)"
                                                .to_string(),
                                        ),
                                    },
                                    &blk.label,
                                );
                            }
                        }
                    }

                    // Record move/free events for visualization.
                    for (idx, arg) in args.iter().enumerate() {
                        if !arg.is_ptr {
                            continue;
                        }
                        let param_attr = summary.and_then(|s| s.param_attrs.get(idx));
                        let is_free = summary.and_then(|s| s.frees_param) == Some(idx)
                            || arg.attrs.frees
                            || attrs.frees
                            || param_attr.map(|p| p.frees).unwrap_or(false);
                        let is_move = !is_free
                            && (arg.attrs.moves
                                || arg.attrs.owned
                                || (attrs.moves && idx == 0)
                                || param_attr.map(|p| p.moves || p.owned).unwrap_or(false));
                        if is_free {
                            events.push(OwnershipEvent {
                                block: blk.label.clone(),
                                line: inst.span.line,
                                kind: "free".to_string(),
                                root: arg.value.clone(),
                                reg: arg.value.clone(),
                                detail: format!("{callee}({})", arg.value),
                            });
                        } else if is_move {
                            events.push(OwnershipEvent {
                                block: blk.label.clone(),
                                line: inst.span.line,
                                kind: "move".to_string(),
                                root: arg.value.clone(),
                                reg: arg.value.clone(),
                                detail: format!("move {} -> {callee}", arg.value),
                            });
                        }
                    }
                }
                InstKind::Ret { val, is_ptr } => {
                    let mut returned_roots: HashSet<String> = HashSet::new();
                    if *is_ptr && let Some(v) = val {
                        check_ptr_readable(
                            v,
                            &inst.span,
                            func,
                            &prov,
                            &state,
                            &blk.label,
                            &mut push_diag,
                        );
                        if let Some(p) = prov.get(v) {
                            for r in &p.roots {
                                returned_roots.insert(r.clone());
                                if let Some(ri) = roots.get(r)
                                    && ri.kind == RootKind::StackAlloca
                                {
                                    push_diag(
                                        Diagnostic {
                                            code: "E0005",
                                            severity: Severity::Error,
                                            function: func.name.clone(),
                                            message: format!(
                                                "cannot return pointer `{v}` referencing local stack allocation `{r}`"
                                            ),
                                            primary_label: "returns dangling pointer to stack frame"
                                                .to_string(),
                                            span: inst.span.clone(),
                                            secondary: vec![SecondaryLabel {
                                                span: ri.span.clone(),
                                                message: format!(
                                                    "`{r}` allocated on stack here; popped on return"
                                                ),
                                            }],
                                            help: Some(
                                                "allocate on the heap with `@libir_alloc` and return the owned pointer instead"
                                                    .to_string(),
                                            ),
                                        },
                                        &blk.label,
                                    );
                                }
                            }
                        }
                    }

                    // Check for owned heap allocations leaked on return!
                    for (rname, ri) in &roots {
                        if !ri.kind.requires_drop() {
                            continue;
                        }
                        if returned_roots.contains(rname) || escaped_roots.contains(rname) {
                            continue;
                        }
                        if let Some(st) = state.get(rname)
                            && matches!(
                                st,
                                OwnState::Live
                                    | OwnState::MaybeMoved { .. }
                                    | OwnState::MaybeFreed { .. }
                            )
                        {
                            push_diag(
                                Diagnostic {
                                    code: "E0007",
                                    severity: Severity::Error,
                                    function: func.name.clone(),
                                    message: format!(
                                        "owned allocation `{rname}` leaks at function return"
                                    ),
                                    primary_label: format!(
                                        "`{rname}` is still {} when returning here",
                                        st.label()
                                    ),
                                    span: inst.span.clone(),
                                    secondary: vec![SecondaryLabel {
                                        span: ri.span.clone(),
                                        message: format!(
                                            "`{rname}` ({}) acquired here",
                                            ri.kind.label()
                                        ),
                                    }],
                                    help: Some(format!(
                                        "free `{rname}` with `@libir_free(ptr {rname})` on every path before returning, or return it to transfer ownership"
                                    )),
                                },
                                &blk.label,
                            );
                        }
                    }
                }
                _ => {}
            }

            // Advance ownership state for this instruction.
            transfer_ownership_only(inst, &prov, callees, &mut state);
        }
    }

    drop(push_diag);
    events.extend(error_events);
    events.sort_by_key(|e| e.line);

    // Build final summary graph.
    let final_map = out_states.iter().flatten().fold(BTreeMap::new(), |acc, m| {
        if acc.is_empty() {
            m.clone()
        } else {
            join_state_maps(&acc, m)
        }
    });

    let root_summaries = roots
        .values()
        .filter(|r| !matches!(r.kind, RootKind::GlobalConst | RootKind::GlobalMut))
        .map(|r| RootSummary {
            name: r.name.clone(),
            kind: r.kind.label().to_string(),
            line: r.span.line,
            final_state: final_map
                .get(&r.name)
                .map(|s| s.label().to_string())
                .unwrap_or_else(|| "live".to_string()),
        })
        .collect();

    let blocks = func
        .blocks
        .iter()
        .enumerate()
        .map(|(bi, b)| {
            let entry_state = if bi > 0 {
                in_states[bi]
                    .as_ref()
                    .map(|m| {
                        m.iter()
                            .filter(|(k, _)| {
                                roots
                                    .get(*k)
                                    .map(|ri| {
                                        matches!(
                                            ri.kind,
                                            RootKind::HeapAlloc | RootKind::ParamOwned
                                        )
                                    })
                                    .unwrap_or(false)
                            })
                            .map(|(k, v)| format!("{k}={}", v.label()))
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            BlockNode {
                label: b.label.clone(),
                start_line: b.span.line,
                inst_count: b.instructions.len(),
                has_error: error_blocks.contains(&b.label),
                is_exit: b
                    .instructions
                    .last()
                    .map(|i| matches!(i.kind, InstKind::Ret { .. }))
                    .unwrap_or(false),
                entry_state,
                terminator: b.instructions.last().and_then(|i| i.terminator_summary()),
            }
        })
        .collect();

    (
        diagnostics,
        FunctionGraph {
            name: func.name.clone(),
            blocks,
            edges,
            roots: root_summaries,
            events,
        },
    )
}

fn transfer_ownership_only(
    inst: &Instruction,
    prov: &HashMap<String, Provenance>,
    callees: &HashMap<String, CalleeSummary>,
    state: &mut BTreeMap<String, OwnState>,
) {
    match &inst.kind {
        InstKind::Alloca { .. } => {
            if let Some(res) = &inst.result {
                state.insert(res.clone(), OwnState::Live);
            }
        }
        InstKind::Call {
            callee,
            args,
            attrs,
            ..
        } => {
            let summary = callees.get(callee);
            for (idx, arg) in args.iter().enumerate() {
                if !arg.is_ptr {
                    continue;
                }
                let param_attr = summary.and_then(|s| s.param_attrs.get(idx));
                let is_free = summary.and_then(|s| s.frees_param) == Some(idx)
                    || arg.attrs.frees
                    || attrs.frees
                    || param_attr.map(|p| p.frees).unwrap_or(false);
                let is_move = arg.attrs.moves
                    || arg.attrs.owned
                    || (attrs.moves && idx == 0)
                    || param_attr.map(|p| p.moves || p.owned).unwrap_or(false);

                if let Some(p) = prov.get(&arg.value) {
                    for root in &p.roots {
                        if is_free {
                            state.insert(
                                root.clone(),
                                OwnState::Freed {
                                    at: inst.span.clone(),
                                    by: callee.clone(),
                                },
                            );
                        } else if is_move {
                            state.insert(
                                root.clone(),
                                OwnState::Moved {
                                    at: inst.span.clone(),
                                    by: callee.clone(),
                                },
                            );
                        }
                    }
                }
            }
            if let Some(res) = &inst.result
                && state.contains_key(res)
            {
                state.insert(res.clone(), OwnState::Live);
            }
        }
        _ => {}
    }
}

fn check_ptr_readable(
    ptr: &str,
    span: &Span,
    func: &Function,
    prov: &HashMap<String, Provenance>,
    state: &BTreeMap<String, OwnState>,
    blk_label: &str,
    push_diag: &mut impl FnMut(Diagnostic, &str),
) {
    let Some(p) = prov.get(ptr) else { return };
    for root in &p.roots {
        let Some(st) = state.get(root) else { continue };
        match st {
            OwnState::Live => {}
            OwnState::Moved { at, by } => {
                push_diag(
                    Diagnostic {
                        code: "E0001",
                        severity: Severity::Error,
                        function: func.name.clone(),
                        message: format!("use of moved pointer `{ptr}` (root `{root}`)"),
                        primary_label: "value used here after move".to_string(),
                        span: span.clone(),
                        secondary: vec![SecondaryLabel {
                            span: at.clone(),
                            message: format!("ownership of `{root}` moved into `{by}` here"),
                        }],
                        help: Some(format!(
                            "borrow `{root}` with `readonly` instead of moving it, or finish reads before calling `{by}`"
                        )),
                    },
                    blk_label,
                );
            }
            OwnState::Freed { at, by } => {
                push_diag(
                    Diagnostic {
                        code: "E0002",
                        severity: Severity::Error,
                        function: func.name.clone(),
                        message: format!("use after free of `{ptr}` (root `{root}`)"),
                        primary_label: "memory accessed here after free".to_string(),
                        span: span.clone(),
                        secondary: vec![SecondaryLabel {
                            span: at.clone(),
                            message: format!("`{root}` freed by `{by}` here"),
                        }],
                        help: Some(format!("move `{by}` after the last use of `{ptr}`")),
                    },
                    blk_label,
                );
            }
            OwnState::MaybeMoved { at, by } => {
                push_diag(
                    Diagnostic {
                        code: "E0008",
                        severity: Severity::Error,
                        function: func.name.clone(),
                        message: format!(
                            "use of possibly-moved pointer `{ptr}` across control-flow merge"
                        ),
                        primary_label: "pointer may have been moved on an incoming branch"
                            .to_string(),
                        span: span.clone(),
                        secondary: vec![SecondaryLabel {
                            span: at.clone(),
                            message: format!("`{root}` moved into `{by}` on one branch here"),
                        }],
                        help: Some(
                            "ensure ownership is consistent across all predecessors, or borrow instead of moving"
                                .to_string(),
                        ),
                    },
                    blk_label,
                );
            }
            OwnState::MaybeFreed { at, by } => {
                push_diag(
                    Diagnostic {
                        code: "E0008",
                        severity: Severity::Error,
                        function: func.name.clone(),
                        message: format!(
                            "use of possibly-freed pointer `{ptr}` across control-flow merge"
                        ),
                        primary_label: "pointer may have been freed on an incoming branch"
                            .to_string(),
                        span: span.clone(),
                        secondary: vec![SecondaryLabel {
                            span: at.clone(),
                            message: format!("`{root}` freed by `{by}` on one branch here"),
                        }],
                        help: Some(
                            "defer freeing until after the merge block, or avoid using the pointer after the branch"
                                .to_string(),
                        ),
                    },
                    blk_label,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_ptr_writable(
    ptr: &str,
    span: &Span,
    func: &Function,
    prov: &HashMap<String, Provenance>,
    roots: &BTreeMap<String, RootInfo>,
    state: &BTreeMap<String, OwnState>,
    active_loans: &[Loan],
    use_spans: &HashMap<String, Span>,
    blk_label: &str,
    push_diag: &mut impl FnMut(Diagnostic, &str),
) {
    check_ptr_readable(ptr, span, func, prov, state, blk_label, push_diag);
    let Some(p) = prov.get(ptr) else { return };

    // Check immutability (`readonly` / constant global).
    if p.readonly {
        let origin = p
            .roots
            .iter()
            .find_map(|r| roots.get(r))
            .map(|ri| SecondaryLabel {
                span: ri.span.clone(),
                message: format!("`{}` is a {}", ri.name, ri.kind.label()),
            })
            .into_iter()
            .collect();
        push_diag(
            Diagnostic {
                code: "E0004",
                severity: Severity::Error,
                function: func.name.clone(),
                message: format!("cannot mutate through immutable borrow `{ptr}`"),
                primary_label: "mutation through `readonly` pointer".to_string(),
                span: span.clone(),
                secondary: origin,
                help: Some(
                    "remove `readonly` (or pass a `noalias` mutable pointer) if mutation is intended"
                        .to_string(),
                ),
            },
            blk_label,
        );
        return;
    }

    // Check active loans on any root of `ptr` (except `ptr` itself).
    for root in &p.roots {
        for loan in active_loans {
            if loan.root == *root && loan.borrower != ptr {
                if let (Some(a), Some(b)) = (&p.field_path, &loan.field_path)
                    && a != b
                {
                    continue;
                }
                let later = use_spans
                    .get(&loan.borrower)
                    .cloned()
                    .unwrap_or_else(|| loan.created_at.clone());
                push_diag(
                    Diagnostic {
                        code: "E0006",
                        severity: Severity::Error,
                        function: func.name.clone(),
                        message: format!(
                            "cannot mutate `{ptr}` while `{}` is borrowed by `{}`",
                            loan.root, loan.borrower
                        ),
                        primary_label: "mutation occurs while borrow is still active".to_string(),
                        span: span.clone(),
                        secondary: vec![
                            SecondaryLabel {
                                span: loan.created_at.clone(),
                                message: format!("borrow `{}` created here", loan.borrower),
                            },
                            SecondaryLabel {
                                span: later,
                                message: format!("borrow `{}` later used here", loan.borrower),
                            },
                        ],
                        help: Some(
                            "finish reading/using the active borrow before mutating the owner"
                                .to_string(),
                        ),
                    },
                    blk_label,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_ptr_freeable(
    ptr: &str,
    callee: &str,
    span: &Span,
    func: &Function,
    prov: &HashMap<String, Provenance>,
    state: &BTreeMap<String, OwnState>,
    active_loans: &[Loan],
    use_spans: &HashMap<String, Span>,
    blk_label: &str,
    push_diag: &mut impl FnMut(Diagnostic, &str),
) {
    let Some(p) = prov.get(ptr) else { return };
    for root in &p.roots {
        if let Some(st) = state.get(root) {
            match st {
                OwnState::Freed { at, by } => {
                    push_diag(
                        Diagnostic {
                            code: "E0002",
                            severity: Severity::Error,
                            function: func.name.clone(),
                            message: format!("double free of `{ptr}` (root `{root}`)"),
                            primary_label: format!("second free via `{callee}` here"),
                            span: span.clone(),
                            secondary: vec![SecondaryLabel {
                                span: at.clone(),
                                message: format!("`{root}` already freed by `{by}` here"),
                            }],
                            help: Some("remove the duplicate deallocation".to_string()),
                        },
                        blk_label,
                    );
                    return;
                }
                OwnState::MaybeFreed { at, by } => {
                    push_diag(
                        Diagnostic {
                            code: "E0002",
                            severity: Severity::Error,
                            function: func.name.clone(),
                            message: format!(
                                "possible double free of `{ptr}` (root `{root}`) across CFG merge"
                            ),
                            primary_label: format!("`{callee}` called on possibly-freed pointer"),
                            span: span.clone(),
                            secondary: vec![SecondaryLabel {
                                span: at.clone(),
                                message: format!("`{root}` freed by `{by}` on an incoming branch"),
                            }],
                            help: Some(
                                "ensure each allocation is freed on exactly one path".to_string(),
                            ),
                        },
                        blk_label,
                    );
                    return;
                }
                OwnState::Moved { at, by } => {
                    push_diag(
                        Diagnostic {
                            code: "E0001",
                            severity: Severity::Error,
                            function: func.name.clone(),
                            message: format!("cannot free `{ptr}` after ownership was moved"),
                            primary_label: "freed here after move".to_string(),
                            span: span.clone(),
                            secondary: vec![SecondaryLabel {
                                span: at.clone(),
                                message: format!("ownership of `{root}` moved into `{by}` here"),
                            }],
                            help: Some(format!(
                                "`{by}` now owns `{root}` and is responsible for freeing it"
                            )),
                        },
                        blk_label,
                    );
                    return;
                }
                OwnState::MaybeMoved { at, by } => {
                    push_diag(
                        Diagnostic {
                            code: "E0008",
                            severity: Severity::Error,
                            function: func.name.clone(),
                            message: format!(
                                "cannot free possibly-moved pointer `{ptr}` (root `{root}`)"
                            ),
                            primary_label: "pointer may already have been moved".to_string(),
                            span: span.clone(),
                            secondary: vec![SecondaryLabel {
                                span: at.clone(),
                                message: format!(
                                    "`{root}` moved into `{by}` on an incoming branch"
                                ),
                            }],
                            help: None,
                        },
                        blk_label,
                    );
                    return;
                }
                OwnState::Live => {}
            }
        }
        check_loans_before_consume(
            root,
            ptr,
            callee,
            span,
            func,
            active_loans,
            use_spans,
            blk_label,
            push_diag,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn check_ptr_movable(
    ptr: &str,
    callee: &str,
    span: &Span,
    func: &Function,
    prov: &HashMap<String, Provenance>,
    state: &BTreeMap<String, OwnState>,
    active_loans: &[Loan],
    use_spans: &HashMap<String, Span>,
    blk_label: &str,
    push_diag: &mut impl FnMut(Diagnostic, &str),
) {
    check_ptr_readable(ptr, span, func, prov, state, blk_label, push_diag);
    let Some(p) = prov.get(ptr) else { return };
    for root in &p.roots {
        check_loans_before_consume(
            root,
            ptr,
            callee,
            span,
            func,
            active_loans,
            use_spans,
            blk_label,
            push_diag,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn check_loans_before_consume(
    root: &str,
    ptr: &str,
    callee: &str,
    span: &Span,
    func: &Function,
    active_loans: &[Loan],
    use_spans: &HashMap<String, Span>,
    blk_label: &str,
    push_diag: &mut impl FnMut(Diagnostic, &str),
) {
    for loan in active_loans {
        if loan.root == root && loan.borrower != ptr {
            let later = use_spans
                .get(&loan.borrower)
                .cloned()
                .unwrap_or_else(|| loan.created_at.clone());
            push_diag(
                Diagnostic {
                    code: "E0006",
                    severity: Severity::Error,
                    function: func.name.clone(),
                    message: format!(
                        "cannot consume `{ptr}` via `{callee}` while `{root}` is borrowed by `{}`",
                        loan.borrower
                    ),
                    primary_label: "value moved or freed while borrow is still active".to_string(),
                    span: span.clone(),
                    secondary: vec![
                        SecondaryLabel {
                            span: loan.created_at.clone(),
                            message: format!("borrow `{}` created here", loan.borrower),
                        },
                        SecondaryLabel {
                            span: later,
                            message: format!("borrow `{}` later used here", loan.borrower),
                        },
                    ],
                    help: Some(
                        "end all derived borrows before moving or freeing the owning pointer"
                            .to_string(),
                    ),
                },
                blk_label,
            );
        }
    }
}

fn find_conflicting_loan<'a>(active: &'a [Loan], new_loan: &Loan) -> Option<&'a Loan> {
    active.iter().find(|existing| {
        if existing.root != new_loan.root || existing.borrower == new_loan.borrower {
            return false;
        }
        // Disjoint constant struct/array field borrows do not alias.
        if let (Some(a), Some(b)) = (&existing.field_path, &new_loan.field_path)
            && a != b
        {
            return false;
        }
        existing.is_mut || new_loan.is_mut
    })
}

fn inst_uses(inst: &Instruction, reg: &str) -> bool {
    inst.used_values().contains(&reg)
}

/// True when a store destination can outlive this frame: a known non-stack root, or memory we
/// cannot attribute (e.g. a `load` result). Unknown memory is assumed to escape, because a
/// pointer stored there may be read after this frame is gone.
fn store_dest_escapes(
    prov: &HashMap<String, Provenance>,
    roots: &BTreeMap<String, RootInfo>,
    dest: &str,
) -> bool {
    prov.get(dest)
        .map(|dp| {
            dp.roots.iter().any(|r| {
                roots
                    .get(r)
                    .map(|ri| ri.kind != RootKind::StackAlloca)
                    .unwrap_or(true)
            })
        })
        .unwrap_or(true)
}

fn constant_index_path(indices: &[String]) -> Option<String> {
    if indices.is_empty() {
        return None;
    }
    if indices
        .iter()
        .all(|i| i.chars().all(|c| c.is_ascii_digit() || c == '-'))
    {
        Some(indices.join(","))
    } else {
        None
    }
}

fn collect_cfg_edges(func: &Function) -> Vec<CfgEdge> {
    let idx: HashMap<&str, usize> = func
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let mut edges = Vec::new();
    for (bi, blk) in func.blocks.iter().enumerate() {
        if let Some(last) = blk.instructions.last() {
            for (target, label) in last.labeled_successors() {
                let is_back_edge = idx.get(target).map(|&ti| ti <= bi).unwrap_or(false);
                edges.push(CfgEdge {
                    from: blk.label.clone(),
                    to: target.to_string(),
                    label,
                    is_back_edge,
                });
            }
        }
    }
    edges
}

fn join_state_maps(
    a: &BTreeMap<String, OwnState>,
    b: &BTreeMap<String, OwnState>,
) -> BTreeMap<String, OwnState> {
    let mut out = BTreeMap::new();
    for (k, va) in a {
        if let Some(vb) = b.get(k) {
            out.insert(k.clone(), OwnState::join(va, vb));
        } else {
            out.insert(k.clone(), va.clone());
        }
    }
    for (k, vb) in b {
        if !out.contains_key(k) {
            out.insert(k.clone(), vb.clone());
        }
    }
    out
}

/// Standard backward liveness analysis over the function's CFG.
/// Returns `live_after[block_idx][inst_idx]` = set of SSA registers live *strictly after* that instruction.
fn compute_liveness(func: &Function, succs: &[Vec<usize>]) -> Vec<Vec<HashSet<String>>> {
    let n = func.blocks.len();
    let mut live_in: Vec<HashSet<String>> = vec![HashSet::new(); n];
    let mut live_out: Vec<HashSet<String>> = vec![HashSet::new(); n];

    // Precompute block-level use/def sets.
    let mut blk_use: Vec<HashSet<String>> = vec![HashSet::new(); n];
    let mut blk_def: Vec<HashSet<String>> = vec![HashSet::new(); n];
    for (bi, blk) in func.blocks.iter().enumerate() {
        for inst in &blk.instructions {
            for u in inst.used_values() {
                if !blk_def[bi].contains(u) {
                    blk_use[bi].insert(u.to_string());
                }
            }
            if let Some(res) = &inst.result {
                blk_def[bi].insert(res.clone());
            }
        }
    }

    for _ in 0..(n * 8 + 8) {
        let mut changed = false;
        for bi in (0..n).rev() {
            let mut out = HashSet::new();
            for &si in &succs[bi] {
                out.extend(live_in[si].iter().cloned());
            }
            let mut inn = blk_use[bi].clone();
            for v in &out {
                if !blk_def[bi].contains(v) {
                    inn.insert(v.clone());
                }
            }
            if out != live_out[bi] || inn != live_in[bi] {
                live_out[bi] = out;
                live_in[bi] = inn;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // Walk backward within each block to compute exact `live_after` per instruction.
    let mut result = Vec::with_capacity(n);
    for (bi, blk) in func.blocks.iter().enumerate() {
        let m = blk.instructions.len();
        let mut per_inst: Vec<HashSet<String>> = vec![HashSet::new(); m];
        let mut cur = live_out[bi].clone();
        for ii in (0..m).rev() {
            per_inst[ii] = cur.clone();
            let inst = &blk.instructions[ii];
            if let Some(res) = &inst.result {
                cur.remove(res);
            }
            for u in inst.used_values() {
                cur.insert(u.to_string());
            }
        }
        result.push(per_inst);
    }

    result
}
