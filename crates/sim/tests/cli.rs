//! E3.6: the demo binary's commands and exit codes.

use std::process::Command;

fn sim(args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_sagittarius-sim"))
        .args(args)
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.code().unwrap_or(-1), text)
}

#[test]
fn list_names_every_scenario() {
    let (code, text) = sim(&["list"]);
    assert_eq!(code, 0);
    for name in [
        "healthy",
        "lagging-recovery",
        "lock-split",
        "beyond-the-bound",
    ] {
        assert!(text.contains(name), "{text}");
    }
}

#[test]
fn bad_usage_exits_with_two() {
    for args in [
        &[][..],
        &["frobnicate"],
        &["run"],
        &["run", "healthy", "--seed"],
        &["all", "--nope", "x"],
    ] {
        assert_eq!(sim(args).0, 2, "{args:?}");
    }
    let (code, text) = sim(&["run", "no-such-scenario"]);
    assert_eq!(code, 1);
    assert!(text.contains("no scenario"), "{text}");
}

#[test]
fn a_run_saved_with_its_trace_replays_and_a_stale_report_is_refused() {
    let dir = std::env::temp_dir().join(format!("sagittarius-sim-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fixture = dir.join("healthy-7.fixture");
    let path = fixture.to_str().unwrap();
    let (code, text) = sim(&["run", "healthy", "--seed", "7", "--save", path]);
    assert_eq!(code, 0, "{text}");
    let saved = std::fs::read_to_string(&fixture).unwrap();
    assert!(
        saved.contains("seed = 7") && saved.contains("trace = "),
        "{saved}"
    );
    assert_eq!(sim(&["replay", path]).0, 0);
    // Tampering with the pinned trace makes the replay fail.
    std::fs::write(&fixture, saved.replace("trace = ", "trace = 0")).unwrap();
    assert_eq!(sim(&["replay", path]).0, 1);

    let report = dir.join("stale.md");
    std::fs::write(&report, "old").unwrap();
    let (code, text) = sim(&["all", "--check", report.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(text.contains("out of date"), "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
}
