; E0005: returning a pointer to a local stack alloca.
define ptr @dangling_stack() {
entry:
  %local = alloca i64
  store i64 1337, ptr %local
  ret ptr %local
}
