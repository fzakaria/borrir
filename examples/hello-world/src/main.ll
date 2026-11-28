; examples/hello-world/src/main.ll — zero-libc hello world in pure LLVM IR.
target triple = "x86_64-unknown-linux-gnu"

declare void @libir_println(ptr readonly, i64)
declare void @libir_write_i64(i64)
declare i64 @sys_getpid()

@msg = private unnamed_addr constant [39 x i8] c"hello from borrow-checked LLVM IR! pid=", align 1
@nl = private unnamed_addr constant [1 x i8] c"\0A", align 1

declare i64 @libir_write(ptr readonly, i64)

define i64 @main() {
entry:
  %w1 = call i64 @libir_write(ptr readonly @msg, i64 39)
  %pid = call i64 @sys_getpid()
  call void @libir_write_i64(i64 %pid)
  %w2 = call i64 @libir_write(ptr readonly @nl, i64 1)
  ret i64 0
}
