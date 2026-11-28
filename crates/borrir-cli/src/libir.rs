//! Embedded pure-LLVM-IR standard library (`libir`).

pub struct LibirModule {
    pub name: &'static str,
    pub filename: &'static str,
    pub source: &'static str,
}

pub const LIBIR_MODULES: &[LibirModule] = &[
    LibirModule {
        name: "sys",
        filename: "libir/sys.ll",
        source: include_str!("../../../libir/sys.ll"),
    },
    LibirModule {
        name: "alloc",
        filename: "libir/alloc.ll",
        source: include_str!("../../../libir/alloc.ll"),
    },
    LibirModule {
        name: "io",
        filename: "libir/io.ll",
        source: include_str!("../../../libir/io.ll"),
    },
    LibirModule {
        name: "str",
        filename: "libir/str.ll",
        source: include_str!("../../../libir/str.ll"),
    },
];
