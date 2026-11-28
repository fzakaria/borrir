; E0001 + E0007: 4-way switch packet handler with use-after-move in one case and leak in default.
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
  ret i64 -1
}
