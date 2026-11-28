; examples/prime-sieve/src/main.ll — Sieve of Eratosthenes up to 10,000,000 in pure LLVM IR.
; Uses @libir_alloc (mmap) and @libir_free (munmap), zero libc, 100% borrow-checked.
target triple = "x86_64-unknown-linux-gnu"

declare noalias ptr @libir_alloc(i64)
declare void @libir_free(ptr)
declare i64 @libir_write(ptr readonly, i64)
declare void @libir_write_i64(i64)

@label = private unnamed_addr constant [21 x i8] c"primes <= 10000000 = ", align 1
@nl = private unnamed_addr constant [1 x i8] c"\0A", align 1

; Marks composites in borrowed mutable buffer (0 = prime, 1 = composite; mmap starts zeroed!).
define i64 @count_primes(ptr noalias %flags, i64 %limit) {
entry:
  br label %outer

outer:
  %p = phi i64 [ 2, %entry ], [ %p_next, %outer_latch ]
  %p2 = mul i64 %p, %p
  %done_outer = icmp sgt i64 %p2, %limit
  br i1 %done_outer, label %count_init, label %check_prime

check_prime:
  %pp = getelementptr inbounds i8, ptr %flags, i64 %p
  %is_comp = load i8, ptr %pp, align 1
  %is_prime = icmp eq i8 %is_comp, 0
  br i1 %is_prime, label %mark_loop, label %outer_latch

mark_loop:
  %m = phi i64 [ %p2, %check_prime ], [ %m_next, %mark_loop ]
  %mp = getelementptr inbounds i8, ptr %flags, i64 %m
  store i8 1, ptr %mp, align 1
  %m_next = add i64 %m, %p
  %more_mark = icmp sle i64 %m_next, %limit
  br i1 %more_mark, label %mark_loop, label %outer_latch

outer_latch:
  %p_next = add i64 %p, 1
  br label %outer

count_init:
  br label %count_loop

count_loop:
  %i = phi i64 [ 2, %count_init ], [ %i_next, %count_loop ]
  %acc = phi i64 [ 0, %count_init ], [ %acc_next, %count_loop ]
  %ip = getelementptr inbounds i8, ptr %flags, i64 %i
  %v = load i8, ptr %ip, align 1
  %z = icmp eq i8 %v, 0
  %inc = zext i1 %z to i64
  %acc_next = add i64 %acc, %inc
  %i_next = add i64 %i, 1
  %more = icmp sle i64 %i_next, %limit
  br i1 %more, label %count_loop, label %done

done:
  ret i64 %acc_next
}

define i64 @main() {
entry:
  %buf = call noalias ptr @libir_alloc(i64 10000001)
  %cnt = call i64 @count_primes(ptr noalias %buf, i64 10000000)
  %w1 = call i64 @libir_write(ptr readonly @label, i64 21)
  call void @libir_write_i64(i64 %cnt)
  %w2 = call i64 @libir_write(ptr readonly @nl, i64 1)
  call void @libir_free(ptr %buf)
  ret i64 0
}
