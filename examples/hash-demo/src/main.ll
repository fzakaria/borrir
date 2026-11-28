; examples/hash-demo/src/main.ll — links libir + ir-hash with owned heap allocation.
target triple = "x86_64-unknown-linux-gnu"

declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)
declare i64 @libir_write(ptr readonly, i64)
declare void @libir_println(ptr readonly, i64)
declare i64 @ir_hash_fnv1a(ptr readonly, i64)
declare void @ir_hash_hex(i64, ptr noalias)

@input = private unnamed_addr constant [16 x i8] c"vibe-coded-in-ir", align 1
@prefix = private unnamed_addr constant [28 x i8] c"fnv1a(\22vibe-coded-in-ir\22) = ", align 1

define i64 @main() {
entry:
  ; Allocate a 16-byte heap buffer via libir (mmap-backed, zero libc).
  %hex_buf = call noalias ptr @libir_alloc(i64 16)
  %digest = call i64 @ir_hash_fnv1a(ptr readonly @input, i64 16)
  call void @ir_hash_hex(i64 %digest, ptr noalias %hex_buf)
  %w = call i64 @libir_write(ptr readonly @prefix, i64 28)
  call void @libir_println(ptr readonly %hex_buf, i64 16)
  ; Owned heap pointer must be freed on every path or borrIR rejects with E0007.
  call void @libir_free(ptr %hex_buf)
  ret i64 0
}
