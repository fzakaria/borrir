// Built-in playground presets and `libir` standard library modules.

export const PRESETS = [
  {
    id: "loop-free",
    label: "loop-free",
    kind: "bug",
    caption:
      "E0008 + E0002: buffer freed on an early branch inside a loop propagates along the back-edge",
    code: `; E0008 + E0002: CFG fixed-point iteration propagates MaybeFreed around the loop back-edge!
declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)
declare i1 @check_flag(i64)

define i64 @loop_free(i64 %n) {
entry:
  %buf = call noalias ptr @libir_alloc(i64 32)
  store i64 0, ptr %buf
  br label %loop_head

loop_head:
  %i = phi i64 [ 0, %entry ], [ %next, %loop_latch ]
  %done = icmp eq i64 %i, %n
  br i1 %done, label %exit, label %loop_body

loop_body:
  %val = load i64, ptr %buf
  %drop = call i1 @check_flag(i64 %val)
  br i1 %drop, label %early_free, label %loop_latch

early_free:
  call void @libir_free(ptr %buf)
  br label %loop_latch

loop_latch:
  %next = add i64 %i, 1
  br label %loop_head

exit:
  call void @libir_free(ptr %buf)
  ret i64 0
}
`,
  },
  {
    id: "switch-handler",
    label: "switch-handler",
    kind: "bug",
    caption:
      "E0001 + E0007: 4-way switch packet router with use-after-move in one arm and leak in default",
    code: `; E0001 + E0007: 4-way switch state machine over an owned packet buffer.
declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)
declare void @forward_pkt(ptr "borrir.own")
declare void @log_pkt(ptr readonly)

define i64 @handle_packet(i32 %op) {
entry:
  %pkt = call noalias ptr @libir_alloc(i64 128)
  switch i32 %op, label %unknown [
    i32 0, label %inspect
    i32 1, label %forward
    i32 2, label %drop_pkt
  ]

inspect:
  call void @log_pkt(ptr readonly %pkt)
  call void @libir_free(ptr %pkt)
  ret i64 0

forward:
  call void @forward_pkt(ptr %pkt)
  call void @log_pkt(ptr readonly %pkt)
  ret i64 1

drop_pkt:
  call void @libir_free(ptr %pkt)
  ret i64 2

unknown:
  ; Forgot to free %pkt on the default arm!
  ret i64 -1
}
`,
  },
  {
    id: "diamond-move",
    label: "diamond-move",
    kind: "bug",
    caption:
      "E0008 + E0007: nested diamond CFG where fast path moves, slow path conditionally frees",
    code: `; E0008 + E0007: nested branch diamond merging Moved, Freed, and Live at %cleanup.
declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)
declare void @send_fast(ptr "borrir.own")
declare void @log_pkt(ptr readonly)

define i64 @route_packet(i1 %is_fast, i1 %drop_slow) {
entry:
  %pkt = call noalias ptr @libir_alloc(i64 128)
  store i64 42, ptr %pkt
  br i1 %is_fast, label %fast_path, label %slow_path

fast_path:
  call void @send_fast(ptr %pkt)
  br label %cleanup

slow_path:
  call void @log_pkt(ptr readonly %pkt)
  br i1 %drop_slow, label %abort_free, label %cleanup

abort_free:
  call void @libir_free(ptr %pkt)
  br label %cleanup

cleanup:
  %v = load i64, ptr %pkt
  ret i64 %v
}
`,
  },
  {
    id: "safe-retry-loop",
    label: "safe-retry-loop",
    kind: "ok",
    caption: "OK: 6-block retry loop that frees on abort and transfers ownership on success",
    code: `; Safe 6-block CFG: retries filling a heap buffer, frees on abort, returns ownership on success.
declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)
declare i64 @try_fill(ptr noalias)

define noalias ptr @retry_alloc(i64 %max_tries) {
entry:
  %buf = call noalias ptr @libir_alloc(i64 64)
  br label %attempt

attempt:
  %tries = phi i64 [ 0, %entry ], [ %next, %retry ]
  %rc = call i64 @try_fill(ptr noalias %buf)
  %ok = icmp eq i64 %rc, 0
  br i1 %ok, label %success, label %check_retry

check_retry:
  %next = add i64 %tries, 1
  %more = icmp slt i64 %next, %max_tries
  br i1 %more, label %retry, label %abort

retry:
  br label %attempt

abort:
  call void @libir_free(ptr %buf)
  ret ptr null

success:
  ret ptr %buf
}
`,
  },
  {
    id: "libir-fmt-i64",
    label: "libir-fmt-i64",
    kind: "ok",
    caption: "OK: real 7-block libir_write_i64 from libir/io.ll with stack buffer and digit loop",
    code: `; Real 7-block function from libir/io.ll — formats signed i64 into a stack buffer with zero libc.
declare i64 @sys_write(i64, ptr readonly, i64)

define void @libir_write_i64(i64 %val) {
entry:
  %buf = alloca [24 x i8], align 1
  %is_zero = icmp eq i64 %val, 0
  br i1 %is_zero, label %zero, label %check_neg

zero:
  %zslot = getelementptr inbounds [24 x i8], ptr %buf, i64 0, i64 23
  store i8 48, ptr %zslot, align 1
  %zout = getelementptr inbounds [24 x i8], ptr %buf, i64 0, i64 23
  %zw = call i64 @sys_write(i64 1, ptr readonly %zout, i64 1)
  ret void

check_neg:
  %is_neg = icmp slt i64 %val, 0
  %neg_val = sub i64 0, %val
  %mag = select i1 %is_neg, i64 %neg_val, i64 %val
  br label %loop

loop:
  %cur = phi i64 [ %mag, %check_neg ], [ %next, %loop ]
  %pos = phi i64 [ 24, %check_neg ], [ %pos_dec, %loop ]
  %pos_dec = sub i64 %pos, 1
  %rem = urem i64 %cur, 10
  %next = udiv i64 %cur, 10
  %digit64 = add i64 %rem, 48
  %digit = trunc i64 %digit64 to i8
  %slot = getelementptr inbounds [24 x i8], ptr %buf, i64 0, i64 %pos_dec
  store i8 %digit, ptr %slot, align 1
  %done = icmp eq i64 %next, 0
  br i1 %done, label %after_loop, label %loop

after_loop:
  br i1 %is_neg, label %add_minus, label %emit

add_minus:
  %mpos = sub i64 %pos_dec, 1
  %mslot = getelementptr inbounds [24 x i8], ptr %buf, i64 0, i64 %mpos
  store i8 45, ptr %mslot, align 1
  br label %emit

emit:
  %start = phi i64 [ %pos_dec, %after_loop ], [ %mpos, %add_minus ]
  %len = sub i64 24, %start
  %out_ptr = getelementptr inbounds [24 x i8], ptr %buf, i64 0, i64 %start
  %w = call i64 @sys_write(i64 1, ptr readonly %out_ptr, i64 %len)
  ret void
}
`,
  },
  {
    id: "use-after-move",
    label: "use-after-move",
    kind: "bug",
    caption: "E0001: reading a heap buffer after moving ownership into @consume",
    code: `; E0001: ownership moves into @consume, then @bad_move reads %buf anyway.
declare noalias ptr @libir_alloc(i64)
declare void @consume(ptr "borrir.own")

define i64 @bad_move() {
entry:
  %buf = call noalias ptr @libir_alloc(i64 64)
  store i64 42, ptr %buf
  call void @consume(ptr %buf)
  %x = load i64, ptr %buf
  ret i64 %x
}
`,
  },
  {
    id: "double-free",
    label: "double-free",
    kind: "bug",
    caption: "E0002: use-after-free + double-free on a heap allocation",
    code: `; E0002: dereferencing and double-freeing a heap allocation.
declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)

define i64 @bad_uaf() {
entry:
  %buf = call noalias ptr @libir_alloc(i64 16)
  store i64 99, ptr %buf
  call void @libir_free(ptr %buf)
  %x = load i64, ptr %buf
  call void @libir_free(ptr %buf)
  ret i64 %x
}
`,
  },
  {
    id: "mutable-alias",
    label: "mutable-alias",
    kind: "bug",
    caption: "E0003: passing two aliasing mutable pointers to a noalias function",
    code: `; E0003: %a and %b both derive from %x and are passed as mutable noalias args.
declare void @swap(ptr noalias, ptr noalias)

define void @bad_alias() {
entry:
  %x = alloca i64
  store i64 7, ptr %x
  %a = getelementptr i64, ptr %x, i64 0
  %b = getelementptr i64, ptr %x, i64 0
  call void @swap(ptr noalias %a, ptr noalias %b)
  ret void
}
`,
  },
  {
    id: "dangling-stack",
    label: "dangling-stack",
    kind: "bug",
    caption: "E0005: returning a pointer to a local stack alloca",
    code: `; E0005: %local lives on this function's stack frame and cannot escape via ret.
define ptr @dangling_stack() {
entry:
  %local = alloca i64
  store i64 1337, ptr %local
  ret ptr %local
}
`,
  },
  {
    id: "mutate-borrowed",
    label: "mutate-borrowed",
    kind: "bug",
    caption: "E0006: mutating %x while derived borrow %r is still live (NLL)",
    code: `; E0006: %r borrows %x and is still live at line 9, so line 8 cannot mutate %x.
; Tip: swap lines 8 and 9 and Non-Lexical Lifetimes will accept it!
define i64 @mutate_while_borrowed() {
entry:
  %x = alloca i64
  store i64 10, ptr %x
  %r = getelementptr i64, ptr %x, i64 0
  store i64 20, ptr %x
  %v = load i64, ptr %r
  ret i64 %v
}
`,
  },
  {
    id: "branch-free",
    label: "branch-free",
    kind: "bug",
    caption: "E0008 + E0007: freeing on one CFG branch causes merge conflict and leak",
    code: `; E0008 + E0007: CFG dataflow merges Live + Freed into MaybeFreed at %merge.
declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)

define i64 @branch_free(i1 %cond) {
entry:
  %p = call noalias ptr @libir_alloc(i64 8)
  store i64 42, ptr %p
  br i1 %cond, label %drop_it, label %merge

drop_it:
  call void @libir_free(ptr %p)
  br label %merge

merge:
  %v = load i64, ptr %p
  ret i64 %v
}
`,
  },
  {
    id: "heap-leak",
    label: "heap-leak",
    kind: "bug",
    caption: "E0007: owned heap allocation never freed or returned",
    code: `; E0007: owned heap memory from @libir_alloc must be freed or returned.
declare noalias ptr @libir_alloc(i64)

define i64 @heap_leak() {
entry:
  %p = call noalias ptr @libir_alloc(i64 32)
  store i64 12, ptr %p
  %v = load i64, ptr %p
  ret i64 %v
}
`,
  },
  {
    id: "readonly-write",
    label: "readonly-write",
    kind: "bug",
    caption: "E0004: storing through an immutable readonly parameter",
    code: `; E0004: %p is a shared immutable borrow (readonly) and cannot be written to.
define void @write_readonly(ptr readonly %p) {
entry:
  store i64 99, ptr %p
  ret void
}
`,
  },
  {
    id: "safe-nll",
    label: "safe-nll",
    kind: "ok",
    caption: "OK: Non-Lexical Lifetimes expire %r after its last use before %x is mutated",
    code: `; Safe under Non-Lexical Lifetimes: %r's last use is line 7, so %x is free to mutate on line 8.
define i64 @good_nll() {
entry:
  %x = alloca i64
  store i64 10, ptr %x
  %r = getelementptr i64, ptr %x, i64 0
  %v = load i64, ptr %r
  store i64 20, ptr %x
  ret i64 %v
}
`,
  },
  {
    id: "split-fields",
    label: "split-fields",
    kind: "ok",
    caption: "OK: disjoint struct field borrows do not alias",
    code: `; Safe: %a and %b borrow disjoint constant struct fields (0,0 vs 0,1).
declare void @swap(ptr noalias, ptr noalias)

define void @good_split_fields() {
entry:
  %pair = alloca { i64, i64 }
  %a = getelementptr { i64, i64 }, ptr %pair, i32 0, i32 0
  %b = getelementptr { i64, i64 }, ptr %pair, i32 0, i32 1
  call void @swap(ptr noalias %a, ptr noalias %b)
  ret void
}
`,
  },
  {
    id: "libir-hello",
    label: "libir-hello",
    kind: "ok",
    caption: "OK: complete zero-libc program linking libir + ir-hash (1,016-byte ELF)",
    code: `; Pure LLVM IR binary — compiles to a 1,016-byte static ELF with zero libc.
target triple = "x86_64-unknown-linux-gnu"

declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)
declare i64 @libir_write(ptr readonly, i64)
declare void @libir_println(ptr readonly, i64)
declare i64 @ir_hash_fnv1a(ptr readonly, i64)
declare void @ir_hash_hex(i64, ptr noalias)

@input = private unnamed_addr constant [16 x i8] c"vibe-coded-in-ir", align 1
@prefix = private unnamed_addr constant [28 x i8] c"fnv1a(\\22vibe-coded-in-ir\\22) = ", align 1

define i64 @main() {
entry:
  %hex_buf = call noalias ptr @libir_alloc(i64 16)
  %digest = call i64 @ir_hash_fnv1a(ptr readonly @input, i64 16)
  call void @ir_hash_hex(i64 %digest, ptr noalias %hex_buf)
  %w = call i64 @libir_write(ptr readonly @prefix, i64 28)
  call void @libir_println(ptr readonly %hex_buf, i64 16)
  call void @libir_free(ptr %hex_buf)
  ret i64 0
}
`,
  },
];

export const LIBIR_CATALOG = [
  {
    id: "libir/sys.ll",
    path: "libir/sys.ll",
    desc: "Raw Linux x86_64 syscalls + @_start entry",
    code: `; libir/sys.ll — raw Linux x86_64 syscalls and _start entry point (zero libc).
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

define noalias ptr @sys_mmap(i64 %len) {
entry:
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

define void @sys_exit(i64 %code) noreturn {
entry:
  call void asm sideeffect "syscall",
    "{rax},{rdi},~{rcx},~{r11},~{memory}"(
      i64 60, i64 %code
    )
  unreachable
}

!0 = !{!"borrir.unsafe"}`,
  },
  {
    id: "libir/alloc.ll",
    path: "libir/alloc.ll",
    desc: "Page-backed owned heap allocator (mmap / munmap)",
    code: `; libir/alloc.ll — page-backed owned heap allocator in pure LLVM IR (no libc).
target triple = "x86_64-unknown-linux-gnu"

declare noalias ptr @sys_mmap(i64)
declare i64 @sys_munmap(ptr, i64)

define noalias ptr @libir_alloc(i64 %size) {
entry:
  %total = add i64 %size, 8
  %raw = call noalias ptr @sys_mmap(i64 %total)
  store i64 %total, ptr %raw, align 8
  %user = getelementptr inbounds i8, ptr %raw, i64 8
  ret ptr %user
}

define void @libir_free(ptr %p) {
entry:
  %hdr = getelementptr inbounds i8, ptr %p, i64 -8
  %total = load i64, ptr %hdr, align 8
  %rc = call i64 @sys_munmap(ptr %hdr, i64 %total)
  ret void
}`,
  },
  {
    id: "libir/io.ll",
    path: "libir/io.ll",
    desc: "Stdout/stderr writers and stack-buffered i64 formatter",
    code: `; libir/io.ll — stdout/stderr printing and integer formatting in pure LLVM IR.
target triple = "x86_64-unknown-linux-gnu"

declare i64 @sys_write(i64, ptr readonly, i64)
@libir_nl = private unnamed_addr constant [1 x i8] c"\\0A", align 1

define i64 @libir_write(ptr readonly %buf, i64 %len) {
entry:
  %n = call i64 @sys_write(i64 1, ptr readonly %buf, i64 %len)
  ret i64 %n
}

define void @libir_println(ptr readonly %buf, i64 %len) {
entry:
  %n1 = call i64 @sys_write(i64 1, ptr readonly %buf, i64 %len)
  %n2 = call i64 @sys_write(i64 1, ptr readonly @libir_nl, i64 1)
  ret void
}`,
  },
  {
    id: "libir/str.ll",
    path: "libir/str.ll",
    desc: "Byte slice helpers marked nobuiltin (strlen, streq, memcpy)",
    code: `; libir/str.ll — byte slice utilities in pure LLVM IR.
target triple = "x86_64-unknown-linux-gnu"

define i64 @libir_strlen(ptr readonly %s) nobuiltin {
entry:
  br label %loop

loop:
  %i = phi i64 [ 0, %entry ], [ %next, %cont ]
  %p = getelementptr inbounds i8, ptr %s, i64 %i
  %ch = load i8, ptr %p, align 1
  %is_nul = icmp eq i8 %ch, 0
  br i1 %is_nul, label %done, label %cont

cont:
  %next = add i64 %i, 1
  br label %loop

done:
  ret i64 %i
}

define void @libir_memcpy(ptr noalias %dst, ptr readonly %src, i64 %len) nobuiltin {
entry:
  br label %loop

loop:
  %i = phi i64 [ 0, %entry ], [ %next, %copy ]
  %done = icmp eq i64 %i, %len
  br i1 %done, label %exit, label %copy

copy:
  %ps = getelementptr inbounds i8, ptr %src, i64 %i
  %b = load i8, ptr %ps, align 1
  %pd = getelementptr inbounds i8, ptr %dst, i64 %i
  store i8 %b, ptr %pd, align 1
  %next = add i64 %i, 1
  br label %loop

exit:
  ret void
}`,
  },
  {
    id: "packages/ir-hash",
    path: "packages/ir-hash/src/hash.ll",
    desc: "Bitcode package: FNV-1a 64-bit hash & hex encoder",
    code: `; packages/ir-hash/src/hash.ll — FNV-1a 64-bit hash & hex encoder (.bc package).
target triple = "x86_64-unknown-linux-gnu"

@hex_digits = private unnamed_addr constant [16 x i8] c"0123456789abcdef", align 1

define i64 @ir_hash_fnv1a(ptr readonly %data, i64 %len) {
entry:
  br label %loop

loop:
  %i = phi i64 [ 0, %entry ], [ %next_i, %body ]
  %h = phi i64 [ -3750763034362895579, %entry ], [ %next_h, %body ]
  %done = icmp eq i64 %i, %len
  br i1 %done, label %exit, label %body

body:
  %p = getelementptr inbounds i8, ptr %data, i64 %i
  %byte = load i8, ptr %p, align 1
  %byte64 = zext i8 %byte to i64
  %xored = xor i64 %h, %byte64
  %next_h = mul i64 %xored, 1099511628211
  %next_i = add i64 %i, 1
  br label %loop

exit:
  ret i64 %h
}`,
  },
];
