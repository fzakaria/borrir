; libir/str.ll — byte slice utilities in pure LLVM IR.
target triple = "x86_64-unknown-linux-gnu"

define i64 @libir_strlen(ptr readonly %s) nobuiltin {
entry:
  br label %loop

loop:
  %i = phi i64 [ 0, %entry ], [ %next, %cont ]
  %p = getelementptr inbounds i8, ptr %s, i64 %i
  %ch = load i8, ptr %p, align 1
  %is_nul = icmp eq i8 %ch, 0
  br i1 %is_nul, label %done, label %cont

cont:
  %next = add i64 %i, 1
  br label %loop

done:
  ret i64 %i
}

define i1 @libir_streq(ptr readonly %a, ptr readonly %b, i64 %len) {
entry:
  br label %loop

loop:
  %i = phi i64 [ 0, %entry ], [ %next, %step ]
  %done = icmp eq i64 %i, %len
  br i1 %done, label %equal, label %cmp

cmp:
  %pa = getelementptr inbounds i8, ptr %a, i64 %i
  %pb = getelementptr inbounds i8, ptr %b, i64 %i
  %ca = load i8, ptr %pa, align 1
  %cb = load i8, ptr %pb, align 1
  %same = icmp eq i8 %ca, %cb
  br i1 %same, label %step, label %not_equal

step:
  %next = add i64 %i, 1
  br label %loop

equal:
  ret i1 true

not_equal:
  ret i1 false
}

define void @libir_memcpy(ptr noalias %dst, ptr readonly %src, i64 %len) nobuiltin {
entry:
  br label %loop

loop:
  %i = phi i64 [ 0, %entry ], [ %next, %copy ]
  %done = icmp eq i64 %i, %len
  br i1 %done, label %exit, label %copy

copy:
  %ps = getelementptr inbounds i8, ptr %src, i64 %i
  %b = load i8, ptr %ps, align 1
  %pd = getelementptr inbounds i8, ptr %dst, i64 %i
  store i8 %b, ptr %pd, align 1
  %next = add i64 %i, 1
  br label %loop

exit:
  ret void
}
