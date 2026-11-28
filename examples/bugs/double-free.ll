; E0002: use after free and double free.
declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)

define i64 @double_free() {
entry:
  %buf = call noalias ptr @libir_alloc(i64 16)
  store i64 99, ptr %buf
  call void @libir_free(ptr %buf)
  %x = load i64, ptr %buf
  call void @libir_free(ptr %buf)
  ret i64 %x
}
