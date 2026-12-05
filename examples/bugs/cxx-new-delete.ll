; E0002 and E0007 with C++ operator new / delete (Itanium ABI).
declare noundef nonnull ptr @_Znwm(i64 noundef)
declare noundef nonnull ptr @_Znam(i64 noundef)
declare void @_ZdlPvm(ptr noundef, i64 noundef)

define void @double_delete() {
entry:
  %obj = call noundef nonnull ptr @_Znwm(i64 noundef 8)
  store i64 1, ptr %obj
  call void @_ZdlPvm(ptr noundef %obj, i64 noundef 8)
  call void @_ZdlPvm(ptr noundef %obj, i64 noundef 8)
  ret void
}

define void @leaked_array() {
entry:
  %arr = call noundef nonnull ptr @_Znam(i64 noundef 64)
  store i64 1, ptr %arr
  ret void
}
