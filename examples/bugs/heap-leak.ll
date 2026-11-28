; E0007: owned heap allocation leaks on return.
declare noalias ptr @libir_alloc(i64)

define i64 @heap_leak() {
entry:
  %p = call noalias ptr @libir_alloc(i64 32)
  store i64 12, ptr %p
  %v = load i64, ptr %p
  ret i64 %v
}
