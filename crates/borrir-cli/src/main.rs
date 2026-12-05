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
use manifest::{DependencySpec, LockEntry, LockFile, load_manifest, write_lockfile};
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
  borrir check <file.ll|file.bc|dir>... [--format text|json|dot] [--strict] [--escape-on-call] [--assume-external-reads] [--no-color]
  borrir graph <file.ll|file.bc>
  borrir build [dir] [-o <output>] [--opt 0|1|2|3] [--emit-bc] [--no-check] [--update-lock]
  borrir run   [dir] [--opt 0|1|2|3] [-- <args...>]
  borrir pkg init <name>
  borrir pkg pack [dir] [-o <dir>]
  borrir pkg verify <package.bc> [--sha256 <expected>]
  borrir pkg list [dir]

CHECK OPTIONS:
  --strict                 Report warnings as errors
  --escape-on-call         Passing an owned pointer to a parameter that may capture it hands
                           ownership over, so the pointer is not reported as leaked (E0007)
  --assume-external-reads  A call to a function with no body in the module only reads the pointer
                           arguments it does not free or move, unless one is `writeonly` or
                           `borrir.mut`. Such an argument may be a constant or `readonly` pointer
                           (no E0004), and may alias another such argument (no E0003) or a live
                           borrow (no E0006)"
    );
}

/// The arguments of one subcommand, split into flags with their value (if the flag takes one) and
/// positionals in order.
///
/// Each subcommand used to re-implement "if this flag takes the next argument, consume it" and its
/// own unknown-option error, so arity lived in five places.
struct ParsedArgs<'a> {
    flags: Vec<(&'a str, Option<&'a str>)>,
    positionals: Vec<&'a str>,
}

impl<'a> ParsedArgs<'a> {
    fn parse(args: &'a [String], value_flags: &[&str]) -> Result<Self, String> {
        let mut parsed = Self {
            flags: Vec::new(),
            positionals: Vec::new(),
        };
        let mut i = 0;
        while i < args.len() {
            let arg = args[i].as_str();
            if !arg.starts_with('-') {
                parsed.positionals.push(arg);
                i += 1;
            } else if value_flags.contains(&arg) {
                let value = args
                    .get(i + 1)
                    .ok_or_else(|| format!("missing value after `{arg}`"))?;
                parsed.flags.push((arg, Some(value.as_str())));
                i += 2;
            } else {
                parsed.flags.push((arg, None));
                i += 1;
            }
        }
        Ok(parsed)
    }

    /// The single positional, for subcommands that take at most one path.
    ///
    /// It used to take the last one, which meant `borrir build examples/x --emit-bc .` silently
    /// built `.` instead of `examples/x`.
    fn only_positional(&self) -> Result<Option<&'a str>, String> {
        match self.positionals.as_slice() {
            [] => Ok(None),
            [only] => Ok(Some(only)),
            many => Err(format!(
                "expected at most one path, got {}: {}",
                many.len(),
                many.join(" ")
            )),
        }
    }
}

fn cmd_check(args: &[String]) -> Result<(), String> {
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut format = "text".to_string();
    let mut strict = false;
    let mut escape_on_call = false;
    let mut assume_external_reads = false;
    let mut color = std::io::stdout().is_terminal();

    let parsed = ParsedArgs::parse(args, &["--format", "-f"])?;
    for (flag, value) in &parsed.flags {
        match *flag {
            "--format" | "-f" => format = value.unwrap_or_default().to_string(),
            "--strict" => strict = true,
            "--escape-on-call" => escape_on_call = true,
            "--assume-external-reads" => assume_external_reads = true,
            "--no-color" => color = false,
            "--color" => color = true,
            other => return Err(format!("unknown option `{other}`")),
        }
    }
    paths.extend(parsed.positionals.iter().map(PathBuf::from));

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
        escape_on_call,
        assume_external_reads,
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

/// One dependency resolved to bitcode: the artifacts to link, and the lockfile entry recording
/// what was verified. `libir` contributes four modules, the other dependency kinds one.
struct ResolvedDependency {
    bitcode: Vec<PathBuf>,
    lock: LockEntry,
}

/// Borrow-check one module and abort the build, printing its diagnostics, if it fails.
fn check_or_abort(
    file: &str,
    source: &str,
    subject: &str,
    opts: &CheckOptions,
) -> Result<(), String> {
    let res = check_ir(file, source, opts);
    if res.is_ok() {
        return Ok(());
    }
    eprint!("{}", render_text(&res, std::io::stderr().is_terminal()));
    Err(format!("{subject} failed borrow check"))
}

/// Resolve one dependency from `borrir.toml` into verified bitcode: check it (unless the caller
/// skipped checking), assemble or read it, and describe it for `borrir.lock`. The three kinds
/// differ only in where the source comes from and how it is hashed.
fn resolve_dependency(
    name: &str,
    spec: &DependencySpec,
    project_dir: &Path,
    build_dir: &Path,
    opts: &CheckOptions,
    skip_check: bool,
) -> Result<ResolvedDependency, String> {
    match spec {
        DependencySpec::Builtin => {
            if name != "libir" {
                return Err(format!("unknown builtin package `{name}`"));
            }
            let libir_dir = build_dir.join("libir");
            fs::create_dir_all(&libir_dir)
                .map_err(|e| format!("failed to create {}: {e}", libir_dir.display()))?;
            let mut hash_buf = Vec::new();
            let mut modules = Vec::new();
            let mut bitcode = Vec::new();
            for m in libir::LIBIR_MODULES {
                if !skip_check {
                    check_or_abort(
                        m.filename,
                        m.source,
                        &format!("builtin `{}`", m.filename),
                        opts,
                    )?;
                }
                let ll_path = libir_dir.join(format!("{}.ll", m.name));
                let bc_path = libir_dir.join(format!("{}.bc", m.name));
                fs::write(&ll_path, m.source)
                    .map_err(|e| format!("failed to write {}: {e}", ll_path.display()))?;
                toolchain::llvm_as(&ll_path, &bc_path)?;
                hash_buf.extend_from_slice(m.source.as_bytes());
                modules.push(m.filename.to_string());
                bitcode.push(bc_path);
            }
            Ok(ResolvedDependency {
                bitcode,
                lock: LockEntry {
                    name: "libir".to_string(),
                    source: "builtin".to_string(),
                    sha256: sha256_hex(&hash_buf),
                    modules,
                },
            })
        }
        DependencySpec::Path(rel) => {
            let dep_dir = project_dir.join(rel);
            let dep_manifest = load_manifest(&dep_dir)?;
            let entry_ll = dep_dir.join(&dep_manifest.entry);
            let src = fs::read_to_string(&entry_ll)
                .map_err(|e| format!("failed to read {}: {e}", entry_ll.display()))?;
            if !skip_check {
                check_or_abort(
                    &entry_ll.display().to_string(),
                    &src,
                    &format!("dependency `{name}`"),
                    opts,
                )?;
            }
            let dep_bc = build_dir.join(format!("dep-{name}.bc"));
            toolchain::llvm_as(&entry_ll, &dep_bc)?;
            Ok(ResolvedDependency {
                bitcode: vec![dep_bc],
                lock: LockEntry {
                    name: name.to_string(),
                    source: format!("path:{}", rel.display()),
                    // Hash the source, not the assembled .bc: `llvm-as` embeds the input path in
                    // the module, so the same dependency assembled as `examples/dep` and as `.`
                    // produced different bytes and refused to match its own lockfile.
                    sha256: sha256_hex(src.as_bytes()),
                    modules: vec![dep_manifest.entry],
                },
            })
        }
        DependencySpec::Bitcode { path, sha256 } => {
            let bc_path = project_dir.join(path);
            let bc_bytes = fs::read(&bc_path)
                .map_err(|e| format!("failed to read {}: {e}", bc_path.display()))?;
            let actual = sha256_hex(&bc_bytes);
            if let Some(expected) = sha256
                && &actual != expected
            {
                return Err(format!(
                    "sha256 mismatch for `{name}` ({}): expected {expected}, got {actual}",
                    bc_path.display()
                ));
            }
            // `borrir.toml`'s own `sha256` (above) is the shipping pin; the lockfile is the
            // independent second one, checked by `LockFile::accept` after this returns.
            if !skip_check {
                let dis = toolchain::llvm_dis_to_string(&bc_path)?;
                check_or_abort(
                    &bc_path.display().to_string(),
                    &dis,
                    &format!("bitcode dependency `{name}`"),
                    opts,
                )?;
            }
            Ok(ResolvedDependency {
                bitcode: vec![bc_path.clone()],
                lock: LockEntry {
                    name: name.to_string(),
                    source: format!("bc:{}", path.display()),
                    sha256: actual,
                    modules: vec![path.display().to_string()],
                },
            })
        }
    }
}

fn cmd_build(args: &[String]) -> Result<PathBuf, String> {
    let mut dir = PathBuf::from(".");
    let mut out_override: Option<PathBuf> = None;
    let mut opt_level: u8 = 2;
    let mut emit_bc = false;
    let mut skip_check = false;
    let mut update_lock = false;

    let parsed = ParsedArgs::parse(args, &["-o", "--output", "--opt", "-O"])?;
    for (flag, value) in &parsed.flags {
        match *flag {
            "-o" | "--output" => out_override = Some(PathBuf::from(value.unwrap_or_default())),
            "--opt" | "-O" => {
                let level = value.unwrap_or_default();
                opt_level = level
                    .parse::<u8>()
                    .ok()
                    .filter(|level| *level <= 3)
                    .ok_or_else(|| format!("invalid --opt level `{level}` (expected 0..=3)"))?;
            }
            "--emit-bc" => emit_bc = true,
            "--no-check" => skip_check = true,
            "--update-lock" => update_lock = true,
            other => return Err(format!("unknown option `{other}`")),
        }
    }
    if let Some(positional) = parsed.only_positional()? {
        dir = PathBuf::from(positional);
    }

    let manifest = load_manifest(&dir)?;
    let build_dir = dir.join(".borrir");
    fs::create_dir_all(&build_dir)
        .map_err(|e| format!("failed to create {}: {e}", build_dir.display()))?;

    let mut bc_inputs: Vec<PathBuf> = Vec::new();
    let mut lock_entries: Vec<LockEntry> = Vec::new();
    let opts = CheckOptions::default();

    // 1. Resolve, borrow-check, and assemble dependencies, holding each one to borrir.lock.
    let mut lock = LockFile::load(&dir)?;
    for (dep_name, spec) in &manifest.dependencies {
        let input = resolve_dependency(dep_name, spec, &dir, &build_dir, &opts, skip_check)?;
        if !update_lock {
            lock.accept(dep_name, &input.lock.sha256)?;
        }
        bc_inputs.extend(input.bitcode);
        lock_entries.push(input.lock);
    }
    if !update_lock {
        lock.check_complete()?;
    }

    // 2. Borrow-check and assemble the project's own entry IR.
    let entry_ll = dir.join(&manifest.entry);
    let entry_src = fs::read_to_string(&entry_ll)
        .map_err(|e| format!("failed to read {}: {e}", entry_ll.display()))?;
    if !skip_check {
        check_or_abort(
            &entry_ll.display().to_string(),
            &entry_src,
            "project entry",
            &opts,
        )?;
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
    let parsed = ParsedArgs::parse(args, &["-o", "--out-dir"])?;
    for (flag, value) in &parsed.flags {
        match *flag {
            "-o" | "--out-dir" => out_dir = Some(PathBuf::from(value.unwrap_or_default())),
            other => return Err(format!("unknown option `{other}`")),
        }
    }
    if let Some(positional) = parsed.only_positional()? {
        dir = PathBuf::from(positional);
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
    let parsed = ParsedArgs::parse(args, &["--sha256"])?;
    for (flag, value) in &parsed.flags {
        match *flag {
            "--sha256" => expected_sha = value.map(str::to_string),
            other => return Err(format!("unknown option `{other}`")),
        }
    }
    if let Some(positional) = parsed.only_positional()? {
        bc_path = Some(PathBuf::from(positional));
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
