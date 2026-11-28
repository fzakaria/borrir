; packages/ir-hash/src/hash.ll — FNV-1a 64-bit hash and hex encoder in pure LLVM IR.
target triple = "x86_64-unknown-linux-gnu"

@hex_digits = private unnamed_addr constant [16 x i8] c"0123456789abcdef", align 1

; Computes the 64-bit FNV-1a hash of a borrowed byte slice.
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
}

; Writes 16 lowercase ASCII hex characters for `%hash` into caller-provided `%out`.
define void @ir_hash_hex(i64 %hash, ptr noalias %out) {
entry:
  br label %loop

loop:
  %i = phi i64 [ 0, %entry ], [ %next_i, %body ]
  %done = icmp eq i64 %i, 16
  br i1 %done, label %exit, label %body

body:
  %inv = sub i64 15, %i
  %shift = shl i64 %inv, 2
  %shifted = lshr i64 %hash, %shift
  %nibble = and i64 %shifted, 15
  %hp = getelementptr inbounds [16 x i8], ptr @hex_digits, i64 0, i64 %nibble
  %ch = load i8, ptr %hp, align 1
  %dp = getelementptr inbounds i8, ptr %out, i64 %i
  store i8 %ch, ptr %dp, align 1
  %next_i = add i64 %i, 1
  br label %loop

exit:
  ret void
}
