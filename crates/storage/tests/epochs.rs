//! E6.4: the block store across an epoch boundary (D-165 to D-168). The
//! store begins an epoch only on its boundary block, keeps each epoch's set
//! and root, serves ranges one epoch at a time, keeps the suffix of a commit
//! proof that bridges it, and survives a kill at every crash point around
//! the handoff.

mod common;

use std::path::Path;
use std::process::{Command, Output};

use common::TempDir;
use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier};
use sagittarius_storage::{BlockDb, DbError, crash_point_hits};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    BlockStore, CommitId, CommitProof, EpochNumber, Height, ParentCertificate, Payload, Round,
    ValidatedBlock, ValidatorEntry,
};

const E0: EpochNumber = EpochNumber::ZERO;
const E1: EpochNumber = EpochNumber::new(1);
const DIR_VAR: &str = "SAGITTARIUS_EPOCH_CRASH_DIR";

type Db = BlockDb<Blake3Hasher, Ed25519Verifier>;

/// A version 2 chain into epoch 1, and epoch 0's two empty suffix blocks
/// above its boundary (heights 1,001 and 1,002).
struct World {
    net: TestNetwork,
    chain: Vec<ValidatedBlock>,
    suffix: Vec<ValidatedBlock>,
}

impl World {
    fn new() -> Self {
        let net = TestNetwork::v2(&[1, 1, 1, 1]);
        let chain = net.epoch_chain(1_002);
        let validator = net.block_validator();
        let mut parent = chain[999].as_parent();
        let mut suffix = Vec::new();
        for _ in 0..2 {
            let justify =
                ParentCertificate::Quorum(net.qc_in(E0, parent.round, parent.id, 0..net.len()));
            let mut block = net.block(
                &parent,
                justify,
                Round::new(parent.round.get() + 1),
                Payload::new(Vec::new()),
            );
            block.header.epoch = E0;
            let block = validator.validate_block(block, &parent).unwrap();
            parent = block.as_parent();
            suffix.push(block);
        }
        Self { net, chain, suffix }
    }

    fn open(&self, path: &Path) -> Db {
        BlockDb::open(path, self.net.block_validator()).unwrap()
    }

    fn entries(&self) -> Vec<ValidatorEntry> {
        self.net
            .set()
            .validators()
            .iter()
            .map(|v| ValidatorEntry {
                id: v.id(),
                public_key: *v.public_key(),
                voting_power: v.voting_power(),
            })
            .collect()
    }

    /// Blocks 1 to 999 final, and block 1,000 stored.
    fn prepare(&self, db: &mut Db) {
        for block in &self.chain[..1_000] {
            db.insert_validated(block.clone()).unwrap();
        }
        let ids: Vec<_> = self.chain[..999].iter().map(ValidatedBlock::id).collect();
        db.finalize(
            CommitId::new(1),
            &ids,
            self.net.commit_proof(&self.chain, 998),
        )
        .unwrap();
    }

    /// The closing block's proof (D-168): the commit tip is the first
    /// suffix block, so the bridge holds it.
    fn closing_proof(&self) -> CommitProof {
        let certs = self.net.cert_verifier();
        let qc = |b: &ValidatedBlock| {
            certs
                .verify_qc(&self.net.qc_in(E0, b.round(), b.id(), 0..self.net.len()))
                .unwrap()
        };
        CommitProof {
            tip_qc: qc(&self.suffix[0]),
            bridge: vec![self.suffix[0].clone()],
            child: self.suffix[1].clone(),
            child_qc: qc(&self.suffix[1]),
        }
    }

    /// Epoch 1's first block, final by its child's QC.
    fn epoch_1_proof(&self) -> CommitProof {
        let validator = self.net.validator_in(E1, self.chain[999].id());
        let qc = |b: &ValidatedBlock| {
            validator
                .certs()
                .verify_qc(&self.net.qc_in(E1, b.round(), b.id(), 0..self.net.len()))
                .unwrap()
        };
        CommitProof {
            tip_qc: qc(&self.chain[1_000]),
            bridge: Vec::new(),
            child: self.chain[1_001].clone(),
            child_qc: qc(&self.chain[1_001]),
        }
    }

    fn close(&self, db: &mut Db) {
        db.finalize(
            CommitId::new(2),
            &[self.chain[999].id()],
            self.closing_proof(),
        )
        .unwrap();
    }

    fn extend(&self, db: &mut Db) {
        self.insert_epoch_1(db);
        self.finalize_epoch_1(db);
    }

    fn insert_epoch_1(&self, db: &mut Db) {
        db.insert_validated(self.chain[1_000].clone()).unwrap();
        db.insert_validated(self.chain[1_001].clone()).unwrap();
    }

    fn finalize_epoch_1(&self, db: &mut Db) {
        db.finalize(
            CommitId::new(3),
            &[self.chain[1_000].id()],
            self.epoch_1_proof(),
        )
        .unwrap();
    }

    /// What every reopened store must show, whatever step it reached.
    fn check(&self, db: &Db) {
        let (tip, _) = db.finalized_tip().unwrap();
        let root = self.chain[999].id();
        match db.epoch() {
            e if e == E0 => {
                assert!(tip.get() <= 1_000);
                assert!(db.validator_of(E1).is_none());
            }
            e if e == E1 => {
                assert!(tip.get() >= 1_000, "epoch 1 before its root is final");
                assert_eq!(db.validator().certs().root(), root);
                assert_eq!(db.validator().boundary(), Some(Height::new(2_000)));
                assert_eq!(db.validator_of(E1).unwrap().certs().root(), root);
            }
            other => panic!("epoch {other}"),
        }
        if tip.get() >= 1_000 {
            let proof = db.commit_proof(Height::new(1_000)).unwrap().unwrap();
            assert_eq!(proof.bridge, vec![self.suffix[0].clone()]);
            assert!(proof.proves(&root));
        }
        let blocks = db
            .finalized_range(Height::new(1), tip)
            .unwrap()
            .expect("everything final is retained");
        assert_eq!(blocks.len() as u64, tip.get());
        for (block, expected) in blocks.iter().zip(&self.chain) {
            assert_eq!(block.id(), expected.id());
        }
    }
}

#[test]
fn an_epoch_begins_only_on_its_boundary_and_is_remembered() {
    let world = World::new();
    let tmp = TempDir::new("epochs");
    std::fs::create_dir_all(tmp.path()).unwrap();
    let path = tmp.path().join("blocks.redb");
    let mut db = world.open(&path);
    world.prepare(&mut db);
    assert_eq!(
        db.begin_epoch(world.entries()).unwrap_err(),
        DbError::NotABoundary {
            tip: Height::new(999)
        }
    );
    world.close(&mut db);
    assert_eq!(db.epoch(), E0);
    world.check(&db);
    db.begin_epoch(world.entries()).unwrap();
    assert_eq!(db.epoch(), E1);
    world.check(&db);
    // Begun once: the tip is now epoch 1's root, not a boundary.
    assert_eq!(
        db.begin_epoch(world.entries()).unwrap_err(),
        DbError::NotABoundary {
            tip: Height::new(1_000)
        }
    );
    // Epoch 1's first block extends the root, which ranks as view 0, also
    // when the store reloads it as a pending block.
    world.insert_epoch_1(&mut db);
    drop(db);
    let mut db = world.open(&path);
    world.finalize_epoch_1(&mut db);
    world.check(&db);
    // A range is one epoch's: it stops at the boundary, and the next one
    // starts after it under epoch 1's set.
    let (blocks, proof) = db.range(Height::new(990), Height::new(1_001)).unwrap();
    assert_eq!(blocks.last().unwrap().height(), Height::new(1_000));
    assert_eq!(proof.bridge.len(), 1);
    let (blocks, proof) = db.range(Height::new(1_001), Height::new(1_001)).unwrap();
    assert_eq!(blocks[0].id(), world.chain[1_000].id());
    assert_eq!(proof.tip_qc.epoch(), E1);
    drop(db);

    let db = world.open(&path);
    assert_eq!(db.epoch(), E1);
    assert_eq!(db.finalized_tip().unwrap().0, Height::new(1_001));
    world.check(&db);
}

#[test]
fn an_invalid_next_set_is_refused_and_changes_nothing() {
    let world = World::new();
    let tmp = TempDir::new("epochs-invalid");
    std::fs::create_dir_all(tmp.path()).unwrap();
    let path = tmp.path().join("blocks.redb");
    let mut db = world.open(&path);
    world.prepare(&mut db);
    world.close(&mut db);
    assert!(db.begin_epoch(Vec::new()).is_err());
    assert_eq!(db.epoch(), E0);
    drop(db);
    let db = world.open(&path);
    assert_eq!(db.epoch(), E0);
    world.check(&db);
}

/// D-206: once certificate retention drops a boundary's certificate, the
/// store still hands it to others, as its epoch's proof; a height that is
/// not a boundary is not.
#[test]
fn a_boundary_certificate_outlives_retention_as_its_epoch_proof() {
    let world = World::new();
    let tmp = TempDir::new("epochs-retention");
    std::fs::create_dir_all(tmp.path()).unwrap();
    let path = tmp.path().join("blocks.redb");
    let mut db = world.open(&path);
    world.prepare(&mut db);
    world.close(&mut db);
    db.put_state_cert(Height::new(990), b"not a boundary")
        .unwrap();
    db.put_state_cert(Height::new(1_000), b"boundary").unwrap();
    db.begin_epoch(world.entries()).unwrap();
    let kept = u64::try_from(sagittarius_storage::STATE_CERTS_KEPT).unwrap();
    for h in 1..=kept {
        db.put_state_cert(Height::new(1_000 + 10 * h), b"later")
            .unwrap();
    }
    assert_eq!(db.state_cert(Height::new(1_000)).unwrap(), None);
    assert_eq!(
        db.served_state_cert(Height::new(1_000)).unwrap(),
        Some(b"boundary".to_vec())
    );
    assert_eq!(db.served_state_cert(Height::new(990)).unwrap(), None);
    assert_eq!(
        db.served_state_cert(Height::new(1_000 + 10 * kept))
            .unwrap(),
        Some(b"later".to_vec())
    );
}

/// D-171: a boundary's certificate is kept as its epoch's proof, which the
/// store hands out with the next set; a checkpoint install that carries a
/// different proof for an epoch already held is refused whole.
#[test]
fn epoch_proofs_are_kept_and_a_conflicting_one_is_refused() {
    let world = World::new();
    let tmp = TempDir::new("epochs-proofs");
    std::fs::create_dir_all(tmp.path()).unwrap();
    let path = tmp.path().join("blocks.redb");
    let mut db = world.open(&path);
    world.prepare(&mut db);
    world.close(&mut db);
    assert_eq!(db.epoch_link(E0).unwrap(), None, "no certificate yet");
    // Certificates at other heights are not epoch proofs.
    db.put_state_cert(Height::new(990), b"not a boundary")
        .unwrap();
    assert_eq!(db.epoch_link(E0).unwrap(), None);
    // D-203: a commitment 2 certificate at the boundary is not the proof.
    db.put_tree_cert(Height::new(1_000), b"tree").unwrap();
    assert_eq!(
        db.tree_cert(Height::new(1_000)).unwrap(),
        Some(b"tree".to_vec())
    );
    db.put_state_cert(Height::new(1_000), b"boundary").unwrap();
    assert_eq!(
        db.epoch_link(E0).unwrap(),
        None,
        "the next set is not known yet"
    );
    db.begin_epoch(world.entries()).unwrap();
    let (cert, next) = db.epoch_link(E0).unwrap().unwrap();
    assert_eq!(cert, b"boundary", "commitment 1's, not commitment 2's");
    assert_eq!(next, world.entries());
    assert_eq!(db.epoch_link(E1).unwrap(), None);

    // A checkpoint range above the tip, with a link naming another closing
    // block for epoch 0: refused, and nothing changes.
    world.insert_epoch_1(&mut db);
    let range = [world.chain[1_000].clone()];
    let forged = (E0, world.chain[998].id(), world.entries(), b"x".to_vec());
    assert_eq!(
        db.install_base(
            &[forged],
            &range,
            &world.epoch_1_proof(),
            Height::new(1_001),
            b"s",
            b"c",
            None
        )
        .unwrap_err(),
        DbError::ConflictingEpoch(E0)
    );
    let mut other = world.entries();
    other[0].voting_power = sagittarius_types::VotingPower::new(9);
    let reset = (E0, world.chain[999].id(), other, b"x".to_vec());
    assert_eq!(
        db.install_base(
            &[reset],
            &range,
            &world.epoch_1_proof(),
            Height::new(1_001),
            b"s",
            b"c",
            None
        )
        .unwrap_err(),
        DbError::ConflictingEpoch(E0)
    );
    // A link for an epoch past the current one leaves a gap.
    let e2 = EpochNumber::new(2);
    let ahead = (e2, world.chain[1_000].id(), world.entries(), b"x".to_vec());
    assert_eq!(
        db.install_base(
            &[ahead],
            &range,
            &world.epoch_1_proof(),
            Height::new(1_001),
            b"s",
            b"c",
            None
        )
        .unwrap_err(),
        DbError::UnknownEpoch(e2)
    );
    assert_eq!(db.finalized_tip().unwrap().0, Height::new(1_000));
    // The same proof again is accepted with the range.
    let same = (
        E0,
        world.chain[999].id(),
        world.entries(),
        b"boundary".to_vec(),
    );
    db.install_base(
        &[same],
        &range,
        &world.epoch_1_proof(),
        Height::new(1_001),
        b"s",
        b"c",
        None,
    )
    .unwrap();
    assert_eq!(db.finalized_tip().unwrap().0, Height::new(1_001));
    assert_eq!(db.epoch(), E1);
}

fn line(text: &str) {
    println!("@{text}");
}

/// The child: open a copy of a prepared store, report where it is, check
/// it, and take each remaining step of the handoff.
#[test]
fn child_handoff() {
    let Ok(path) = std::env::var(DIR_VAR) else {
        return;
    };
    let world = World::new();
    let mut db = world.open(Path::new(&path));
    let (tip, _) = db.finalized_tip().unwrap();
    line(&format!("state {} {}", tip.get(), db.epoch().get()));
    world.check(&db);
    if tip.get() == 999 {
        world.close(&mut db);
        line("final 1000");
    }
    if db.epoch() == E0 {
        db.begin_epoch(world.entries()).unwrap();
        line("epoch 1");
    }
    if db.finalized_tip().unwrap().0.get() == 1_000 {
        world.extend(&mut db);
        line("final 1001");
    }
    world.check(&db);
    line(&format!("hits {}", crash_point_hits()));
    line("done");
}

#[derive(Debug, Default)]
struct Run {
    tip: u64,
    epoch: u64,
    finals: Vec<u64>,
    epochs: Vec<u64>,
    hits: Option<u64>,
    done: bool,
}

fn run(path: &Path, crash_at: Option<u64>) -> (Run, Output) {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "child_handoff",
        "--exact",
        "--nocapture",
        "--test-threads",
        "1",
    ])
    .env(DIR_VAR, path)
    .env_remove("SAGITTARIUS_CRASH_AT");
    if let Some(n) = crash_at {
        cmd.env("SAGITTARIUS_CRASH_AT", n.to_string());
    }
    let output = cmd.output().unwrap();
    let mut out = Run::default();
    for l in String::from_utf8_lossy(&output.stdout).lines() {
        let Some((_, l)) = l.split_once('@') else {
            continue;
        };
        let words: Vec<&str> = l.split_whitespace().collect();
        let n = |i: usize| words[i].parse::<u64>().unwrap();
        match words[0] {
            "state" => (out.tip, out.epoch) = (n(1), n(2)),
            "final" => out.finals.push(n(1)),
            "epoch" => out.epochs.push(n(1)),
            "hits" => out.hits = Some(n(1)),
            "done" => out.done = true,
            _ => {}
        }
    }
    (out, output)
}

/// D-81 for the handoff: a kill at every crash point while closing epoch 0,
/// beginning epoch 1 and finalizing its first block loses nothing that was
/// durable, and the restart finishes the handoff.
#[test]
fn kills_around_the_handoff_lose_nothing() {
    if std::env::var(DIR_VAR).is_ok() {
        return;
    }
    let world = World::new();
    let base = TempDir::new("epoch-base");
    std::fs::create_dir_all(base.path()).unwrap();
    let base_file = base.path().join("blocks.redb");
    {
        let mut db = world.open(&base_file);
        world.prepare(&mut db);
    }
    let copy = |tag: &str| {
        let tmp = TempDir::new(tag);
        std::fs::create_dir_all(tmp.path()).unwrap();
        let file = tmp.path().join("blocks.redb");
        std::fs::copy(&base_file, &file).unwrap();
        (tmp, file)
    };
    let (_clean_dir, clean_file) = copy("epoch-count");
    let (clean, output) = run(&clean_file, None);
    assert!(clean.done, "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(clean.finals, vec![1_000, 1_001]);
    assert_eq!(clean.epochs, vec![1]);
    let hits = clean.hits.unwrap();
    assert!(hits >= 8, "{hits} crash points");
    let mut names = std::collections::BTreeSet::new();
    for n in 1..=hits {
        let (_dir, file) = copy("epoch-crash");
        let (crashed, output) = run(&file, Some(n));
        let stderr = String::from_utf8_lossy(&output.stderr);
        let marker = format!("crash point {n}: ");
        let name = stderr
            .lines()
            .find_map(|l| l.strip_prefix(&marker))
            .unwrap_or_else(|| panic!("run {n} did not stop at its crash point: {stderr}"));
        names.insert(name.to_owned());
        let (restarted, output) = run(&file, None);
        assert!(
            restarted.done,
            "restart after crash point {n} ({name}): {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let last_final = crashed.finals.iter().copied().max().unwrap_or(999);
        assert!(restarted.tip >= last_final, "{name}: finality lost");
        let last_epoch = crashed.epochs.iter().copied().max().unwrap_or(0);
        assert!(restarted.epoch >= last_epoch, "{name}: epoch lost");
    }
    for point in [
        "store.finalize.before_commit",
        "store.finalize.after_commit",
        "store.begin_epoch.before_commit",
        "store.begin_epoch.after_commit",
        "store.insert.after_commit",
    ] {
        assert!(names.contains(point), "{point} never hit: {names:?}");
    }
}
