//! `borrir` — Borrow checker, zero-libc LLVM IR compiler, and bitcode package manager.

mod libir;
mod manifest;
mod sha256;
mod toolchain;

use std::env;
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use borrir_core::{CheckOptions, check_ir, render_dot, render_json, render_text};
use manifest::{DependencySpec, LockEntry, load_manifest, write_lockfile};
use sha256::sha256_hex;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        print_usage();
        return ExitCode::SUCCESS;
    }
    if matches!(args[0].as_str(), "-V" | "--version") {
        println!("borrir {VERSION}");
        return ExitCode::SUCCESS;
    }

    let result = match args[0].as_str() {
        "check" => cmd_check(&args[1..]),
        "graph" => cmd_graph(&args[1..]),
        "build" => cmd_build(&args[1..]).map(|_| ()),
        "run" => cmd_run(&args[1..]),
        "pkg" => cmd_pkg(&args[1..]),
        other => Err(format!(
            "unknown subcommand `{other}` (run `borrir --help` for usage)"
        )),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            if !msg.is_empty() {
                eprintln!("borrir: {msg}");
            }
            ExitCode::FAILURE
        }
    }
}

fn print_usage() {
    println!(
        "borrir {VERSION} — Borrow checker, zero-libc LLVM IR toolchain, and bitcode package manager

USAGE:
  borrir check <file.ll|file.bc|dir>... [--format text|json|dot] [--strict] [--no-color]
  borrir graph <file.ll|file.bc>
  borrir build [dir] [-o <output>] [--opt 0|1|2|3] [--emit-bc] [--no-check]
  borrir run   [dir] [--opt 0|1|2|3] [-- <args...>]
  borrir pkg init <name>
  borrir pkg pack [dir] [-o <dir>]
  borrir pkg verify <package.bc> [--sha256 <expected>]
  borrir pkg list [dir]"
    );
}

fn cmd_check(args: &[String]) -> Result<(), String> {
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut format = "text".to_string();
    let mut strict = false;
    let mut color = std::io::stdout().is_terminal();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--format" | "-f" => {
                i += 1;
                format = args
                    .get(i)
                    .ok_or("missing value for --format (expected text, json, or dot)")?
                    .clone();
            }
            "--strict" => strict = true,
            "--no-color" => color = false,
            "--color" => color = true,
            s if s.starts_with('-') => return Err(format!("unknown option `{s}`")),
            p => paths.push(PathBuf::from(p)),
        }
        i += 1;
    }

    if paths.is_empty() {
        return Err("usage: borrir check <file.ll|file.bc|dir>...".to_string());
    }

    let mut files = Vec::new();
    for p in paths {
        collect_ir_files(&p, &mut files)?;
    }
    if files.is_empty() {
        return Err("no `.ll` or `.bc` files found".to_string());
    }

    let opts = CheckOptions {
        deny_warnings: strict,
    };
    let mut any_error = false;
    for path in files {
        let source = read_ir_source(&path)?;
        let display = path.display().to_string();
        let res = check_ir(&display, &source, &opts);
        if !res.is_ok() {
            any_error = true;
        }
        match format.as_str() {
            "text" => print!("{}", render_text(&res, color)),
            "json" => println!("{}", render_json(&res)),
            "dot" => print!("{}", render_dot(&res)),
            other => return Err(format!("unknown format `{other}` (expected text|json|dot)")),
        }
    }

    if any_error {
        Err(String::new())
    } else {
        Ok(())
    }
}

fn cmd_graph(args: &[String]) -> Result<(), String> {
    let path = args
        .first()
        .ok_or("usage: borrir graph <file.ll|file.bc>")?;
    let p = Path::new(path);
    let source = read_ir_source(p)?;
    let res = check_ir(path, &source, &CheckOptions::default());
    print!("{}", render_dot(&res));
    Ok(())
}

fn cmd_build(args: &[String]) -> Result<PathBuf, String> {
    let mut dir = PathBuf::from(".");
    let mut out_override: Option<PathBuf> = None;
    let mut opt_level: u8 = 2;
    let mut emit_bc = false;
    let mut skip_check = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => {
                i += 1;
                out_override = Some(PathBuf::from(
                    args.get(i).ok_or("missing path after -o/--output")?,
                ));
            }
            "--opt" | "-O" => {
                i += 1;
                let s = args.get(i).ok_or("missing level after --opt")?;
                opt_level = s
                    .parse::<u8>()
                    .map_err(|_| format!("invalid --opt level `{s}` (expected 0..=3)"))?;
                if opt_level > 3 {
                    return Err(format!(
                        "invalid --opt level `{opt_level}` (expected 0..=3)"
                    ));
                }
            }
            "--emit-bc" => emit_bc = true,
            "--no-check" => skip_check = true,
            s if s.starts_with('-') => return Err(format!("unknown option `{s}`")),
            p => dir = PathBuf::from(p),
        }
        i += 1;
    }

    let manifest = load_manifest(&dir)?;
    let build_dir = dir.join(".borrir");
    fs::create_dir_all(&build_dir)
        .map_err(|e| format!("failed to create {}: {e}", build_dir.display()))?;

    let mut bc_inputs: Vec<PathBuf> = Vec::new();
    let mut lock_entries: Vec<LockEntry> = Vec::new();
    let opts = CheckOptions::default();
    let color = std::io::stderr().is_terminal();

    // 1. Resolve, borrow-check, and assemble dependencies.
    for (dep_name, spec) in &manifest.dependencies {
        match spec {
            DependencySpec::Builtin => {
                if dep_name != "libir" {
                    return Err(format!("unknown builtin package `{dep_name}`"));
                }
                let libir_dir = build_dir.join("libir");
                fs::create_dir_all(&libir_dir)
                    .map_err(|e| format!("failed to create {}: {e}", libir_dir.display()))?;
                let mut hash_buf = Vec::new();
                let mut mod_names = Vec::new();
                for m in libir::LIBIR_MODULES {
                    if !skip_check {
                        let res = check_ir(m.filename, m.source, &opts);
                        if !res.is_ok() {
                            eprint!("{}", render_text(&res, color));
                            return Err(format!("builtin `{}` failed borrow check", m.filename));
                        }
                    }
                    let ll_path = libir_dir.join(format!("{}.ll", m.name));
                    let bc_path = libir_dir.join(format!("{}.bc", m.name));
                    fs::write(&ll_path, m.source)
                        .map_err(|e| format!("failed to write {}: {e}", ll_path.display()))?;
                    toolchain::llvm_as(&ll_path, &bc_path)?;
                    hash_buf.extend_from_slice(m.source.as_bytes());
                    mod_names.push(m.filename.to_string());
                    bc_inputs.push(bc_path);
                }
                lock_entries.push(LockEntry {
                    name: "libir".to_string(),
                    source: "builtin".to_string(),
                    sha256: sha256_hex(&hash_buf),
                    modules: mod_names,
                });
            }
            DependencySpec::Path(rel) => {
                let dep_dir = dir.join(rel);
                let dep_manifest = load_manifest(&dep_dir)?;
                let entry_ll = dep_dir.join(&dep_manifest.entry);
                let src = fs::read_to_string(&entry_ll)
                    .map_err(|e| format!("failed to read {}: {e}", entry_ll.display()))?;
                if !skip_check {
                    let res = check_ir(&entry_ll.display().to_string(), &src, &opts);
                    if !res.is_ok() {
                        eprint!("{}", render_text(&res, color));
                        return Err(format!("dependency `{dep_name}` failed borrow check"));
                    }
                }
                let dep_bc = build_dir.join(format!("dep-{dep_name}.bc"));
                toolchain::llvm_as(&entry_ll, &dep_bc)?;
                let bc_bytes = fs::read(&dep_bc)
                    .map_err(|e| format!("failed to read {}: {e}", dep_bc.display()))?;
                lock_entries.push(LockEntry {
                    name: dep_name.clone(),
                    source: format!("path:{}", rel.display()),
                    sha256: sha256_hex(&bc_bytes),
                    modules: vec![dep_manifest.entry],
                });
                bc_inputs.push(dep_bc);
            }
            DependencySpec::Bitcode { path, sha256 } => {
                let bc_path = dir.join(path);
                let bc_bytes = fs::read(&bc_path)
                    .map_err(|e| format!("failed to read {}: {e}", bc_path.display()))?;
                let actual = sha256_hex(&bc_bytes);
                if let Some(expected) = sha256
                    && &actual != expected
                {
                    return Err(format!(
                        "sha256 mismatch for `{dep_name}` ({}): expected {expected}, got {actual}",
                        bc_path.display()
                    ));
                }
                if !skip_check {
                    let dis = toolchain::llvm_dis_to_string(&bc_path)?;
                    let res = check_ir(&bc_path.display().to_string(), &dis, &opts);
                    if !res.is_ok() {
                        eprint!("{}", render_text(&res, color));
                        return Err(format!(
                            "bitcode dependency `{dep_name}` failed borrow check"
                        ));
                    }
                }
                lock_entries.push(LockEntry {
                    name: dep_name.clone(),
                    source: format!("bc:{}", path.display()),
                    sha256: actual,
                    modules: vec![path.display().to_string()],
                });
                bc_inputs.push(bc_path);
            }
        }
    }

    // 2. Borrow-check and assemble the project's own entry IR.
    let entry_ll = dir.join(&manifest.entry);
    let entry_src = fs::read_to_string(&entry_ll)
        .map_err(|e| format!("failed to read {}: {e}", entry_ll.display()))?;
    if !skip_check {
        let res = check_ir(&entry_ll.display().to_string(), &entry_src, &opts);
        if !res.is_ok() {
            eprint!("{}", render_text(&res, color));
            return Err("borrow check failed; aborting build".to_string());
        }
    }
    let entry_bc = build_dir.join(format!("{}.entry.bc", manifest.name));
    toolchain::llvm_as(&entry_ll, &entry_bc)?;
    bc_inputs.push(entry_bc);

    // 3. Link all verified `.bc` modules via `llvm-link` and optimize with `opt`.
    let linked_bc = build_dir.join(format!("{}.linked.bc", manifest.name));
    toolchain::llvm_link(&bc_inputs, &linked_bc)?;

    let opt_bc = if opt_level > 0 {
        let p = build_dir.join(format!("{}.opt.bc", manifest.name));
        toolchain::llvm_opt(&linked_bc, &p, opt_level)?;
        p
    } else {
        linked_bc.clone()
    };

    write_lockfile(&dir, &lock_entries)?;

    if emit_bc || manifest.kind == "lib" {
        let out = out_override.unwrap_or_else(|| build_dir.join(format!("{}.bc", manifest.name)));
        fs::copy(&opt_bc, &out).map_err(|e| format!("failed to write {}: {e}", out.display()))?;
        eprintln!("borrir: built bitcode {}", out.display());
        return Ok(out);
    }

    // 4. Lower to native object with `llc` and link zero-libc static ELF with `ld.lld`.
    let obj_path = build_dir.join(format!("{}.o", manifest.name));
    toolchain::llc_object(&opt_bc, &obj_path, opt_level)?;

    let out_bin = out_override.unwrap_or_else(|| build_dir.join(&manifest.name));
    toolchain::lld_link_static(&obj_path, &out_bin)?;
    let size = fs::metadata(&out_bin).map(|m| m.len()).unwrap_or(0);
    eprintln!(
        "borrir: built {} ({} bytes, zero-libc static ELF)",
        out_bin.display(),
        size
    );
    Ok(out_bin)
}

fn cmd_run(args: &[String]) -> Result<(), String> {
    let split_pos = args.iter().position(|a| a == "--");
    let (build_args, prog_args) = match split_pos {
        Some(pos) => (&args[..pos], &args[pos + 1..]),
        None => (args, &[][..]),
    };

    let bin = cmd_build(build_args)?;
    let status = Command::new(&bin)
        .args(prog_args)
        .status()
        .map_err(|e| format!("failed to run {}: {e}", bin.display()))?;
    if !status.success() {
        return Err(format!(
            "program exited with status {}",
            status.code().unwrap_or(-1)
        ));
    }
    Ok(())
}

fn cmd_pkg(args: &[String]) -> Result<(), String> {
    let Some(sub) = args.first() else {
        return Err("usage: borrir pkg <init|pack|verify|list>".to_string());
    };
    match sub.as_str() {
        "init" => pkg_init(&args[1..]),
        "pack" => pkg_pack(&args[1..]),
        "verify" => pkg_verify(&args[1..]),
        "list" => pkg_list(&args[1..]),
        other => Err(format!("unknown `pkg` subcommand `{other}`")),
    }
}

fn pkg_init(args: &[String]) -> Result<(), String> {
    let name = args.first().ok_or("usage: borrir pkg init <name>")?;
    let root = Path::new(name);
    let src_dir = root.join("src");
    fs::create_dir_all(&src_dir)
        .map_err(|e| format!("failed to create {}: {e}", src_dir.display()))?;

    let toml = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nkind = \"bin\"\nentry = \"src/main.ll\"\n\n[dependencies]\nlibir = {{ builtin = true }}\n"
    );
    let main_ll = r#"; Pure LLVM IR binary — no C, no Rust, no libc.
target triple = "x86_64-unknown-linux-gnu"

declare void @libir_println(ptr readonly, i64)

@greeting = private unnamed_addr constant [25 x i8] c"hello from borrow-checked IR", align 1

define i64 @main() {
entry:
  call void @libir_println(ptr readonly @greeting, i64 25)
  ret i64 0
}
"#;
    fs::write(root.join("borrir.toml"), toml)
        .map_err(|e| format!("failed to write borrir.toml: {e}"))?;
    fs::write(src_dir.join("main.ll"), main_ll)
        .map_err(|e| format!("failed to write src/main.ll: {e}"))?;
    println!("borrir: initialized pure-IR project in `{name}/`");
    Ok(())
}

fn pkg_pack(args: &[String]) -> Result<(), String> {
    let mut dir = PathBuf::from(".");
    let mut out_dir: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out-dir" => {
                i += 1;
                out_dir = Some(PathBuf::from(args.get(i).ok_or("missing path after -o")?));
            }
            p => dir = PathBuf::from(p),
        }
        i += 1;
    }

    let manifest = load_manifest(&dir)?;
    let entry_ll = dir.join(&manifest.entry);
    let src = fs::read_to_string(&entry_ll)
        .map_err(|e| format!("failed to read {}: {e}", entry_ll.display()))?;
    let res = check_ir(
        &entry_ll.display().to_string(),
        &src,
        &CheckOptions::default(),
    );
    if !res.is_ok() {
        eprint!("{}", render_text(&res, std::io::stderr().is_terminal()));
        return Err("cannot pack bitcode package: borrow check failed".to_string());
    }

    let dist = out_dir.unwrap_or_else(|| dir.join("dist"));
    fs::create_dir_all(&dist).map_err(|e| format!("failed to create {}: {e}", dist.display()))?;
    let bc_name = format!("{}-{}.bc", manifest.name, manifest.version);
    let bc_path = dist.join(&bc_name);
    toolchain::llvm_as(&entry_ll, &bc_path)?;

    let bytes =
        fs::read(&bc_path).map_err(|e| format!("failed to read {}: {e}", bc_path.display()))?;
    let digest = sha256_hex(&bytes);
    let meta = format!(
        "{{\n  \"name\": \"{}\",\n  \"version\": \"{}\",\n  \"description\": \"{}\",\n  \"artifact\": \"{bc_name}\",\n  \"bytes\": {},\n  \"sha256\": \"{digest}\",\n  \"borrir_verified\": true\n}}\n",
        manifest.name,
        manifest.version,
        manifest.description,
        bytes.len()
    );
    let meta_path = dist.join(format!(
        "{}-{}.borrir-pkg.json",
        manifest.name, manifest.version
    ));
    fs::write(&meta_path, meta)
        .map_err(|e| format!("failed to write {}: {e}", meta_path.display()))?;

    println!(
        "borrir: packed {} ({} bytes, sha256:{})",
        bc_path.display(),
        bytes.len(),
        digest
    );
    Ok(())
}

fn pkg_verify(args: &[String]) -> Result<(), String> {
    let mut bc_path: Option<PathBuf> = None;
    let mut expected_sha: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--sha256" => {
                i += 1;
                expected_sha = Some(args.get(i).ok_or("missing value after --sha256")?.clone());
            }
            p => bc_path = Some(PathBuf::from(p)),
        }
        i += 1;
    }
    let path = bc_path.ok_or("usage: borrir pkg verify <package.bc> [--sha256 <hash>]")?;
    let bytes = fs::read(&path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let actual = sha256_hex(&bytes);
    if let Some(exp) = expected_sha
        && exp != actual
    {
        return Err(format!(
            "sha256 mismatch for {}: expected {exp}, got {actual}",
            path.display()
        ));
    }
    let ir = toolchain::llvm_dis_to_string(&path)?;
    let res = check_ir(&path.display().to_string(), &ir, &CheckOptions::default());
    if !res.is_ok() {
        eprint!("{}", render_text(&res, std::io::stderr().is_terminal()));
        return Err("bitcode package failed borrIR verification".to_string());
    }
    println!(
        "borrir: verified {} ({} functions, {} bytes, sha256:{})",
        path.display(),
        res.functions_checked,
        bytes.len(),
        actual
    );
    Ok(())
}

fn pkg_list(args: &[String]) -> Result<(), String> {
    let dir = args
        .first()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let manifest = load_manifest(&dir)?;
    println!(
        "{} {} ({})",
        manifest.name, manifest.version, manifest.entry
    );
    for (name, spec) in &manifest.dependencies {
        match spec {
            DependencySpec::Builtin => {
                println!(
                    "  ├── {name} (builtin: {} modules)",
                    libir::LIBIR_MODULES.len()
                );
                for m in libir::LIBIR_MODULES {
                    println!("  │   └── {} ({} bytes)", m.filename, m.source.len());
                }
            }
            DependencySpec::Path(p) => {
                println!("  ├── {name} (path: {})", p.display());
            }
            DependencySpec::Bitcode { path, sha256 } => {
                let h = sha256.as_deref().unwrap_or("unpinned");
                println!("  ├── {name} (bc: {}, sha256: {h})", path.display());
            }
        }
    }
    Ok(())
}

fn collect_ir_files(path: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if path.is_file() {
        out.push(path.to_path_buf());
        return Ok(());
    }
    if path.is_dir() {
        let mut entries: Vec<PathBuf> = fs::read_dir(path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        entries.sort();
        for entry in entries {
            if entry.is_dir() {
                if entry
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with('.'))
                    .unwrap_or(false)
                {
                    continue;
                }
                collect_ir_files(&entry, out)?;
            } else if matches!(
                entry.extension().and_then(|e| e.to_str()),
                Some("ll" | "bc")
            ) {
                out.push(entry);
            }
        }
        return Ok(());
    }
    Err(format!("path not found: {}", path.display()))
}

fn read_ir_source(path: &Path) -> Result<String, String> {
    if path.extension().and_then(|e| e.to_str()) == Some("bc") {
        toolchain::llvm_dis_to_string(path)
    } else {
        fs::read_to_string(path).map_err(|e| format!("failed to read {}: {e}", path.display()))
    }
}
