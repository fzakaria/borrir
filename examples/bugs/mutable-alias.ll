; E0003 x2 + E0006: two mutable borrows of the same stack root — rejected where the second is
; created, again inside the call, and E0006 when using one while the other is still live.
declare void @swap(ptr noalias, ptr noalias)

define void @mutable_alias() {
entry:
  %x = alloca i64
  store i64 7, ptr %x
  %a = getelementptr i64, ptr %x, i64 0
  %b = getelementptr i64, ptr %x, i64 0
  call void @swap(ptr noalias %a, ptr noalias %b)
  ret void
}
