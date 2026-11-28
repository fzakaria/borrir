//! Wrappers around LLVM command-line tools (`llvm-as`, `llvm-dis`, `llvm-link`, `opt`, `llc`, `ld.lld`).

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn tool_path(name: &str) -> PathBuf {
    if let Ok(dir) = env::var("BORRIR_LLVM_BIN") {
        let candidate = Path::new(&dir).join(name);
        if candidate.exists() {
            return candidate;
        }
    }
    PathBuf::from(name)
}

fn run_tool(name: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let bin = tool_path(name);
    let output = Command::new(&bin).args(args).output().map_err(|e| {
        format!(
            "failed to execute `{}`: {e} (is LLVM on PATH?)",
            bin.display()
        )
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "`{} {}` failed (exit {}):\n{}",
            name,
            args.join(" "),
            output.status.code().unwrap_or(-1),
            stderr.trim()
        ));
    }
    Ok(output.stdout)
}

/// Assemble textual LLVM IR (`.ll`) into bitcode (`.bc`) via `llvm-as`.
pub fn llvm_as(input_ll: &Path, output_bc: &Path) -> Result<(), String> {
    run_tool(
        "llvm-as",
        &[
            input_ll.to_str().ok_or("non-utf8 path")?,
            "-o",
            output_bc.to_str().ok_or("non-utf8 path")?,
        ],
    )?;
    Ok(())
}

/// Disassemble LLVM bitcode (`.bc`) to textual LLVM IR (`.ll`) on stdout via `llvm-dis`.
pub fn llvm_dis_to_string(input_bc: &Path) -> Result<String, String> {
    let stdout = run_tool(
        "llvm-dis",
        &[input_bc.to_str().ok_or("non-utf8 path")?, "-o", "-"],
    )?;
    String::from_utf8(stdout).map_err(|e| format!("llvm-dis output was not valid UTF-8: {e}"))
}

/// Link one or more `.bc` files into a single linked bitcode module via `llvm-link`.
pub fn llvm_link(inputs: &[PathBuf], output_bc: &Path) -> Result<(), String> {
    let mut args: Vec<String> = inputs
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    args.push("-o".to_string());
    args.push(output_bc.to_string_lossy().into_owned());
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run_tool("llvm-link", &arg_refs)?;
    Ok(())
}

/// Optimize a linked `.bc` module with `opt -O<level>`.
pub fn llvm_opt(input_bc: &Path, output_bc: &Path, level: u8) -> Result<(), String> {
    let pass = format!("-passes=default<O{level}>");
    run_tool(
        "opt",
        &[
            &pass,
            input_bc.to_str().ok_or("non-utf8 path")?,
            "-o",
            output_bc.to_str().ok_or("non-utf8 path")?,
        ],
    )?;
    Ok(())
}

/// Lower bitcode `.bc` to a native ELF object file (`.o`) via `llc`.
pub fn llc_object(input_bc: &Path, output_obj: &Path, level: u8) -> Result<(), String> {
    let opt_flag = format!("-O{level}");
    run_tool(
        "llc",
        &[
            "-filetype=obj",
            "-relocation-model=static",
            "-function-sections",
            "-data-sections",
            &opt_flag,
            input_bc.to_str().ok_or("non-utf8 path")?,
            "-o",
            output_obj.to_str().ok_or("non-utf8 path")?,
        ],
    )?;
    Ok(())
}

/// Link an object file into a standalone zero-libc static Linux ELF binary via `ld.lld`.
pub fn lld_link_static(input_obj: &Path, output_bin: &Path) -> Result<(), String> {
    run_tool(
        "ld.lld",
        &[
            "-static",
            "-e",
            "_start",
            "--gc-sections",
            "-s",
            input_obj.to_str().ok_or("non-utf8 path")?,
            "-o",
            output_bin.to_str().ok_or("non-utf8 path")?,
        ],
    )?;
    Ok(())
}
