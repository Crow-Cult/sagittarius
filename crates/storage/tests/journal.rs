//! D-79: the safety journal on a real directory and on faulty disks.

mod common;

use common::{Rec, TempDir, rec};
use sagittarius_storage::disk::Disk;
use sagittarius_storage::fault::{FaultyDisk, Rng};
use sagittarius_storage::journal::{COMPACT_AT, JOURNAL_FILE};
use sagittarius_storage::{DataDir, Journal, JournalError};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{JournalSequence, SafetyJournal};

fn seq(n: u64) -> JournalSequence {
    JournalSequence::new(n)
}

fn records<D: Disk>(j: &Journal<Rec, D>) -> Vec<(u64, Vec<u8>)> {
    j.recover()
        .unwrap()
        .into_iter()
        .map(|(s, r)| (s.get(), r.0))
        .collect()
}

#[test]
fn appends_survive_reopening_and_torn_tails_are_cut() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let tmp = TempDir::new("journal");
    let dir = DataDir::open(tmp.path(), net.context()).unwrap();
    let mut j = dir.journal(rec, COMPACT_AT).unwrap();
    assert!(j.is_empty());
    for n in 1..=3u8 {
        assert_eq!(j.append(Rec(vec![n; 10])).unwrap(), seq(u64::from(n)));
    }
    drop(j);
    // A crash in the middle of a fourth append: half a frame on disk.
    let path = tmp.path().join(JOURNAL_FILE);
    let len = std::fs::metadata(&path).unwrap().len();
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.extend_from_slice(&[0, 0, 0, 10, 0, 0, 0, 0, 0]);
    std::fs::write(&path, &bytes).unwrap();

    let mut j = dir.journal(rec, COMPACT_AT).unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().len(), len, "tail cut");
    assert_eq!(
        records(&j),
        vec![(1, vec![1; 10]), (2, vec![2; 10]), (3, vec![3; 10])]
    );
    assert_eq!(j.append(Rec(b"four".to_vec())).unwrap(), seq(4));
}

#[test]
fn compaction_keeps_the_last_record_and_its_sequence() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let tmp = TempDir::new("compact");
    let dir = DataDir::open(tmp.path(), net.context()).unwrap();
    // Each frame is 20 + 40 bytes; compaction runs at the fourth.
    let mut j = dir.journal(rec, 240).unwrap();
    for n in 1..=4u8 {
        j.append(Rec(vec![n; 40])).unwrap();
    }
    assert_eq!(records(&j), vec![(4, vec![4; 40])]);
    assert_eq!(j.len(), 60);
    j.append(Rec(vec![5; 40])).unwrap();
    drop(j);
    let j = dir.journal(rec, 240).unwrap();
    assert_eq!(records(&j), vec![(4, vec![4; 40]), (5, vec![5; 40])]);
    assert!(!tmp.path().join("safety.journal.new").exists());
}

/// D-79 and D-81: under a power cut at any point, with compaction running,
/// the journal always reopens, keeps every acknowledged record, and adds at
/// most the one record whose append was in flight.
#[test]
fn power_cuts_never_lose_an_acknowledged_record() {
    let mut reopened_with_extra = 0;
    for seed in 0..400 {
        let mut rng = Rng::new(seed);
        let disk = FaultyDisk::new();
        let compact_at = 100 + rng.below(400) as u64;
        let mut j: Journal<Rec, _> = Journal::open(disk.clone(), rec, compact_at).unwrap();
        disk.cut_power_after(rng.below(80) as u64);
        let mut acked: Vec<(u64, Vec<u8>)> = Vec::new();
        let mut attempted = None;
        for _ in 0..40 {
            let bytes: Vec<u8> = (0..rng.below(48))
                .map(|_| rng.next_u64().to_le_bytes()[0])
                .collect();
            if let Ok(s) = j.append(Rec(bytes.clone())) {
                acked.push((s.get(), bytes));
            } else {
                attempted = Some(bytes);
                break;
            }
        }
        let crashed = disk.crash(&mut rng);
        let j: Journal<Rec, _> =
            Journal::open(crashed, rec, compact_at).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        let got = records(&j);
        let last = acked.last().map_or(0, |(s, _)| *s);
        let (kept, extra) = match got.last() {
            Some((s, _)) if *s == last + 1 => (&got[..got.len() - 1], got.last()),
            _ => (&got[..], None),
        };
        assert_eq!(
            kept.last().map_or(0, |(s, _)| *s),
            last,
            "seed {seed}: last acknowledged record lost"
        );
        for (s, r) in kept {
            assert_eq!(
                Some(r),
                acked.iter().find(|(a, _)| a == s).map(|(_, r)| r),
                "seed {seed}"
            );
        }
        if let Some((_, r)) = extra {
            assert_eq!(Some(r), attempted.as_ref(), "seed {seed}");
            reopened_with_extra += 1;
        }
    }
    assert!(reopened_with_extra > 0, "some in-flight appends survive");
}

/// D-79: a failed sync or write is final; the next open sees a consistent
/// journal.
#[test]
fn a_failed_sync_or_write_stops_the_journal() {
    for fail_sync in [true, false] {
        let disk = FaultyDisk::new();
        let mut j: Journal<Rec, _> = Journal::open(disk.clone(), rec, COMPACT_AT).unwrap();
        j.append(Rec(b"one".to_vec())).unwrap();
        if fail_sync {
            disk.fail_syncs(1);
        } else {
            disk.fail_writes(1);
        }
        assert!(matches!(
            j.append(Rec(b"two".to_vec())),
            Err(JournalError::Io(_))
        ));
        assert!(j.is_failed());
        // A retry is refused even though the disk works again (no retrying
        // a failed fsync into a false acknowledgment).
        assert!(matches!(
            j.append(Rec(b"three".to_vec())),
            Err(JournalError::Failed)
        ));
        let mut rng = Rng::new(7);
        let j: Journal<Rec, _> = Journal::open(disk.crash(&mut rng), rec, COMPACT_AT).unwrap();
        let got = records(&j);
        assert_eq!(got[0], (1, b"one".to_vec()));
        assert!(got.len() <= 2 && got.iter().all(|(_, r)| r != b"three"));
    }
}

/// D-79: a flipped bit in acknowledged history refuses to open; in the last
/// frame it reads as a torn write. Never as different data.
#[test]
fn flipped_bits_never_yield_other_records() {
    let disk = FaultyDisk::new();
    let mut j: Journal<Rec, _> = Journal::open(disk.clone(), rec, COMPACT_AT).unwrap();
    for n in 1..=4u8 {
        j.append(Rec(vec![n; 8])).unwrap();
    }
    let total = disk.read(JOURNAL_FILE).unwrap().unwrap().len();
    let last = total - (20 + 8);
    let mut rng = Rng::new(1);
    for offset in 0..total {
        let copy = disk.crash(&mut rng);
        copy.flip(JOURNAL_FILE, offset, u8::try_from(offset % 8).unwrap());
        match Journal::<Rec, _>::open(copy, rec, COMPACT_AT) {
            Err(JournalError::Corrupt { .. }) => assert!(offset < last, "{offset}"),
            Ok(j) => {
                assert!(offset >= last, "{offset}: corruption accepted");
                assert_eq!(records(&j).len(), 3);
            }
            Err(e) => panic!("{offset}: {e}"),
        }
    }
}

#[test]
fn records_that_do_not_decode_refuse_to_open() {
    let disk = FaultyDisk::new();
    let mut j: Journal<Rec, _> = Journal::open(disk.clone(), rec, COMPACT_AT).unwrap();
    j.append(Rec(b"x".to_vec())).unwrap();
    let strict = |b: &[u8]| {
        sagittarius_types::decode_exact::<u64>(b, sagittarius_types::DecodeLimits::new(0, 0))
            .map(|n| Rec(n.to_be_bytes().to_vec()))
    };
    assert!(matches!(
        Journal::<Rec, _>::open(disk, strict, COMPACT_AT),
        Err(JournalError::Record { .. })
    ));
}
