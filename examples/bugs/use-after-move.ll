; E0001: use of pointer after ownership moved into @consume.
declare noalias ptr @libir_alloc(i64)
declare void @consume(ptr "borrir.own")

define i64 @use_after_move() {
entry:
  %buf = call noalias ptr @libir_alloc(i64 64)
  store i64 42, ptr %buf
  call void @consume(ptr %buf)
  %x = load i64, ptr %buf
  ret i64 %x
}
