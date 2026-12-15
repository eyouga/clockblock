//! Gathers the premade categories (`presets/categories/`, see its README)
//! into one YAML list the core embeds: `topics/`, then `services/`, each in
//! file-name order, then `retired.yaml`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn yaml_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
        .collect();
    files.sort();
    files
}

fn main() {
    let root = Path::new("presets/categories");
    let mut files = Vec::new();
    for sub in ["topics", "services"] {
        let dir = root.join(sub);
        // A new or removed file changes the directory.
        println!("cargo:rerun-if-changed={}", dir.display());
        files.extend(yaml_files(&dir));
    }
    files.push(root.join("retired.yaml"));
    let mut out = String::new();
    for f in &files {
        println!("cargo:rerun-if-changed={}", f.display());
        let text = fs::read_to_string(f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        let _ = writeln!(out, "# {}\n{}", f.display(), text.trim_end());
    }
    let dest = Path::new(&env::var("OUT_DIR").expect("set by cargo")).join("categories.yaml");
    fs::write(dest, out).expect("OUT_DIR is writable");
}
