; libir/sys.ll — raw Linux x86_64 syscalls and _start entry point (zero libc).
target triple = "x86_64-unknown-linux-gnu"

declare i64 @main()

define void @_start() noreturn {
entry:
  %rc = call i64 @main()
  call void @sys_exit(i64 %rc)
  unreachable
}

define i64 @sys_write(i64 %fd, ptr readonly %buf, i64 %len) {
entry:
  %ret = call i64 asm sideeffect "syscall",
    "={rax},{rax},{rdi},{rsi},{rdx},~{rcx},~{r11},~{memory}"(
      i64 1, i64 %fd, ptr %buf, i64 %len
    )
  ret i64 %ret
}

define i64 @sys_read(i64 %fd, ptr noalias %buf, i64 %len) {
entry:
  %ret = call i64 asm sideeffect "syscall",
    "={rax},{rax},{rdi},{rsi},{rdx},~{rcx},~{r11},~{memory}"(
      i64 0, i64 %fd, ptr %buf, i64 %len
    )
  ret i64 %ret
}

define void @sys_exit(i64 %code) noreturn {
entry:
  call void asm sideeffect "syscall",
    "{rax},{rdi},~{rcx},~{r11},~{memory}"(
      i64 60, i64 %code
    )
  unreachable
}

define noalias ptr @sys_mmap(i64 %len) {
entry:
  ; mmap(NULL, len, PROT_READ|PROT_WRITE (3), MAP_PRIVATE|MAP_ANONYMOUS (34), -1, 0)
  %raw = call i64 asm sideeffect "syscall",
    "={rax},{rax},{rdi},{rsi},{rdx},{r10},{r8},{r9},~{rcx},~{r11},~{memory}"(
      i64 9, i64 0, i64 %len, i64 3, i64 34, i64 -1, i64 0
    )
  %ptr = inttoptr i64 %raw to ptr, !borrir.unsafe !0
  ret ptr %ptr
}

define i64 @sys_munmap(ptr %addr, i64 %len) {
entry:
  %ret = call i64 asm sideeffect "syscall",
    "={rax},{rax},{rdi},{rsi},~{rcx},~{r11},~{memory}"(
      i64 11, ptr %addr, i64 %len
    )
  ret i64 %ret
}

define i64 @sys_getpid() {
entry:
  %pid = call i64 asm sideeffect "syscall",
    "={rax},{rax},~{rcx},~{r11},~{memory}"(
      i64 39
    )
  ret i64 %pid
}

!0 = !{!"borrir.unsafe"}
