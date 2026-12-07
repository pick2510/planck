//! `cargo xtask layers`: the crates depend only downwards, and nothing below the UI layer knows a GUI toolkit.
//! `cargo xtask ci`: every check to run before a commit (fmt, clippy, tests, layers, licences, changelog entries).
//! `cargo xtask changelog`: the entries waiting in `changelog.d/` moved into `CHANGELOG.md`, when cutting a release.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::collections::{HashMap, HashSet};
use std::process::{Command, ExitCode};

use serde_json::Value;

/// Each crate's layer. A crate may depend on crates of lower layers only; the apps sit on top and don't depend on
/// each other. A crate not listed here fails the check, so a new one gets its place on purpose.
const LAYERS: &[(&str, u8)] = &[("planck-thermogram", 0), ("planck-engine", 1), ("planck-mcp", 2), ("planck-ui-egui", 3)];
const APPS: &[&str] = &["planck", "planck-cli", "planck-web"];
const APP: u8 = 9;
/// The layer from which GUI crates may be used (the UI layer, then the apps).
const UI_LAYER: u8 = 3;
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
    "muda",
    "gtk",
    "gtk-sys",
];

fn main() -> ExitCode {
    let task = std::env::args().nth(1).unwrap_or_default();
    let result = match task.as_str() {
        "layers" => layers(),
        "ci" => ci(),
        "web-parity" => web_parity(),
        "changelog" => changelog(),
        _ => {
            eprintln!("usage: cargo xtask <layers|ci|web-parity|changelog>");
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
    // The browser's code too, where its target is installed (`rustup target add wasm32-unknown-unknown`; CI's web
    // job always checks it).
    if target_installed("wasm32-unknown-unknown") {
        run(cargo, &["clippy", "-p", "planck-web", "-p", "planck-ui-egui", "--target", "wasm32-unknown-unknown", "--", "-D", "warnings"])?;
    } else {
        println!("skipped clippy for the browser: rustup target add wasm32-unknown-unknown to check it");
    }
    layers()?;
    let n = changelog_entries()?.len();
    println!("changelog ok: {n} entr{} waiting in {FRAGMENTS}/", if n == 1 { "y" } else { "ies" });
    run(cargo, &["deny", "check", "licenses"])
}

/// Where each change's changelog entry waits until a release: one file per change (`NAME.md`, named after its branch),
/// so changes made side by side never edit the same lines. `README.md` there says how.
const FRAGMENTS: &str = "changelog.d";

/// The workspace's folder.
fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The entries waiting in [`FRAGMENTS`], newest first (see [`added`]), each checked: one or more items of a
/// Markdown list (`- ` first, continued lines indented by two spaces), as `CHANGELOG.md` holds them.
fn changelog_entries() -> Result<Vec<(std::path::PathBuf, String)>, String> {
    let dir = root().join(FRAGMENTS);
    let mut found = Vec::new();
    for e in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = e.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name == "README.md" || name.starts_with('.') {
            continue;
        }
        if !name.ends_with(".md") {
            return Err(format!("{FRAGMENTS}/{name}: an entry is a .md file"));
        }
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{FRAGMENTS}/{name}: {e}"))?;
        let text = checked_entry(&text).map_err(|e| format!("{FRAGMENTS}/{name}: {e}"))?;
        found.push((path, text));
    }
    // Newest first, as CHANGELOG.md lists them: by when git first took each file in (one not committed yet is
    // newest), then by name.
    let mut dated: Vec<(i64, std::path::PathBuf, String)> = found.into_iter().map(|(p, t)| (added(&p), p, t)).collect();
    dated.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    Ok(dated.into_iter().map(|(_, p, t)| (p, t)).collect())
}

/// When git first took `path` in (seconds since 1970); one it doesn't know yet, or with git missing: now.
fn added(path: &std::path::Path) -> i64 {
    let out = Command::new("git").args(["log", "--diff-filter=A", "--format=%ct", "--"]).arg(path).current_dir(root()).output();
    out.ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8_lossy(&o.stdout).lines().last().and_then(|l| l.trim().parse().ok()))
        .unwrap_or(i64::MAX)
}

/// An entry's text, trimmed at its end, if it has the form of `CHANGELOG.md`'s items.
fn checked_entry(text: &str) -> Result<String, String> {
    let text = text.replace("\r\n", "\n");
    let text = text.trim_end();
    if !text.starts_with("- ") {
        return Err("an entry starts with \"- \", as an item of CHANGELOG.md's list".to_owned());
    }
    if let Some(l) = text.lines().find(|l| !(l.starts_with("- ") || l.starts_with("  ") || l.is_empty())) {
        return Err(format!("each line starts an item (\"- \") or continues one (two spaces): {l:?}"));
    }
    Ok(text.to_owned())
}

/// `changelog` (with `\n` line ends) with `entries` put at the top of its Unreleased section; after a release, which
/// gave that section its version, a new one is begun above the first release.
fn with_entries(changelog: &str, entries: &[String]) -> Result<String, String> {
    let changelog = changelog.replace("\r\n", "\n");
    let heading = "## Unreleased\n\n";
    let (before, after) = match changelog.find(heading) {
        Some(at) => changelog.split_at(at + heading.len()),
        // One written otherwise (no blank line after it, spaces): not taken for missing.
        None if changelog.lines().any(|l| l.trim() == "## Unreleased") => {
            return Err("CHANGELOG.md's \"## Unreleased\" heading isn't followed by a blank line; add one".to_owned());
        }
        None => {
            let at = changelog.find("\n## ").map(|i| i + 1).ok_or("CHANGELOG.md has neither an Unreleased section nor a release")?;
            let (head, rest) = changelog.split_at(at);
            return with_entries(&format!("{head}{heading}{rest}"), entries);
        }
    };
    let new: String = entries.iter().map(|t| format!("{t}\n")).collect();
    // A heading right after the entries gets its blank line.
    let gap = if after.starts_with("## ") { "\n" } else { "" };
    Ok(format!("{before}{new}{gap}{after}"))
}

/// `cargo xtask changelog`: moves the entries waiting in [`FRAGMENTS`] to the top of `CHANGELOG.md`'s Unreleased
/// section (newest first) and removes their files. Run when cutting a release, then give the section its version.
fn changelog() -> Result<(), String> {
    let entries = changelog_entries()?;
    if entries.is_empty() {
        println!("no entries waiting in {FRAGMENTS}/");
        return Ok(());
    }
    let file = root().join("CHANGELOG.md");
    let text = std::fs::read_to_string(&file).map_err(|e| format!("CHANGELOG.md: {e}"))?;
    let texts: Vec<String> = entries.iter().map(|(_, t)| t.clone()).collect();
    // Written whole under another name, then put in place, so an interruption never leaves it cut short.
    let temp = root().join("CHANGELOG.md.new");
    std::fs::write(&temp, with_entries(&text, &texts)?).map_err(|e| format!("{}: {e}", temp.display()))?;
    std::fs::rename(&temp, &file).map_err(|e| format!("CHANGELOG.md: {e}"))?;
    // The entries are in CHANGELOG.md now: a file that can't be removed would add its entry twice next time.
    let stuck: Vec<String> = entries.iter().filter(|(p, _)| std::fs::remove_file(p).is_err()).map(|(p, _)| p.display().to_string()).collect();
    if !stuck.is_empty() {
        return Err(format!("the entries are in CHANGELOG.md, but these files couldn't be removed; remove them by hand: {}", stuck.join(", ")));
    }
    println!("moved {} entr{} into CHANGELOG.md", entries.len(), if entries.len() == 1 { "y" } else { "ies" });
    Ok(())
}

/// `cargo xtask web-parity`: WebAssembly computes what the desktop does. `planck-cli` built for WebAssembly (WASI,
/// run by Node) and natively reads, fits the parallax, renders and exports every published sample; the results
/// must be the same bytes, and each kind of result must come out for at least one sample. This is WASI, not the
/// browser's target: the same code and compiler, but its own C library underneath; the browser's downloads are
/// checked against the desktop's in the viewer's tests. The engine's tests run under WASI first. Needs `rustup
/// target add wasm32-wasip1` and Node.
fn web_parity() -> Result<(), String> {
    let cargo = cargo();
    run(&cargo, &["build", "--release", "-p", "planck-cli"])?;
    run(&cargo, &["build", "--release", "-p", "planck-cli", "--target", "wasm32-wasip1"])?;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    // Cargo reads a relative `CARGO_TARGET_DIR` from where it runs; the programs below run elsewhere.
    let here = std::env::current_dir().map_err(|e| format!("current folder: {e}"))?;
    let target = std::env::var_os("CARGO_TARGET_DIR").map(|t| here.join(t)).unwrap_or_else(|| root.join("target"));
    let native = target.join("release").join(format!("planck-cli{}", std::env::consts::EXE_SUFFIX));
    let wasm = target.join("wasm32-wasip1/release/planck-cli.wasm");
    let runner = root.join("xtask/wasi-run.mjs");
    // WASI sees only the folder it is given: the samples are copied into it.
    let work = root.join("target/web-parity");
    let _ = std::fs::remove_dir_all(&work);
    for d in ["native", "wasm", "tmp"] {
        std::fs::create_dir_all(work.join(d)).map_err(|e| format!("{}: {e}", work.display()))?;
    }
    // Which Node runs the WASI programs (its WASI support differs between versions).
    match Command::new("node").arg("--version").output() {
        Ok(o) => println!("node {}", String::from_utf8_lossy(&o.stdout).trim()),
        Err(e) => return Err(format!("node is needed to run WASI programs: {e}")),
    }
    // The tests reach their files by absolute path, which WASI maps only where paths start at `/`.
    if cfg!(unix) {
        wasi_tests(&cargo, &runner, &work.join("tmp"))?;
    } else {
        // Compiled still, as before; running them needs a Unix host (absolute paths starting at /).
        run(&cargo, &["test", "-p", "planck-engine", "--target", "wasm32-wasip1", "--no-run"])?;
        println!("compiled, not run, the engine's tests for WASI: running them needs a Unix host");
    }
    let mut samples: Vec<String> = std::fs::read_dir(root.join("testfiles"))
        .map_err(|e| format!("testfiles: {e}"))?
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file() && !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    samples.sort();
    if samples.is_empty() {
        return Err("no samples in testfiles/ to compare".to_owned());
    }
    for s in &samples {
        std::fs::copy(root.join("testfiles").join(s), work.join(s)).map_err(|e| format!("{s}: {e}"))?;
    }
    let mut compared = 0;
    let mut produced = 0;
    // Per kind of result (its name after the sample's): whether any sample produced it.
    let mut kinds: std::collections::BTreeMap<String, bool> = std::collections::BTreeMap::new();
    let mut differ = Vec::new();
    // How the first difference came about, to say so.
    let mut first_difference = None;
    for s in &samples {
        let jobs: [(String, Vec<String>); 14] = [
            (format!("{s}.json"), vec!["inspect".into(), s.clone(), "--json".into()]),
            (format!("{s}-histogram.json"), vec!["inspect".into(), s.clone(), "--histogram=16".into(), "--json".into()]),
            (
                format!("{s}-difference.json"),
                ["inspect", s.as_str(), "--box", "Q=1,1,9,7", "--spot", "P=2.5,3.5", "--difference", "Q median - P", "--json"]
                    .map(String::from)
                    .to_vec(),
            ),
            (format!("{s}-align.json"), vec!["align".into(), s.clone(), "--json".into()]),
            (format!("{s}-thermal.png"), vec!["render".into(), s.clone(), "-o".into(), "OUT".into()]),
            (format!("{s}-thermal.jpg"), vec!["render".into(), s.clone(), "-o".into(), "OUT".into()]),
            (
                format!("{s}-overlay.png"),
                vec!["render".into(), s.clone(), "-o".into(), "OUT".into(), "--mode".into(), "overlay".into(), "--edges".into(), "50".into()],
            ),
            (format!("{s}.tiff"), vec!["export".into(), s.clone(), "-o".into(), "OUT".into()]),
            (format!("{s}-ck.png"), vec!["export".into(), s.clone(), "-o".into(), "OUT".into()]),
            (format!("{s}.csv"), vec!["export".into(), s.clone(), "-o".into(), "OUT".into()]),
            // The measurements' statistics (a file with the camera's own measurements makes them).
            (format!("{s}-measurements.csv"), vec!["export".into(), s.clone(), "--measurements".into(), "-o".into(), "OUT".into()]),
            (format!("{s}-measurements.json"), vec!["export".into(), s.clone(), "--measurements".into(), "-o".into(), "OUT".into()]),
            // A polyline's samples, within the smallest sample image.
            (format!("{s}-profile.json"), vec!["profile".into(), s.clone(), "--path".into(), "1,1;30,20;50,5".into(), "--json".into()]),
            // The folder strip's thumbnail.
            (format!("{s}-thumbnail.png"), vec!["thumbnail".into(), s.clone(), "-o".into(), "OUT".into()]),
        ];
        for (name, args) in jobs {
            let mut outputs = Vec::new();
            let mut errors = Vec::new();
            for side in ["native", "wasm"] {
                let out = format!("{side}/{name}");
                let args: Vec<String> = args.iter().map(|a| if a == "OUT" { out.clone() } else { a.clone() }).collect();
                let mut cmd = if side == "native" {
                    Command::new(&native)
                } else {
                    let mut c = Command::new("node");
                    c.arg("--no-warnings").arg(&runner).arg(&wasm);
                    c
                };
                let result = cmd.args(&args).current_dir(&work).output().map_err(|e| format!("{side} planck-cli: {e}"))?;
                // `inspect` prints; the others write their file (or fail alike, as for an overlay without a photo).
                let written = std::fs::read(work.join(&out)).ok();
                outputs.push((result.status.code(), result.stdout, written));
                errors.push(String::from_utf8_lossy(&result.stderr).into_owned());
            }
            compared += 1;
            let made = outputs.first().is_some_and(|(code, stdout, written)| *code == Some(0) && (written.is_some() || !stdout.is_empty()));
            if made {
                produced += 1;
            }
            let kind = name.strip_prefix(s.as_str()).unwrap_or(&name).to_owned();
            *kinds.entry(kind).or_default() |= made;
            if outputs.first() != outputs.get(1) {
                if first_difference.is_none() {
                    let side = |i: usize, label: &str| {
                        let (code, stdout, written) = match outputs.get(i) {
                            Some(o) => o,
                            None => return format!("{label}: nothing"),
                        };
                        let err = errors.get(i).map(|e| e.trim().chars().take(600).collect::<String>()).unwrap_or_default();
                        format!(
                            "{label}: exit {code:?}, {} bytes printed, file {:?} bytes; stderr: {err}",
                            stdout.len(),
                            written.as_ref().map(Vec::len)
                        )
                    };
                    first_difference = Some(format!("{name}\n  {}\n  {}", side(0, "native"), side(1, "wasm")));
                }
                differ.push(name);
            }
        }
    }
    let missing: Vec<&str> = kinds.iter().filter(|(_, made)| !**made).map(|(k, _)| k.as_str()).collect();
    if !missing.is_empty() {
        return Err(format!("no sample produced {}: nothing of that kind was compared (are the samples in testfiles/?)", missing.join(", ")));
    }
    if differ.is_empty() {
        println!(
            "web parity ok: {compared} results of {} samples are the same ({produced} files and reports, the rest refused alike)",
            samples.len()
        );
        Ok(())
    } else {
        Err(format!("the WebAssembly build differs from the native one: {}\nfirst: {}", differ.join(", "), first_difference.unwrap_or_default()))
    }
}

/// Whether rustup has the standard library for `target` (false without rustup).
fn target_installed(target: &str) -> bool {
    match Command::new("rustup").args(["target", "list", "--installed"]).output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).lines().any(|l| l.trim() == target),
        // Without rustup (a distribution's Rust): the target's standard library in rustc's sysroot.
        _ => Command::new("rustc").args(["--print", "sysroot"]).output().is_ok_and(|o| {
            o.status.success()
                && std::path::Path::new(String::from_utf8_lossy(&o.stdout).trim()).join("lib/rustlib").join(target).join("lib").is_dir()
        }),
    }
}

/// The engine's tests, built for WASI and run by Node, one at a time (WASI has no threads); `tmp` is their
/// temporary folder (WASI has none of its own).
fn wasi_tests(cargo: &str, runner: &std::path::Path, tmp: &std::path::Path) -> Result<(), String> {
    // Compiler messages are shown as usual (rendered to stderr); only the artefact records (stdout) are read.
    let args = ["test", "-p", "planck-engine", "--target", "wasm32-wasip1", "--no-run", "--message-format=json-render-diagnostics"];
    println!("$ cargo {}", args.join(" "));
    let out = Command::new(cargo).args(args).stderr(std::process::Stdio::inherit()).output().map_err(|e| format!("cargo test: {e}"))?;
    if !out.status.success() {
        return Err("building the engine's tests for WASI failed".to_owned());
    }
    let programs: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|m| m.get("executable").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let mut passed = 0usize;
    for program in &programs {
        println!("$ node {} --tests {program}", runner.display());
        let out = Command::new("node")
            .arg("--no-warnings")
            .arg(runner)
            .arg("--tests")
            .arg(program)
            .arg("--test-threads=1")
            .env("PLANCK_TEST_TMP", tmp)
            .stderr(std::process::Stdio::inherit())
            .output()
            .map_err(|e| format!("node: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        print!("{text}");
        // A failing test aborts its program there (no unwinding in WebAssembly): the tests after it don't run.
        if !out.status.success() {
            return Err(format!("the engine's tests failed under WASI: {program}"));
        }
        // "test result: ok. 17 passed; …"
        passed += text
            .lines()
            .filter_map(|l| l.strip_prefix("test result: ok. "))
            .filter_map(|l| l.split(' ').next().and_then(|n| n.parse::<usize>().ok()))
            .sum::<usize>();
    }
    if passed == 0 {
        return Err("no engine test ran under WASI".to_owned());
    }
    println!("{passed} engine tests passed under WASI");
    Ok(())
}

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    println!("$ cargo {}", args.join(" "));
    let status = Command::new(program).args(args).status().map_err(|e| format!("cargo {}: {e}", args.join(" ")))?;
    if status.success() { Ok(()) } else { Err(format!("cargo {} failed", args.join(" "))) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_a_list_item_or_several() {
        assert_eq!(checked_entry("- One\n  more\n- Two\n\n").unwrap(), "- One\n  more\n- Two");
        assert!(checked_entry("One").is_err());
        assert!(checked_entry("- One\nnot indented").is_err());
        assert!(checked_entry("").is_err());
    }

    #[test]
    fn entries_go_on_top_of_unreleased_and_nothing_else_moves() {
        let log = "# Changelog\n\n## Unreleased\n\n- Old\n\n## 0.1.0\n\n- First\n";
        let out = with_entries(log, &["- A".to_owned(), "- B\n  more".to_owned()]).unwrap();
        assert_eq!(out, "# Changelog\n\n## Unreleased\n\n- A\n- B\n  more\n- Old\n\n## 0.1.0\n\n- First\n");
        assert!(with_entries("# Changelog\n", &["- A".to_owned()]).is_err());
        // After a release: a new Unreleased section above it, a blank line before the release's heading.
        let released = "# Changelog\n\n## 0.3.0 (2026-12-08)\n\n- Old\n";
        assert_eq!(with_entries(released, &["- A".to_owned()]).unwrap(), "# Changelog\n\n## Unreleased\n\n- A\n\n## 0.3.0 (2026-12-08)\n\n- Old\n");
        // An Unreleased heading written otherwise is refused, not doubled.
        assert!(with_entries("# C\n\n## Unreleased\n- Old\n", &["- A".to_owned()]).is_err());
        // Windows line ends, in the changelog and an entry.
        assert_eq!(
            with_entries("# C\r\n\r\n## Unreleased\r\n\r\n- Old\r\n", &[checked_entry("- A\r\n  b\r\n").unwrap()]).unwrap(),
            "# C\n\n## Unreleased\n\n- A\n  b\n- Old\n"
        );
    }

    #[test]
    fn the_entries_waiting_here_have_the_form() {
        changelog_entries().unwrap();
    }
}
