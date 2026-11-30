; E0008 + E0007: pointer freed on one CFG branch, then dereferenced after merge — and leaked
; on the branch that does not free it.
declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)

define i64 @branch_free(i1 %cond) {
entry:
  %p = call noalias ptr @libir_alloc(i64 8)
  store i64 42, ptr %p
  br i1 %cond, label %drop_it, label %merge

drop_it:
  call void @libir_free(ptr %p)
  br label %merge

merge:
  %v = load i64, ptr %p
  ret i64 %v
}
