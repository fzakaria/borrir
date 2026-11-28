; E0008 + E0002: buffer freed on an early branch inside a loop, then reused on the next iteration.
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
