//! D-81 and the M4 exit gate: real process termination around every write
//! and sync of the journal, the block store, and the data directory never
//! loses an acknowledged vote or finality, and never lets a restarted node
//! sign a conflicting vote.
//!
//! The parent test runs [`child_workload`] in a child process (this same test
//! binary), once unarmed to count the crash points it passes, then once per
//! crash point with `SAGITTARIUS_CRASH_AT` set so it aborts there, followed by
//! an unarmed restart on the same directory. The child prints what it has
//! made durable and acted on (`@vote`, `@final`), so the parent can check the
//! restart against it.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};

use common::TempDir;
use sagittarius_crypto::Ed25519Verifier;
use sagittarius_safety::{Authorization, Refusal, SafetyConfig, SafetyRecord, SafetyRules};
use sagittarius_storage::{BlockDb, DataDir, crash_point_hits};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    BlockStore, CommitId, ParentCertificate, Payload, Round, SafetyJournal, ValidatedBlock,
};

const DIR_VAR: &str = "SAGITTARIUS_CRASH_DIR";
const VIEWS: u64 = 12;
/// Small, so compaction runs several times in a workload.
const COMPACT_AT: u64 = 3000;

fn line(text: &str) {
    println!("@{text}");
}

/// The node-side workload: recover, check that the past cannot be signed
/// again, then vote on views up to [`VIEWS`] (persist, then sign) and
/// finalize every third view.
#[test]
fn child_workload() {
    let Ok(path) = std::env::var(DIR_VAR) else {
        return;
    };
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let chain = net.chain(VIEWS);
    let certs = net.cert_verifier();
    let dir = DataDir::open(Path::new(&path), net.context()).unwrap();
    let mut journal = dir.journal(SafetyRecord::from_bytes, COMPACT_AT).unwrap();
    let mut store = BlockDb::open(&dir.blocks_path(), net.block_validator()).unwrap();
    let config = SafetyConfig::new(*net.context(), net.set(), net.id(0)).unwrap();
    let recovered = SafetyRules::recover(config, &certs, &journal.recover().unwrap()).unwrap();
    let mut rules = recovered.rules;
    let (tip, _) = store.finalized_tip().unwrap();
    line(&format!("tip {}", tip.get()));
    let voted = rules.durable().last_voted_view().get();
    line(&format!("start {voted}"));

    // The restarted node signs the resumed statement again (D-38), and
    // nothing else at or below its last vote.
    if let Some(durable) = recovered.resume {
        let signature = durable.sign_with(net.signer(0));
        let signed = rules
            .signed(durable.id(), signature, &Ed25519Verifier)
            .unwrap();
        if let Authorization::Vote(v) = signed.authorization() {
            line(&format!("vote {} {}", v.view.get(), v.block_id));
        }
    }
    for view in 1..=voted {
        let i = usize::try_from(view).unwrap() - 1;
        let (parent, justify) = if i == 0 {
            (net.genesis_parent(), ParentCertificate::Genesis)
        } else {
            let p = &chain[i - 1];
            (
                p.as_parent(),
                ParentCertificate::Quorum(net.full_qc(p.round(), p.id())),
            )
        };
        let fork = net.block(
            &parent,
            justify,
            Round::new(view),
            Payload::new(vec![b"conflicting".to_vec()]),
        );
        let fork = net.block_validator().validate_block(fork, &parent).unwrap();
        match rules.authorize_vote(&fork, fork.round()) {
            Err(Refusal::AlreadyVoted { .. }) => line(&format!("refused {view}")),
            other => panic!("conflicting vote in view {view}: {other:?}"),
        }
    }

    // Blocks not yet final may have been lost with the crash; reinsert.
    let from = usize::try_from(tip.get()).unwrap();
    for block in &chain[from..usize::try_from(voted).unwrap()] {
        store.insert_validated(block.clone()).unwrap();
    }
    let mut finalized = from;
    for view in voted + 1..=VIEWS {
        let block: &ValidatedBlock = &chain[usize::try_from(view).unwrap() - 1];
        store.insert_validated(block.clone()).unwrap();
        let intent = rules.authorize_vote(block, block.round()).unwrap();
        let sequence = journal.append(intent.record().clone()).unwrap();
        let durable = rules.persisted(intent.id(), sequence).unwrap().unwrap();
        let signature = durable.sign_with(net.signer(0));
        rules
            .signed(durable.id(), signature, &Ed25519Verifier)
            .unwrap();
        line(&format!("vote {view} {}", block.id()));
        // Every third view, finalize up to the block before this one: this
        // block's QC proves its parent final (C1).
        let tip = usize::try_from(view).unwrap() - 1;
        if view % 3 == 0 && tip > finalized {
            let ids: Vec<_> = chain[finalized..tip]
                .iter()
                .map(ValidatedBlock::id)
                .collect();
            store
                .finalize(CommitId::new(view), &ids, net.commit_proof(&chain, tip - 1))
                .unwrap();
            finalized = tip;
            line(&format!("final {tip}"));
        }
    }
    line(&format!("hits {}", crash_point_hits()));
    line("done");
}

#[derive(Debug, Default)]
struct Run {
    tip: u64,
    start: u64,
    votes: Vec<(u64, String)>,
    finals: Vec<u64>,
    refused: Vec<u64>,
    hits: Option<u64>,
    done: bool,
}

fn run(dir: &Path, crash_at: Option<u64>) -> (Run, Output) {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "child_workload",
        "--exact",
        "--nocapture",
        "--test-threads",
        "1",
    ])
    .env(DIR_VAR, dir)
    .env_remove("SAGITTARIUS_CRASH_AT");
    if let Some(n) = crash_at {
        cmd.env("SAGITTARIUS_CRASH_AT", n.to_string());
    }
    let output = cmd.output().unwrap();
    let mut out = Run::default();
    for l in String::from_utf8_lossy(&output.stdout).lines() {
        // libtest prints `test child_workload ... ` before the first line.
        let Some((_, l)) = l.split_once('@') else {
            continue;
        };
        let words: Vec<&str> = l.split_whitespace().collect();
        let n = || words[1].parse::<u64>().unwrap();
        match words[0] {
            "tip" => out.tip = n(),
            "start" => out.start = n(),
            "vote" => out.votes.push((n(), words[2].to_owned())),
            "final" => out.finals.push(n()),
            "refused" => out.refused.push(n()),
            "hits" => out.hits = Some(n()),
            "done" => out.done = true,
            _ => {}
        }
    }
    (out, output)
}

#[test]
fn kills_at_every_crash_point_lose_no_vote_and_allow_no_conflict() {
    if std::env::var(DIR_VAR).is_ok() {
        return;
    }
    let tmp = TempDir::new("crash-count");
    let (clean, output) = run(tmp.path(), None);
    assert!(clean.done, "{}", String::from_utf8_lossy(&output.stderr));
    let hits = clean.hits.unwrap();
    assert!(hits > 60, "{hits} crash points");
    let mut names = BTreeMap::new();
    for n in 1..=hits {
        let tmp = TempDir::new("crash");
        let (crashed, output) = run(tmp.path(), Some(n));
        let stderr = String::from_utf8_lossy(&output.stderr);
        let marker = format!("crash point {n}: ");
        let name = stderr
            .lines()
            .find_map(|l| l.strip_prefix(&marker))
            .unwrap_or_else(|| panic!("run {n} did not stop at its crash point: {stderr}"));
        assert!(!output.status.success());
        *names.entry(name.to_owned()).or_insert(0) += 1;

        let (restarted, output) = run(tmp.path(), None);
        assert!(
            restarted.done,
            "restart after crash point {n} ({name}): {}",
            String::from_utf8_lossy(&output.stderr)
        );
        // Nothing acknowledged was lost.
        let last_vote = crashed.votes.iter().map(|(v, _)| *v).max().unwrap_or(0);
        assert!(restarted.start >= last_vote, "{name}: vote lost");
        let last_final = crashed.finals.iter().copied().max().unwrap_or(0);
        assert!(
            restarted.tip >= last_final,
            "{name} (point {n}): finality lost: tip {} after final {last_final}",
            restarted.tip
        );
        // Every view at or below the recovered vote refused a conflict, and
        // no view has two different votes across both runs.
        assert_eq!(restarted.refused, (1..=restarted.start).collect::<Vec<_>>());
        let mut by_view = BTreeMap::new();
        for (view, id) in crashed.votes.iter().chain(&restarted.votes) {
            let first = by_view.entry(*view).or_insert_with(|| id.clone());
            assert_eq!(first, id, "{name}: two votes in view {view}");
        }
        assert_eq!(by_view.len() as u64, VIEWS, "{name}");
    }
    // Every kind of crash point was exercised.
    for point in [
        "dir.manifest.after_write",
        "dir.manifest.after_rename",
        "journal.open.after_create",
        "journal.append.before_write",
        "journal.append.after_write",
        "journal.append.after_sync",
        "journal.compact.after_write",
        "journal.compact.after_rename",
        "journal.compact.after_sync_dir",
        "store.insert.after_commit",
        "store.finalize.before_commit",
        "store.finalize.after_commit",
    ] {
        assert!(names.contains_key(point), "{point} never hit: {names:?}");
    }
}
