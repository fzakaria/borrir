//! `borrir.toml` manifest and `borrir.lock` lockfile (zero dependencies).
//!
//! The lockfile records the SHA-256 of every dependency as it was last verified. `borrir build`
//! refuses to proceed when a resolved dependency no longer matches it, so the file is what pins
//! a build rather than a report of one.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    pub kind: String, // "bin" | "lib"
    pub entry: String,
    pub description: String,
    pub dependencies: BTreeMap<String, DependencySpec>,
}

#[derive(Debug, Clone)]
pub enum DependencySpec {
    Builtin,
    Path(PathBuf),
    Bitcode {
        path: PathBuf,
        sha256: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct LockEntry {
    pub name: String,
    pub source: String,
    /// The pin: SHA-256 of what this dependency is. Every module for a builtin package (whose
    /// sources are hashed together), the entry source for a path package (a `.bc` assembled by
    /// `llvm-as` embeds the input path, so it is not a stable identity), the artifact itself for
    /// bitcode.
    pub sha256: String,
    /// The files `sha256` stands for. Named so a reader can tell what a pin covers.
    pub modules: Vec<String>,
}

pub fn load_manifest(dir: &Path) -> Result<Manifest, String> {
    let path = dir.join("borrir.toml");
    let content =
        fs::read_to_string(&path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    parse_manifest(&content)
}

pub fn parse_manifest(content: &str) -> Result<Manifest, String> {
    let mut name = String::new();
    let mut version = "0.1.0".to_string();
    let mut kind = "bin".to_string();
    let mut entry = "src/main.ll".to_string();
    let mut description = String::new();
    let mut dependencies = BTreeMap::new();

    let mut section = String::new();
    for (idx, raw) in content.lines().enumerate() {
        let line = strip_toml_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!("borrir.toml:{}: expected `key = value`", idx + 1));
        };
        let key = k.trim();
        let val = v.trim();

        match section.as_str() {
            "package" => match key {
                "name" => name = unquote(val),
                "version" => version = unquote(val),
                "kind" => kind = unquote(val),
                "entry" => entry = unquote(val),
                "description" => description = unquote(val),
                _ => {}
            },
            "dependencies" => {
                let spec = parse_dep_spec(val)
                    .map_err(|e| format!("borrir.toml:{}: dependency `{key}`: {e}", idx + 1))?;
                dependencies.insert(key.to_string(), spec);
            }
            _ => {}
        }
    }

    if name.is_empty() {
        return Err("borrir.toml: missing `[package] name`".to_string());
    }

    Ok(Manifest {
        name,
        version,
        kind,
        entry,
        description,
        dependencies,
    })
}

/// Zero-dependency TOML subset: an inline table is split on commas and values are unquoted, so a
/// quoted path containing a comma is not supported. Add a real parser if that ever matters.
fn parse_dep_spec(val: &str) -> Result<DependencySpec, String> {
    let trimmed = val.trim();
    if trimmed == "\"builtin\"" {
        return Ok(DependencySpec::Builtin);
    }
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut builtin = false;
        let mut path: Option<String> = None;
        let mut bc: Option<String> = None;
        let mut sha256: Option<String> = None;
        for part in inner.split(',') {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            let Some((k, v)) = p.split_once('=') else {
                return Err(format!("invalid inline table field `{p}`"));
            };
            match k.trim() {
                "builtin" => builtin = v.trim() == "true",
                "path" => path = Some(unquote(v.trim())),
                "bc" => bc = Some(unquote(v.trim())),
                "sha256" => sha256 = Some(unquote(v.trim())),
                _ => {}
            }
        }
        if builtin {
            return Ok(DependencySpec::Builtin);
        }
        if let Some(bc_path) = bc {
            return Ok(DependencySpec::Bitcode {
                path: PathBuf::from(bc_path),
                sha256,
            });
        }
        if let Some(p) = path {
            return Ok(DependencySpec::Path(PathBuf::from(p)));
        }
        return Err("expected `builtin = true`, `path = \"...\"`, or `bc = \"...\"`".to_string());
    }
    Ok(DependencySpec::Path(PathBuf::from(unquote(trimmed))))
}

pub fn write_lockfile(dir: &Path, entries: &[LockEntry]) -> Result<(), String> {
    let mut out = String::from("# Generated by borrir — verified bitcode dependency lockfile.\n");
    for e in entries {
        out.push_str("\n[[package]]\n");
        out.push_str(&format!("name = \"{}\"\n", e.name));
        out.push_str(&format!("source = \"{}\"\n", e.source));
        out.push_str(&format!("sha256 = \"{}\"\n", e.sha256));
        let mods = e
            .modules
            .iter()
            .map(|m| format!("\"{m}\""))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!("modules = [{mods}]\n"));
    }
    let lock_path = dir.join("borrir.lock");
    fs::write(&lock_path, out).map_err(|e| format!("failed to write {}: {e}", lock_path.display()))
}

/// The pins a project was last built against.
///
/// A build feeds every resolved dependency through [`LockFile::accept`] and then calls
/// [`LockFile::check_complete`]. That covers the three ways a lockfile can be out of date: a pin
/// that disagrees with what resolved, a dependency that has no pin, and a pin that nothing
/// resolved to. A project without a lockfile pins nothing, so everything is accepted and the lock
/// is written at the end of the build.
#[derive(Default)]
pub struct LockFile {
    /// `name -> sha256`; `None` when there is no lockfile yet.
    pins: Option<BTreeMap<String, String>>,
}

impl LockFile {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let Some(entries) = load_lockfile(dir)? else {
            return Ok(Self::default());
        };
        let pins = entries
            .into_iter()
            .map(|entry| (entry.name, entry.sha256))
            .collect();
        Ok(Self { pins: Some(pins) })
    }

    /// Hold `name` to its pin, if this project has one.
    pub fn accept(&mut self, name: &str, sha256: &str) -> Result<(), String> {
        let Some(pins) = self.pins.as_mut() else {
            return Ok(());
        };
        match pins.remove(name) {
            Some(pinned) if pinned == sha256 => Ok(()),
            Some(pinned) => Err(format!(
                "`{name}` changed since borrir.lock was written (locked {pinned}, resolved {sha256}); re-run with --update-lock to accept"
            )),
            None => Err(format!(
                "`{name}` is not in borrir.lock; re-run with --update-lock to add it"
            )),
        }
    }

    /// Fail if a pin was never resolved: a dependency that left `borrir.toml`.
    pub fn check_complete(&self) -> Result<(), String> {
        match self.pins.as_ref().and_then(|pins| pins.keys().next()) {
            Some(stale) => Err(format!(
                "`{stale}` is in borrir.lock but not in borrir.toml; re-run with --update-lock to rewrite it"
            )),
            None => Ok(()),
        }
    }
}

/// Read `borrir.lock`, if the project has one. Entries are returned in file order; callers key
/// them by name.
fn load_lockfile(dir: &Path) -> Result<Option<Vec<LockEntry>>, String> {
    let path = dir.join("borrir.lock");
    let content = match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("failed to read {}: {e}", path.display())),
    };

    let mut entries: Vec<LockEntry> = Vec::new();
    for (idx, raw) in content.lines().enumerate() {
        let line = strip_toml_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if line == "[[package]]" {
            entries.push(LockEntry {
                name: String::new(),
                source: String::new(),
                sha256: String::new(),
                modules: Vec::new(),
            });
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("borrir.lock:{}: expected `key = value`", idx + 1));
        };
        let Some(entry) = entries.last_mut() else {
            return Err(format!(
                "borrir.lock:{}: field outside a `[[package]]` table",
                idx + 1
            ));
        };
        let value = value.trim();
        match key.trim() {
            "name" => entry.name = unquote(value),
            "source" => entry.source = unquote(value),
            "sha256" => entry.sha256 = unquote(value),
            "modules" => entry.modules = parse_string_array(value),
            _ => {}
        }
    }

    if let Some(broken) = entries
        .iter()
        .find(|e| e.name.is_empty() || e.sha256.is_empty())
    {
        return Err(format!(
            "borrir.lock: a `[[package]]` table is missing `name` or `sha256` (source `{}`)",
            broken.source
        ));
    }
    Ok(Some(entries))
}

fn parse_string_array(value: &str) -> Vec<String> {
    value
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .map(unquote)
        .filter(|item| !item.is_empty())
        .collect()
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_str = false;
    for (idx, ch) in line.char_indices() {
        if ch == '"' {
            in_str = !in_str;
        } else if ch == '#' && !in_str {
            return &line[..idx];
        }
    }
    line
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn lockfile_round_trips() {
        let dir = env::temp_dir().join(format!("borrir-lock-test-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("temp dir");
        let entries = vec![
            LockEntry {
                name: "libir".to_string(),
                source: "builtin".to_string(),
                sha256: "32c3".repeat(16),
                modules: vec!["libir/sys.ll".to_string(), "libir/io.ll".to_string()],
            },
            LockEntry {
                name: "ir-hash".to_string(),
                source: "path:../../packages/ir-hash".to_string(),
                sha256: "b642".repeat(16),
                modules: vec!["src/hash.ll".to_string()],
            },
        ];
        write_lockfile(&dir, &entries).expect("write");
        let loaded = load_lockfile(&dir).expect("load").expect("present");
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].name, "libir");
        assert_eq!(loaded[0].sha256, entries[0].sha256);
        assert_eq!(loaded[0].modules, entries[0].modules);
        assert_eq!(loaded[1].source, "path:../../packages/ir-hash");
        fs::remove_dir_all(&dir).ok();
    }

    fn lock_with(pins: &[(&str, &str)]) -> LockFile {
        LockFile {
            pins: Some(
                pins.iter()
                    .map(|(name, sha)| (name.to_string(), sha.to_string()))
                    .collect(),
            ),
        }
    }

    /// Two spaces in a row: what a message carries when source indentation leaks into a string
    /// literal that was wrapped across lines.
    const WORD_GAP: &str = "  ";

    #[test]
    fn lockfile_rules() {
        // A pin that matches is accepted, and the lock is complete once every pin was matched.
        let mut lock = lock_with(&[("dep", "aaa")]);
        assert!(lock.accept("dep", "aaa").is_ok());
        assert!(lock.check_complete().is_ok());

        // A pin that disagrees is drift.
        let mut lock = lock_with(&[("dep", "aaa")]);
        let err = lock.accept("dep", "bbb").unwrap_err();
        assert!(err.contains("changed since borrir.lock"), "{err}");
        assert!(!err.contains(WORD_GAP), "{err}");
        assert!(err.contains("--update-lock"), "{err}");

        // A dependency with no pin cannot be verified.
        let mut lock = lock_with(&[("dep", "aaa")]);
        let err = lock.accept("other", "aaa").unwrap_err();
        assert!(err.contains("is not in borrir.lock"), "{err}");

        // A pin nothing resolved to means the manifest lost a dependency.
        let lock = lock_with(&[("dep", "aaa"), ("gone", "bbb")]);
        let err = lock.check_complete().unwrap_err();
        assert!(err.contains("not in borrir.toml"), "{err}");
        assert!(!err.contains(WORD_GAP), "{err}");

        // No lockfile: nothing is pinned, so nothing can drift and nothing is stale.
        let mut lock = LockFile::default();
        assert!(lock.accept("anything", "ccc").is_ok());
        assert!(lock.check_complete().is_ok());
    }

    #[test]
    fn missing_lockfile_is_not_an_error() {
        let dir = env::temp_dir().join(format!("borrir-nolock-test-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("temp dir");
        assert!(load_lockfile(&dir).expect("readable").is_none());
        fs::remove_dir_all(&dir).ok();
    }
}
