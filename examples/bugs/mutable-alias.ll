; E0003: mutable aliasing violation (two noalias pointers to same stack root).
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
