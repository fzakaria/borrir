; libir/alloc.ll — page-backed owned heap allocator in pure LLVM IR (no libc).
target triple = "x86_64-unknown-linux-gnu"

declare noalias ptr @sys_mmap(i64)
declare i64 @sys_munmap(ptr, i64)

; Allocates `%size` bytes with an 8-byte length header and returns an owned pointer.
; Callers must consume the returned pointer via `@libir_free` or return it.
define noalias ptr @libir_alloc(i64 %size) {
entry:
  %total = add i64 %size, 8
  %raw = call noalias ptr @sys_mmap(i64 %total)
  store i64 %total, ptr %raw, align 8
  %user = getelementptr inbounds i8, ptr %raw, i64 8
  ret ptr %user
}

; Consumes an owned pointer returned by `@libir_alloc` and unmaps its backing pages.
define void @libir_free(ptr %p) {
entry:
  %hdr = getelementptr inbounds i8, ptr %p, i64 -8
  %total = load i64, ptr %hdr, align 8
  %rc = call i64 @sys_munmap(ptr %hdr, i64 %total)
  ret void
}
