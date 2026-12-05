//! Zero-dependency WebAssembly bridge for `borrir-core`.
//!
//! Exports a minimal C-ABI surface (`borrir_alloc`, `borrir_dealloc`,
//! `borrir_check_json`) so the static site can run the exact same borrow
//! checker directly in the browser with no `wasm-bindgen` glue.

use std::alloc::{Layout, alloc, dealloc};
use std::slice;

use borrir_core::{CheckOptions, check_ir, render_json};

#[unsafe(no_mangle)]
pub extern "C" fn borrir_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return std::ptr::null_mut();
    }
    let layout = Layout::from_size_align(len, 1).expect("valid layout");
    // SAFETY: layout size is non-zero.
    unsafe { alloc(layout) }
}

// The `wasm32` host owns these raw pointers; the C ABI cannot express lifetimes, so the
// dereference contract is documented in the SAFETY comments instead of the type system.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[unsafe(no_mangle)]
pub extern "C" fn borrir_dealloc(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    let layout = Layout::from_size_align(len, 1).expect("valid layout");
    // SAFETY: caller passes pointer previously returned by `borrir_alloc` or `borrir_check_json`.
    unsafe { dealloc(ptr, layout) }
}

/// Borrow-checks UTF-8 LLVM IR source at `(src_ptr, src_len)` and returns a packed
/// `u64` containing `(result_ptr << 32) | result_len` pointing to a UTF-8 JSON buffer.
/// Caller frees the result buffer with `borrir_dealloc(result_ptr, result_len)`.
#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[unsafe(no_mangle)]
pub extern "C" fn borrir_check_json(src_ptr: *const u8, src_len: usize, strict: u32) -> u64 {
    let input = if src_ptr.is_null() || src_len == 0 {
        ""
    } else {
        // SAFETY: host allocated and wrote `src_len` bytes before calling.
        let bytes = unsafe { slice::from_raw_parts(src_ptr, src_len) };
        std::str::from_utf8(bytes).unwrap_or("")
    };

    let opts = CheckOptions {
        deny_warnings: strict != 0,
        ..Default::default()
    };
    let res = check_ir("playground.ll", input, &opts);
    let json = render_json(&res);
    let out_bytes = json.as_bytes();
    let out_len = out_bytes.len();
    let out_ptr = borrir_alloc(out_len);
    if !out_ptr.is_null() {
        // SAFETY: `out_ptr` has `out_len` writable bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(out_bytes.as_ptr(), out_ptr, out_len);
        }
    }
    ((out_ptr as usize as u64) << 32) | (out_len as u64)
}
