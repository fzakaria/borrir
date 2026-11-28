; libir/io.ll — stdout/stderr printing and integer formatting in pure LLVM IR.
target triple = "x86_64-unknown-linux-gnu"

declare i64 @sys_write(i64, ptr readonly, i64)

@libir_nl = private unnamed_addr constant [1 x i8] c"\0A", align 1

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
}

define void @libir_eprintln(ptr readonly %buf, i64 %len) {
entry:
  %n1 = call i64 @sys_write(i64 2, ptr readonly %buf, i64 %len)
  %n2 = call i64 @sys_write(i64 2, ptr readonly @libir_nl, i64 1)
  ret void
}

; Formats a signed 64-bit integer into a stack buffer and writes it to stdout.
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
