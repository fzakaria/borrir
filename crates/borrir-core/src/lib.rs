//! `borrir-core`: Affine ownership, aliasing, and Non-Lexical Lifetimes for LLVM IR.

pub mod ast;
pub mod checker;
pub mod diag;
pub mod parser;

pub use checker::CheckOptions;
pub use diag::{
    BlockNode, CfgEdge, CheckResult, Diagnostic, FunctionGraph, OwnershipEvent, RootSummary,
    SecondaryLabel, Severity, render_dot, render_json, render_text,
};

/// Parse and borrow-check a textual LLVM IR module (`.ll`).
pub fn check_ir(file: &str, source: &str, opts: &CheckOptions) -> CheckResult {
    match parser::parse_module(source) {
        Ok(module) => checker::check_parsed_module(file, &module, opts),
        Err(parse_errors) => CheckResult {
            file: file.to_string(),
            functions_checked: 0,
            instructions_checked: 0,
            diagnostics: parse_errors
                .into_iter()
                .map(|e| Diagnostic {
                    code: "E0000",
                    severity: Severity::Error,
                    function: "<module>".to_string(),
                    message: format!("LLVM IR parse error: {}", e.message),
                    primary_label: e.message,
                    span: e.span,
                    secondary: Vec::new(),
                    help: Some("verify syntax with `llvm-as`".to_string()),
                })
                .collect(),
            graphs: Vec::new(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(ir: &str) -> Vec<&'static str> {
        let res = check_ir("test.ll", ir, &CheckOptions::default());
        res.diagnostics.iter().map(|d| d.code).collect()
    }

    #[test]
    fn catches_use_after_move() {
        let ir = r#"
declare noalias ptr @libir_alloc(i64)
declare void @consume(ptr "borrir.own")

define i64 @bad_move() {
entry:
  %buf = call noalias ptr @libir_alloc(i64 64)
  store i64 42, ptr %buf
  call void @consume(ptr %buf)
  %x = load i64, ptr %buf
  ret i64 %x
}
"#;
        assert_eq!(codes(ir), vec!["E0001"]);
    }

    #[test]
    fn catches_use_after_free_and_double_free() {
        let ir = r#"
declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)

define i64 @bad_uaf() {
entry:
  %p = call noalias ptr @libir_alloc(i64 8)
  store i64 7, ptr %p
  call void @libir_free(ptr %p)
  %v = load i64, ptr %p
  call void @libir_free(ptr %p)
  ret i64 %v
}
"#;
        assert_eq!(codes(ir), vec!["E0002", "E0002"]);
    }

    #[test]
    fn catches_mutable_aliasing_in_call() {
        let ir = r#"
declare void @swap(ptr noalias, ptr noalias)

define void @bad_alias() {
entry:
  %x = alloca i64
  store i64 1, ptr %x
  %a = getelementptr i64, ptr %x, i64 0
  %b = getelementptr i64, ptr %x, i64 0
  call void @swap(ptr noalias %a, ptr noalias %b)
  ret void
}
"#;
        let c = codes(ir);
        assert!(c.contains(&"E0003"), "expected E0003, got {c:?}");
    }

    #[test]
    fn allows_disjoint_struct_field_borrows() {
        let ir = r#"
declare void @swap(ptr noalias, ptr noalias)

define void @good_split_fields() {
entry:
  %pair = alloca { i64, i64 }
  %a = getelementptr { i64, i64 }, ptr %pair, i32 0, i32 0
  %b = getelementptr { i64, i64 }, ptr %pair, i32 0, i32 1
  call void @swap(ptr noalias %a, ptr noalias %b)
  ret void
}
"#;
        assert!(codes(ir).is_empty(), "expected ok, got {:?}", codes(ir));
    }

    #[test]
    fn catches_readonly_mutation() {
        let ir = r#"
define void @bad_write(ptr readonly %p) {
entry:
  store i64 99, ptr %p
  ret void
}
"#;
        assert_eq!(codes(ir), vec!["E0004"]);
    }

    #[test]
    fn catches_dangling_stack_return() {
        let ir = r#"
define ptr @bad_dangling() {
entry:
  %local = alloca i64
  store i64 123, ptr %local
  ret ptr %local
}
"#;
        assert_eq!(codes(ir), vec!["E0005"]);
    }

    #[test]
    fn catches_mutate_while_borrowed_and_allows_nll() {
        let bad = r#"
define i64 @bad_borrow() {
entry:
  %x = alloca i64
  store i64 10, ptr %x
  %r = getelementptr i64, ptr %x, i64 0
  store i64 20, ptr %x
  %v = load i64, ptr %r
  ret i64 %v
}
"#;
        assert_eq!(codes(bad), vec!["E0006"]);

        // Same pattern, but `%r` is dead before the second store -> NLL accepts!
        let good = r#"
define i64 @good_nll() {
entry:
  %x = alloca i64
  store i64 10, ptr %x
  %r = getelementptr i64, ptr %x, i64 0
  %v = load i64, ptr %r
  store i64 20, ptr %x
  ret i64 %v
}
"#;
        assert!(codes(good).is_empty(), "expected ok, got {:?}", codes(good));
    }

    #[test]
    fn catches_heap_leak_and_allows_ownership_return() {
        let leak = r#"
declare noalias ptr @libir_alloc(i64)

define i64 @bad_leak() {
entry:
  %p = call noalias ptr @libir_alloc(i64 32)
  store i64 5, ptr %p
  %v = load i64, ptr %p
  ret i64 %v
}
"#;
        assert_eq!(codes(leak), vec!["E0007"]);

        let ok_ret = r#"
declare noalias ptr @libir_alloc(i64)

define noalias ptr @good_factory() {
entry:
  %p = call noalias ptr @libir_alloc(i64 32)
  store i64 5, ptr %p
  ret ptr %p
}
"#;
        assert!(
            codes(ok_ret).is_empty(),
            "expected ok, got {:?}",
            codes(ok_ret)
        );
    }

    #[test]
    fn catches_cfg_branch_maybe_moved() {
        let ir = r#"
declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)

define i64 @bad_branch(i1 %cond) {
entry:
  %p = call noalias ptr @libir_alloc(i64 8)
  store i64 1, ptr %p
  br i1 %cond, label %then, label %merge

then:
  call void @libir_free(ptr %p)
  br label %merge

merge:
  %v = load i64, ptr %p
  ret i64 %v
}
"#;
        let c = codes(ir);
        assert!(c.contains(&"E0008"), "expected E0008, got {c:?}");
    }

    #[test]
    fn allows_shared_readonly_aliasing() {
        let ir = r#"
declare i1 @libir_streq(ptr readonly, ptr readonly, i64)

define i1 @good_shared(ptr readonly %s) {
entry:
  %eq = call i1 @libir_streq(ptr readonly %s, ptr readonly %s, i64 4)
  ret i1 %eq
}
"#;
        assert!(codes(ir).is_empty(), "expected ok, got {:?}", codes(ir));
    }

    #[test]
    fn catches_loop_backedge_use_after_free() {
        let ir = r#"
declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)
declare i1 @check_flag(i64)

define i64 @loop_free(i64 %n) {
entry:
  %buf = call noalias ptr @libir_alloc(i64 32)
  store i64 0, ptr %buf
  br label %loop_head

loop_head:
  %i = phi i64 [ 0, %entry ], [ %next, %loop_latch ]
  %done = icmp eq i64 %i, %n
  br i1 %done, label %exit, label %loop_body

loop_body:
  %val = load i64, ptr %buf
  %drop = call i1 @check_flag(i64 %val)
  br i1 %drop, label %early_free, label %loop_latch

early_free:
  call void @libir_free(ptr %buf)
  br label %loop_latch

loop_latch:
  %next = add i64 %i, 1
  br label %loop_head

exit:
  call void @libir_free(ptr %buf)
  ret i64 0
}
"#;
        let c = codes(ir);
        assert!(c.contains(&"E0008"), "expected E0008, got {c:?}");
        assert!(c.contains(&"E0002"), "expected E0002, got {c:?}");
    }

    #[test]
    fn catches_switch_partial_leak_and_move() {
        let ir = r#"
declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)
declare void @forward_pkt(ptr "borrir.own")
declare void @log_pkt(ptr readonly)

define i64 @handle_packet(i32 %op) {
entry:
  %pkt = call noalias ptr @libir_alloc(i64 128)
  switch i32 %op, label %unknown [
    i32 0, label %inspect
    i32 1, label %forward
    i32 2, label %drop_pkt
  ]

inspect:
  call void @log_pkt(ptr readonly %pkt)
  call void @libir_free(ptr %pkt)
  ret i64 0

forward:
  call void @forward_pkt(ptr %pkt)
  call void @log_pkt(ptr readonly %pkt)
  ret i64 1

drop_pkt:
  call void @libir_free(ptr %pkt)
  ret i64 2

unknown:
  ret i64 -1
}
"#;
        let c = codes(ir);
        assert!(c.contains(&"E0001"), "expected E0001, got {c:?}");
        assert!(c.contains(&"E0007"), "expected E0007, got {c:?}");
    }

    #[test]
    fn allows_complex_retry_loop_with_cleanup_and_return() {
        let ir = r#"
declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)
declare i64 @try_fill(ptr noalias)

define noalias ptr @retry_alloc(i64 %max_tries) {
entry:
  %buf = call noalias ptr @libir_alloc(i64 64)
  br label %attempt

attempt:
  %tries = phi i64 [ 0, %entry ], [ %next, %retry ]
  %rc = call i64 @try_fill(ptr noalias %buf)
  %ok = icmp eq i64 %rc, 0
  br i1 %ok, label %success, label %check_retry

check_retry:
  %next = add i64 %tries, 1
  %more = icmp slt i64 %next, %max_tries
  br i1 %more, label %retry, label %abort

retry:
  br label %attempt

abort:
  call void @libir_free(ptr %buf)
  ret ptr null

success:
  ret ptr %buf
}
"#;
        assert!(codes(ir).is_empty(), "expected ok, got {:?}", codes(ir));
    }

    #[test]
    fn rejects_garbage_syntax() {
        let bad_in_fn = r#"
define i64 @f() {
entry:
  ret i64 0
  abadsf
}
"#;
        assert_eq!(codes(bad_in_fn), vec!["E0000"]);

        let bad_top = "hello this is not llvm ir\n";
        assert_eq!(codes(bad_top), vec!["E0000"]);

        let bad_after_ret = r#"
define i64 @g() {
entry:
  ret i64 0
  %x = add i64 1, 2
}
"#;
        assert_eq!(codes(bad_after_ret), vec!["E0000"]);
    }
}
