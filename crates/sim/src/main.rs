//! `sagittarius-sim`: the M3 demonstration (E3.6, D-55).
//!
//! ```text
//! sagittarius-sim list                         scenarios in the catalog
//! sagittarius-sim all [--report PATH]          run the catalog and the saved fixtures;
//!                     [--check PATH]           write, or compare against, the report
//! sagittarius-sim run NAME [--seed N]          run one catalog scenario
//!                     [--save PATH]            and save it as a fixture with its trace
//! sagittarius-sim replay PATH                  run a fixture file
//! sagittarius-sim sweep NAME --seeds N         run NAME with seeds 1..=N; list failures
//! sagittarius-sim minimize PATH [--out PATH]   shrink a failing fixture
//! ```
//!
//! Exit status 0 when every run meets its expectation, 1 otherwise, 2 on a
//! usage error. Argument parsing uses `std` only.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use sagittarius_sim::Fixture;
use sagittarius_sim::scenarios::catalog::{about, catalog, find};
use sagittarius_sim::scenarios::report::{Entry, render, run_catalog, run_dir};

const REGRESSIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/regressions");

fn usage() -> ExitCode {
    eprintln!(
        "usage: sagittarius-sim list | all [--report PATH] [--check PATH] | run NAME [--seed N] [--save PATH]\n\
         \x20      | replay PATH | sweep NAME --seeds N | minimize PATH [--out PATH]"
    );
    ExitCode::from(2)
}

/// `--flag value` pairs after the positional arguments.
struct Flags(Vec<(String, String)>);

impl Flags {
    fn parse(args: &[String]) -> Option<Self> {
        let mut out = Vec::new();
        let mut it = args.iter();
        while let Some(flag) = it.next() {
            let name = flag.strip_prefix("--")?;
            out.push((name.to_string(), it.next()?.clone()));
        }
        Some(Self(out))
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn only(&self, allowed: &[&str]) -> bool {
        self.0.iter().all(|(n, _)| allowed.contains(&n.as_str()))
    }
}

fn summary(e: &Entry) -> String {
    let o = &e.outcome;
    format!(
        "{:<24} {:<16} seed {:<4} height {:<4} end {:>6} gst {:>6} bound {:>7} after-gst {:>6}  {:?}{}",
        e.name,
        format!("{:?}", e.verdict()),
        o.seed,
        o.honest_height,
        o.end_ms,
        o.gst.map_or("-".into(), |v| v.to_string()),
        o.bound_ms.map_or("-".into(), |v| v.to_string()),
        o.liveness_ms.map_or("-".into(), |v| v.to_string()),
        o.stop,
        if o.violations.is_empty() {
            String::new()
        } else {
            format!(" {:?}", o.violations)
        }
    )
}

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("error: {msg}");
    ExitCode::from(1)
}

fn status(ok: bool) -> ExitCode {
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn all(flags: &Flags) -> ExitCode {
    if !flags.only(&["report", "check"]) {
        return usage();
    }
    let (catalog, regressions) = match (run_catalog(), run_dir(Path::new(REGRESSIONS))) {
        (Ok(c), Ok(r)) => (c, r),
        (Err(e), _) | (_, Err(e)) => return fail(e),
    };
    for e in catalog.iter().chain(&regressions) {
        println!("{}", summary(e));
    }
    let ok = catalog.iter().chain(&regressions).all(|e| e.verdict().ok());
    let text = render(&catalog, &regressions);
    if let Some(path) = flags.get("report") {
        if let Err(e) = std::fs::write(path, &text) {
            return fail(format!("{path}: {e}"));
        }
        println!("wrote {path}");
    }
    if let Some(path) = flags.get("check") {
        let current = std::fs::read_to_string(path).unwrap_or_default();
        if current != text {
            return fail(format!(
                "{path} is out of date; regenerate it with `all --report {path}`"
            ));
        }
        println!("{path} is up to date");
    }
    status(ok)
}

fn run(name: &str, flags: &Flags) -> ExitCode {
    if !flags.only(&["seed", "save"]) {
        return usage();
    }
    let Some(mut fixture) = find(name) else {
        return fail(format!("no scenario `{name}`; try `list`"));
    };
    if let Some(seed) = flags.get("seed") {
        let Ok(seed) = seed.parse::<u64>() else {
            return usage();
        };
        fixture.set("seed", seed);
    }
    let entry = match Entry::run(name, fixture) {
        Ok(e) => e,
        Err(e) => return fail(e),
    };
    println!("{}", summary(&entry));
    if let Some(path) = flags.get("save") {
        let mut saved = entry.fixture.clone();
        saved.set("trace", &entry.outcome.trace);
        if let Err(e) = std::fs::write(path, saved.to_string()) {
            return fail(format!("{path}: {e}"));
        }
        println!("saved {path}");
    }
    status(entry.verdict().ok())
}

fn replay(path: &str) -> ExitCode {
    let fixture = match Fixture::load(Path::new(path)) {
        Ok(f) => f,
        Err(e) => return fail(e),
    };
    let name = Path::new(path)
        .file_stem()
        .map_or_else(|| path.to_string(), |s| s.to_string_lossy().into_owned());
    match Entry::run(&name, fixture) {
        Ok(e) => {
            println!("{}", summary(&e));
            println!("trace {}", e.outcome.trace);
            status(e.verdict().ok())
        }
        Err(e) => fail(e),
    }
}

fn sweep(name: &str, flags: &Flags) -> ExitCode {
    if !flags.only(&["seeds"]) {
        return usage();
    }
    let Some(seeds) = flags.get("seeds").and_then(|s| s.parse::<u64>().ok()) else {
        return usage();
    };
    let Some(base) = find(name) else {
        return fail(format!("no scenario `{name}`; try `list`"));
    };
    let mut failures = 0;
    for seed in 1..=seeds {
        let mut f = base.clone();
        f.set("seed", seed);
        match Entry::run(name, f) {
            Ok(e) if e.verdict().ok() => {}
            Ok(e) => {
                failures += 1;
                println!("{}", summary(&e));
            }
            Err(e) => return fail(e),
        }
    }
    println!(
        "{name}: {} of {seeds} seeds met their expectation",
        seeds - failures
    );
    status(failures == 0)
}

fn minimize(path: &str, flags: &Flags) -> ExitCode {
    if !flags.only(&["out"]) {
        return usage();
    }
    let fixture = match Fixture::load(Path::new(path)) {
        Ok(f) => f,
        Err(e) => return fail(e),
    };
    let first = match sagittarius_sim::scenarios::run_fixture(&fixture) {
        Ok(o) => o.first,
        Err(e) => return fail(e),
    };
    let Some(first) = first else {
        return fail("the fixture does not fail; nothing to minimize");
    };
    // The same failure: the first violation has the same kind.
    let kind = |v: &sagittarius_sim::scenarios::Violation| {
        format!("{v:?}")
            .split([' ', '{', '('])
            .next()
            .unwrap_or("")
            .to_string()
    };
    let want = kind(&first.violation);
    let (small, tried) = sagittarius_sim::minimize(&fixture, |f| {
        sagittarius_sim::scenarios::run_fixture(f)
            .ok()
            .and_then(|o| o.first)
            .is_some_and(|v| kind(&v.violation) == want)
    });
    let mut small = small;
    small.remove("trace");
    if let Ok(o) = sagittarius_sim::scenarios::run_fixture(&small) {
        small.set("trace", o.trace);
    }
    println!(
        "{want} kept after {tried} runs; {} keys (was {})",
        small.keys().count(),
        fixture.keys().count()
    );
    let out = flags.get("out").map_or_else(
        || {
            let mut p = PathBuf::from(path);
            p.set_extension("min.fixture");
            p
        },
        PathBuf::from,
    );
    if let Err(e) = std::fs::write(&out, small.to_string()) {
        return fail(format!("{}: {e}", out.display()));
    }
    println!("wrote {}", out.display());
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (command, rest) = match args.split_first() {
        Some((c, rest)) => (c.as_str(), rest),
        None => return usage(),
    };
    let positional = |rest: &[String]| -> Option<(String, Flags)> {
        let (first, flags) = rest.split_first()?;
        if first.starts_with("--") {
            return None;
        }
        Some((first.clone(), Flags::parse(flags)?))
    };
    match command {
        "list" if rest.is_empty() => {
            for f in catalog() {
                let name = f.get("name").unwrap_or("");
                println!("{name:<24} {}", about(name));
            }
            ExitCode::SUCCESS
        }
        "all" => Flags::parse(rest).map_or_else(usage, |f| all(&f)),
        "run" => positional(rest).map_or_else(usage, |(n, f)| run(&n, &f)),
        "replay" if rest.len() == 1 => replay(&rest[0]),
        "sweep" => positional(rest).map_or_else(usage, |(n, f)| sweep(&n, &f)),
        "minimize" => positional(rest).map_or_else(usage, |(p, f)| minimize(&p, &f)),
        _ => usage(),
    }
}
