//! D-86: admission, reaping, in-flight expiry, eviction, and commit.

use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier};
use sagittarius_mempool::{Mempool, MempoolLimits, Rejection, TxState};
use sagittarius_testkit::{TestNetwork, signer};
use sagittarius_types::{AccountId, Encode, Round, Transaction, account_id};

type Pool = Mempool<Blake3Hasher, Ed25519Verifier>;

fn pool(net: &TestNetwork, limits: MempoolLimits) -> Pool {
    Mempool::new(
        Blake3Hasher,
        Ed25519Verifier,
        *net.context(),
        *net.genesis().limits(),
        limits,
    )
}

/// Canonical bytes of client `seed`'s transaction with `nonce`.
fn tx(net: &TestNetwork, seed: u8, nonce: u64, body: &[u8]) -> Vec<u8> {
    Transaction::sign(&signer(seed), net.context(), nonce, body.to_vec()).to_canonical_bytes()
}

fn account(seed: u8) -> AccountId {
    account_id(&Blake3Hasher, &signer(seed).public_key())
}

fn zero(_: &AccountId) -> u64 {
    0
}

/// (client seed, nonce) of each reaped entry.
fn who(net: &TestNetwork, entries: &[Vec<u8>]) -> Vec<(u8, u64)> {
    entries
        .iter()
        .map(|b| {
            let t = Transaction::decode_entry(b, net.genesis().limits()).unwrap();
            let seed = (100..=110)
                .find(|&s| signer(s).public_key() == t.sender)
                .unwrap();
            (seed, t.nonce)
        })
        .collect()
}

#[test]
fn admission_checks_encoding_signature_nonce_window_and_duplicates() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let limits = MempoolLimits {
        per_sender: 3,
        ..MempoolLimits::DEFAULT
    };
    let mut p = pool(&net, limits);
    let a = p.admit(&tx(&net, 100, 0, b"x"), &zero).unwrap();
    assert!(a.fresh && a.nonce == 0 && a.account == account(100));
    let again = p.admit(&tx(&net, 100, 0, b"x"), &zero).unwrap();
    assert!(!again.fresh, "a duplicate is not an error");
    assert_eq!(
        p.admit(&tx(&net, 100, 0, b"other"), &zero),
        Err(Rejection::NonceTaken { nonce: 0 })
    );
    assert_eq!(p.admit(b"junk", &zero), Err(Rejection::Malformed));
    let mut forged = Transaction::sign(&signer(100), net.context(), 1, b"y".to_vec());
    forged.body = b"z".to_vec();
    assert_eq!(
        p.admit(&forged.to_canonical_bytes(), &zero),
        Err(Rejection::BadSignature)
    );
    let committed_five = |_: &AccountId| 5;
    assert_eq!(
        p.admit(&tx(&net, 101, 4, b""), &committed_five),
        Err(Rejection::Stale { nonce: 4, next: 5 })
    );
    assert_eq!(
        p.admit(&tx(&net, 101, 5 + 64, b""), &committed_five),
        Err(Rejection::TooFarAhead { nonce: 69, next: 5 })
    );
    p.admit(&tx(&net, 101, 5 + 63, b""), &committed_five)
        .unwrap();
    for n in 1..3 {
        p.admit(&tx(&net, 100, n, b""), &zero).unwrap();
    }
    assert_eq!(
        p.admit(&tx(&net, 100, 3, b""), &zero),
        Err(Rejection::SenderFull)
    );
    assert_eq!((p.len(), p.senders()), (4, 2));
    let s = p.stats();
    assert_eq!((s.admitted, s.duplicates, s.rejected), (4, 1, 6));
}

#[test]
fn reaping_is_round_robin_contiguous_and_holds_transactions_in_flight() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let mut p = pool(&net, MempoolLimits::DEFAULT);
    for n in 0..3 {
        p.admit(&tx(&net, 100, n, b""), &zero).unwrap();
    }
    for n in 0..2 {
        p.admit(&tx(&net, 101, n, b""), &zero).unwrap();
    }
    // Client 102 has a gap: nonce 0 is missing, so nonce 1 waits.
    p.admit(&tx(&net, 102, 1, b""), &zero).unwrap();
    let order = |p: &mut Pool, view| who(&net, &p.reap(100, 1 << 20, Round::new(view)));
    let first = order(&mut p, 1);
    assert_eq!(first.len(), 5);
    let mut by_sender: BTreeMap<u8, Vec<u64>> = BTreeMap::new();
    for (s, n) in &first {
        by_sender.entry(*s).or_default().push(*n);
    }
    assert_eq!(by_sender[&100], [0, 1, 2]);
    assert_eq!(by_sender[&101], [0, 1]);
    assert!(!by_sender.contains_key(&102));
    // Interleaved: the first two entries come from different senders.
    assert_ne!(first[0].0, first[1].0);
    assert!(order(&mut p, 2).is_empty(), "everything is in flight");
    let id = p.id_of(&tx(&net, 100, 2, b"")).unwrap();
    assert_eq!(p.state(&id), Some(TxState::InFlight(Round::new(1))));

    // Client 100's first two commit; its third stays in flight.
    p.committed([(account(100), 2)]);
    assert_eq!(p.len(), 4);
    // Client 102's gap is filled: both its nonces become reapable.
    p.admit(&tx(&net, 102, 0, b""), &zero).unwrap();
    assert_eq!(order(&mut p, 3), [(102, 0), (102, 1)]);
    // Eight views later the rest is eligible again (the block was lost).
    let again: BTreeSet<_> = order(&mut p, 1 + 8 + 1).into_iter().collect();
    assert_eq!(
        again,
        BTreeSet::from([(100, 2), (101, 0), (101, 1)]),
        "only what expired"
    );
}

#[test]
fn reaping_respects_its_limits_and_rotates_between_reaps() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let mut p = pool(&net, MempoolLimits::DEFAULT);
    for seed in 100..104 {
        for n in 0..3 {
            p.admit(&tx(&net, seed, n, &[0; 100]), &zero).unwrap();
        }
    }
    let size = tx(&net, 100, 0, &[0; 100]).len();
    let first = who(&net, &p.reap(10, 3 * size, Round::new(1)));
    assert_eq!(first.len(), 3, "byte limit");
    let second = who(&net, &p.reap(2, 1 << 20, Round::new(1)));
    assert_eq!(second.len(), 2, "count limit");
    assert_ne!(
        first[0].0, second[0].0,
        "the next reap starts after the last sender"
    );
}

fn held(p: &Pool, net: &TestNetwork, seed: u8, nonce: u64) -> bool {
    p.id_of(&tx(net, seed, nonce, b""))
        .and_then(|id| p.state(&id))
        .is_some()
}

/// D-110: ready transactions (the contiguous run from the committed nonce)
/// are never evicted; a ready newcomer evicts the highest waiting nonce of
/// the sender with the most waiting; a waiting newcomer evicts nothing.
#[test]
fn a_full_pool_evicts_only_transactions_waiting_behind_a_gap() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let small = |max_txs| {
        pool(
            &net,
            MempoolLimits {
                max_txs,
                ..MempoolLimits::DEFAULT
            },
        )
    };
    // Full of ready transactions: nothing can be evicted.
    let mut p = small(3);
    for n in 0..3 {
        p.admit(&tx(&net, 100, n, b""), &zero).unwrap();
    }
    assert_eq!(
        p.admit(&tx(&net, 101, 0, b""), &zero),
        Err(Rejection::PoolFull)
    );
    assert!((0..3).all(|n| held(&p, &net, 100, n)));

    // Client 100 holds 0 (ready) and 2, 3 (waiting behind 1); client 102
    // holds 5 (waiting). Client 101's ready 0 evicts 100's highest waiting.
    let mut p = small(4);
    for n in [0, 2, 3] {
        p.admit(&tx(&net, 100, n, b""), &zero).unwrap();
    }
    p.admit(&tx(&net, 102, 5, b""), &zero).unwrap();
    p.admit(&tx(&net, 101, 0, b""), &zero).unwrap();
    assert!(
        !held(&p, &net, 100, 3),
        "the highest waiting nonce of the most waiting"
    );
    assert!(held(&p, &net, 100, 0) && held(&p, &net, 100, 2) && held(&p, &net, 102, 5));
    assert_eq!(p.stats().evicted, 1);
    // A waiting newcomer evicts nothing.
    assert_eq!(
        p.admit(&tx(&net, 101, 7, b""), &zero),
        Err(Rejection::PoolFull)
    );
    // Filling the gap is ready, and makes 100's 2 ready too.
    p.admit(&tx(&net, 100, 1, b""), &zero).unwrap();
    assert!(!held(&p, &net, 102, 5) || !held(&p, &net, 100, 2));
    assert!(held(&p, &net, 100, 1));

    // A waiting transaction seen in another leader's proposal (in flight)
    // is not evicted either.
    let mut q = small(2);
    q.admit(&tx(&net, 100, 0, b""), &zero).unwrap();
    let waiting = tx(&net, 100, 3, b"");
    q.admit(&waiting, &zero).unwrap();
    q.observe_proposal([waiting.as_slice()], Round::new(1));
    assert_eq!(
        q.admit(&tx(&net, 101, 0, b""), &zero),
        Err(Rejection::PoolFull)
    );
    assert!(held(&q, &net, 100, 3));
}

#[test]
#[allow(clippy::many_single_char_names)] // four transactions and a pool
fn a_proposal_puts_held_transactions_in_flight() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let mut p = pool(&net, MempoolLimits::DEFAULT);
    let a = tx(&net, 100, 0, b"");
    let b = tx(&net, 101, 0, b"");
    p.admit(&a, &zero).unwrap();
    p.admit(&b, &zero).unwrap();
    p.observe_proposal([a.as_slice(), b"junk".as_slice()], Round::new(4));
    assert_eq!(who(&net, &p.reap(10, 1 << 20, Round::new(5))), [(101, 0)]);
    // A transaction proposed before gossip delivers it arrives in flight,
    // until the proposal is too old.
    let c = tx(&net, 102, 0, b"");
    let d = tx(&net, 103, 0, b"");
    p.observe_proposal([c.as_slice(), d.as_slice()], Round::new(6));
    p.admit(&c, &zero).unwrap();
    assert!(p.reap(10, 1 << 20, Round::new(7)).is_empty());
    p.observe_proposal([], Round::new(6 + 8 + 1));
    p.admit(&d, &zero).unwrap();
    // Everything is eligible again, including the earlier proposal's.
    let all: BTreeSet<_> = who(&net, &p.reap(10, 1 << 20, Round::new(6 + 8 + 1)))
        .into_iter()
        .collect();
    assert_eq!(
        all,
        BTreeSet::from([(100, 0), (101, 0), (102, 0), (103, 0)])
    );
}

#[derive(Clone, Debug)]
enum Op {
    Admit { seed: u8, nonce: u64, body: u8 },
    Reap { max: usize, bytes: usize },
    Commit { seed: u8 },
    Tick,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        5 => (100u8..106, 0u64..12, any::<u8>()).prop_map(|(seed, nonce, body)| Op::Admit { seed, nonce, body }),
        2 => (1usize..8, 100usize..2000).prop_map(|(max, bytes)| Op::Reap { max, bytes }),
        1 => (100u8..106).prop_map(|seed| Op::Commit { seed }),
        1 => Just(Op::Tick),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Bounds always hold; each reap carries, per sender, ascending
    /// contiguous nonces at or above the committed one; nothing is reaped
    /// twice while it is in flight.
    #[test]
    fn invariants_hold_under_any_sequence(ops in proptest::collection::vec(op(), 1..120)) {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let limits = MempoolLimits {
            max_txs: 20,
            max_bytes: 4000,
            per_sender: 6,
            nonce_window: 8,
            in_flight_views: 3,
        };
        let mut p = pool(&net, limits);
        let mut committed: BTreeMap<u8, u64> = BTreeMap::new();
        let mut reaped_at: BTreeMap<(u8, u64), u64> = BTreeMap::new();
        let mut view = 1u64;
        // Transactions admitted and not known to be gone, as (seed, nonce, bytes).
        let mut present: Vec<(u8, u64, Vec<u8>)> = Vec::new();
        for op in ops {
            present.retain(|(_, _, b)| p.id_of(b).and_then(|id| p.state(&id)).is_some());
            match op {
                Op::Admit { seed, nonce, body } => {
                    let c = *committed.get(&seed).unwrap_or(&0);
                    let nonces = move |_: &AccountId| c;
                    let bytes = tx(&net, seed, nonce, &vec![body; usize::from(body) % 64]);
                    // D-110: admission never evicts a ready transaction.
                    let ready_before: Vec<Vec<u8>> = present.iter()
                        .filter(|(s, n, _)| {
                            let c = *committed.get(s).unwrap_or(&0);
                            *n >= c && (c..*n).all(|m| present.iter().any(|(s2, n2, _)| s2 == s && *n2 == m))
                        })
                        .map(|(_, _, b)| b.clone())
                        .collect();
                    if p.admit(&bytes, &nonces).is_ok_and(|a| a.fresh) {
                        present.push((seed, nonce, bytes));
                    }
                    for b in &ready_before {
                        let id = p.id_of(b).unwrap();
                        prop_assert!(p.state(&id).is_some(), "a ready transaction was evicted");
                    }
                }
                Op::Reap { max, bytes } => {
                    let out = p.reap(max, bytes, Round::new(view));
                    prop_assert!(out.len() <= max);
                    prop_assert!(out.iter().map(Vec::len).sum::<usize>() <= bytes);
                    let mut last: BTreeMap<u8, u64> = BTreeMap::new();
                    for (s, n) in who(&net, &out) {
                        prop_assert!(n >= *committed.get(&s).unwrap_or(&0));
                        if let Some(prev) = last.get(&s) {
                            prop_assert_eq!(n, prev + 1);
                        }
                        last.insert(s, n);
                        if let Some(at) = reaped_at.get(&(s, n)) {
                            prop_assert!(view > at + 3, "reaped again while in flight");
                        }
                        reaped_at.insert((s, n), view);
                    }
                }
                Op::Commit { seed } => {
                    let next = committed.entry(seed).or_insert(0);
                    *next += 2;
                    p.committed([(account(seed), *next)]);
                }
                Op::Tick => view += 1,
            }
            prop_assert!(p.len() <= limits.max_txs);
            prop_assert!(p.bytes() <= limits.max_bytes);
        }
    }
}

/// The pool's byte limit at its exact boundary (verification review,
/// 2026-11-10): a transaction that fills it exactly is admitted, one more is
/// refused, and a ready newcomer larger than what eviction could free is
/// refused without evicting anything.
#[test]
fn the_byte_limit_holds_at_its_exact_boundary() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let size = tx(&net, 100, 0, &[0; 50]).len();
    let mut p = pool(
        &net,
        MempoolLimits {
            max_bytes: 2 * size,
            ..MempoolLimits::DEFAULT
        },
    );
    p.admit(&tx(&net, 100, 0, &[0; 50]), &zero).unwrap();
    // Waiting behind a gap, so it may later be evicted.
    p.admit(&tx(&net, 101, 1, &[0; 50]), &zero).unwrap();
    assert_eq!(p.bytes(), 2 * size, "exactly full");
    assert_eq!(
        p.admit(&tx(&net, 102, 1, &[0; 50]), &zero),
        Err(Rejection::PoolFull),
        "a waiting newcomer does not evict"
    );
    // Evicting 101's waiting transaction frees `size` bytes: a ready
    // newcomer one byte larger than that cannot fit, and evicts nothing.
    assert_eq!(
        p.admit(&tx(&net, 103, 0, &[0; 51]), &zero),
        Err(Rejection::PoolFull)
    );
    assert_eq!((p.len(), p.bytes(), p.stats().evicted), (2, 2 * size, 0));
    // One that fits exactly evicts the waiting transaction and fills the pool.
    p.admit(&tx(&net, 103, 0, &[0; 50]), &zero).unwrap();
    assert_eq!((p.len(), p.bytes(), p.stats().evicted), (2, 2 * size, 1));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// A deterministic local policy (verification review, 2026-11-10): the
    /// same operations, applied to two fresh pools, give the same answers,
    /// the same reaped bytes in the same order, and the same contents.
    #[test]
    fn the_same_operations_give_the_same_pool(ops in proptest::collection::vec(op(), 1..120)) {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let limits = MempoolLimits {
            max_txs: 20,
            max_bytes: 4000,
            per_sender: 6,
            nonce_window: 8,
            in_flight_views: 3,
        };
        let mut pools = [pool(&net, limits), pool(&net, limits)];
        let mut committed: BTreeMap<u8, u64> = BTreeMap::new();
        let mut view = 1u64;
        for op in ops {
            let answers: Vec<String> = pools
                .iter_mut()
                .map(|p| match &op {
                    Op::Admit { seed, nonce, body } => {
                        let c = *committed.get(seed).unwrap_or(&0);
                        let bytes = tx(&net, *seed, *nonce, &vec![*body; usize::from(*body) % 64]);
                        format!("{:?}", p.admit(&bytes, &move |_: &AccountId| c))
                    }
                    Op::Reap { max, bytes } => {
                        let out = p.reap(*max, *bytes, Round::new(view));
                        format!("{out:?}")
                    }
                    Op::Commit { seed } => {
                        p.committed([(account(*seed), committed.get(seed).unwrap_or(&0) + 2)]);
                        String::new()
                    }
                    Op::Tick => String::new(),
                })
                .collect();
            prop_assert_eq!(&answers[0], &answers[1]);
            match op {
                Op::Commit { seed } => *committed.entry(seed).or_insert(0) += 2,
                Op::Tick => view += 1,
                _ => {}
            }
            prop_assert_eq!(
                (pools[0].len(), pools[0].bytes(), pools[0].senders(), pools[0].stats()),
                (pools[1].len(), pools[1].bytes(), pools[1].senders(), pools[1].stats())
            );
        }
    }
}
