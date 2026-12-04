//! `cargo xtask layers`: the crates depend only downwards, and nothing below the UI layer knows a GUI toolkit.
//! `cargo xtask ci`: every check to run before a commit (fmt, clippy, tests, layers, licences).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::collections::{HashMap, HashSet};
use std::process::{Command, ExitCode};

use serde_json::Value;

/// Each crate's layer. A crate may depend on crates of lower layers only; the apps sit on top and don't depend on
/// each other. A crate not listed here fails the check, so a new one gets its place on purpose.
const LAYERS: &[(&str, u8)] = &[("planck-thermogram", 0), ("planck-engine", 1), ("planck-ui-egui", 2)];
const APPS: &[&str] = &["planck", "planck-cli"];
const APP: u8 = 9;
/// The layer from which GUI crates may be used (the UI layer, then the apps).
const UI_LAYER: u8 = 2;
/// GUI toolkits, their backends, file dialogs and windowing: never below the UI layer, directly or through another
/// crate.
const UI_ONLY: &[&str] = &[
    "egui",
    "eframe",
    "egui_extras",
    "egui-wgpu",
    "egui-winit",
    "egui_glow",
    "egui_kittest",
    "egui_plot",
    "glow",
    "wgpu",
    "winit",
    "rfd",
    "native-dialog",
    "tinyfiledialogs",
    "gtk",
    "gtk-sys",
];

fn main() -> ExitCode {
    let task = std::env::args().nth(1).unwrap_or_default();
    let result = match task.as_str() {
        "layers" => layers(),
        "ci" => ci(),
        _ => {
            eprintln!("usage: cargo xtask <layers|ci>");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

/// The cargo that runs this task (`CARGO` at run time), or the one that built it.
fn cargo() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| env!("CARGO").to_owned())
}

fn layer(name: &str) -> Option<u8> {
    LAYERS.iter().find(|(n, _)| *n == name).map(|(_, l)| *l).or_else(|| APPS.contains(&name).then_some(APP))
}

fn layers() -> Result<(), String> {
    let out =
        Command::new(cargo()).args(["metadata", "--format-version", "1", "--all-features"]).output().map_err(|e| format!("cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(format!("cargo metadata failed: {}", String::from_utf8_lossy(&out.stderr)));
    }
    let meta: Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata: {e}"))?;
    let list = |v: &Value, key: &str| v.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let str_of = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    // Package id → name, and id → ids of its normal (shipped) dependencies, on any platform.
    let names: HashMap<String, String> = list(&meta, "packages").iter().map(|p| (str_of(p, "id"), str_of(p, "name"))).collect();
    let resolve = meta.get("resolve").cloned().unwrap_or(Value::Null);
    let deps: HashMap<String, Vec<String>> = list(&resolve, "nodes")
        .iter()
        .map(|n| {
            let normal = list(n, "deps")
                .iter()
                .filter(|d| list(d, "dep_kinds").iter().any(|k| k.get("kind").is_none_or(Value::is_null)))
                .map(|d| str_of(d, "pkg"))
                .collect();
            (str_of(n, "id"), normal)
        })
        .collect();
    let mut problems = Vec::new();
    for member in list(&meta, "workspace_members") {
        let id = member.as_str().unwrap_or_default().to_owned();
        let name = names.get(&id).cloned().unwrap_or_default();
        if name == "xtask" {
            continue;
        }
        let Some(own) = layer(&name) else {
            problems.push(format!("{name} has no layer: add it to LAYERS or APPS in xtask/src/main.rs"));
            continue;
        };
        // Direct workspace dependencies: lower layers only, and no app on another.
        for d in deps.get(&id).map(Vec::as_slice).unwrap_or_default() {
            let dep = names.get(d).map(String::as_str).unwrap_or_default();
            if let Some(l) = layer(dep)
                && l >= own
            {
                problems.push(format!("{name} (L{own}) depends on {dep} (L{l}): only lower layers"));
            }
        }
        // Everything it pulls in, through any crate: no GUI below the UI layer.
        if own < UI_LAYER {
            let mut seen: HashSet<&str> = HashSet::new();
            let mut todo: Vec<&str> = vec![id.as_str()];
            while let Some(at) = todo.pop() {
                for d in deps.get(at).map(Vec::as_slice).unwrap_or_default() {
                    if seen.insert(d) {
                        todo.push(d);
                        let dep = names.get(d).map(String::as_str).unwrap_or_default();
                        if UI_ONLY.contains(&dep) {
                            problems.push(format!("{name} (L{own}) pulls in {dep}: GUI crates belong to L{UI_LAYER} and the apps"));
                        }
                    }
                }
            }
        }
    }
    if problems.is_empty() {
        println!("layers ok");
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

fn ci() -> Result<(), String> {
    let cargo = cargo();
    let cargo = cargo.as_str();
    let steps: &[&[&str]] = &[&["fmt", "--check"], &["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"], &["test", "--workspace"]];
    for args in steps {
        run(cargo, args)?;
    }
    layers()?;
    run(cargo, &["deny", "check", "licenses"])
}

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    println!("$ cargo {}", args.join(" "));
    let status = Command::new(program).args(args).status().map_err(|e| format!("cargo {}: {e}", args.join(" ")))?;
    if status.success() { Ok(()) } else { Err(format!("cargo {} failed", args.join(" "))) }
}
