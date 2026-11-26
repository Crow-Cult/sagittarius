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
    assert!(a.fresh && a.nonce == 0 && a.lane == sagittarius_types::Lane::Account(account(100)));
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

/// Payload entries as the ancestry `reap` takes.
fn chain(blocks: &[&[Vec<u8>]]) -> Vec<Vec<u8>> {
    blocks.iter().flat_map(|b| b.iter().cloned()).collect()
}

fn reap(p: &mut Pool, max: usize, view: u64, ancestry: &[Vec<u8>]) -> Vec<Vec<u8>> {
    p.reap(
        max,
        1 << 20,
        Round::new(view),
        ancestry.iter().map(Vec::as_slice),
    )
}

#[test]
fn reaping_is_round_robin_contiguous_and_follows_the_chain() {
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
    let b1 = reap(&mut p, 100, 1, &[]);
    let first = who(&net, &b1);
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
    let id = p.id_of(&tx(&net, 100, 2, b"")).unwrap();
    assert_eq!(p.state(&id), Some(TxState::InFlight(Round::new(1))));
    // A child of that block: its chain already carries them.
    assert!(reap(&mut p, 100, 2, &b1).is_empty());
    // Client 102's gap is filled: both its nonces become reapable.
    p.admit(&tx(&net, 102, 0, b""), &zero).unwrap();
    assert_eq!(who(&net, &reap(&mut p, 100, 3, &b1)), [(102, 0), (102, 1)]);
    // D-144: a block that does not build on the first one (it was lost)
    // carries its transactions again at once, without waiting for the
    // in-flight marks to end.
    let again: BTreeSet<_> = who(&net, &reap(&mut p, 100, 4, &[])).into_iter().collect();
    assert_eq!(
        again,
        BTreeSet::from([
            (100, 0),
            (100, 1),
            (100, 2),
            (101, 0),
            (101, 1),
            (102, 0),
            (102, 1)
        ])
    );
    // Committed nonces leave the pool.
    p.committed([(account(100), 2)]);
    assert_eq!(p.len(), 5);
}

/// E5.6 finding 3 (verification review, 2026-11-10): reaping used to skip a
/// sender's run in flight in an earlier proposal and take the nonces after
/// it, so when that proposal was lost the next block carried a gap and
/// those transactions executed with a gapped receipt. Now a block's payload
/// continues its own chain (D-144).
#[test]
fn a_run_in_a_lost_proposal_is_reaped_again_not_skipped() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let mut p = pool(&net, MempoolLimits::DEFAULT);
    for n in 0..4 {
        p.admit(&tx(&net, 100, n, b""), &zero).unwrap();
    }
    let lost = reap(&mut p, 2, 1, &[]);
    assert_eq!(who(&net, &lost), [(100, 0), (100, 1)]);
    // On a chain that extends the first proposal: the next two.
    assert_eq!(who(&net, &reap(&mut p, 10, 2, &lost)), [(100, 2), (100, 3)]);
    // On a chain without it: from the committed nonce, not 2 and 3.
    let b2 = reap(&mut p, 10, 3, &[]);
    assert_eq!(who(&net, &b2), [(100, 0), (100, 1), (100, 2), (100, 3)]);
    assert!(reap(&mut p, 10, 4, &b2).is_empty());
    // Two blocks deep: the ancestry is the whole uncommitted chain, oldest
    // first.
    let b3 = reap(&mut p, 1, 5, &[]);
    let b4 = reap(&mut p, 1, 6, &b3);
    assert_eq!(who(&net, &b4), [(100, 1)]);
    assert_eq!(
        who(&net, &reap(&mut p, 1, 7, &chain(&[&b3, &b4]))),
        [(100, 2)]
    );
    // An ancestor's entry for a nonce the chain has not reached does not
    // advance it: execution would give it a gapped receipt.
    let ahead = vec![tx(&net, 100, 3, b"")];
    assert_eq!(who(&net, &reap(&mut p, 1, 8, &ahead)), [(100, 0)]);
}

/// D-143: a transaction still waiting behind a gap `waiting_views` after it
/// was admitted leaves the pool; ready and in-flight ones stay.
#[test]
fn a_transaction_waiting_behind_a_gap_expires() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let limits = MempoolLimits {
        waiting_views: 10,
        ..MempoolLimits::DEFAULT
    };
    let mut p = pool(&net, limits);
    reap(&mut p, 0, 5, &[]);
    p.admit(&tx(&net, 100, 1, b""), &zero).unwrap();
    p.admit(&tx(&net, 100, 2, b""), &zero).unwrap();
    p.admit(&tx(&net, 101, 0, b""), &zero).unwrap();
    // Client 102's waiting nonce is seen in a proposal: in flight.
    p.admit(&tx(&net, 102, 1, b""), &zero).unwrap();
    p.observe_proposal([tx(&net, 102, 1, b"").as_slice()], Round::new(14));
    reap(&mut p, 0, 15, &[]);
    assert_eq!(p.len(), 4, "admitted at view 5: kept through view 15");
    reap(&mut p, 0, 16, &[]);
    assert!(!held(&p, &net, 100, 1) && !held(&p, &net, 100, 2));
    assert!(held(&p, &net, 101, 0), "ready transactions never expire");
    assert!(held(&p, &net, 102, 1), "in flight: not yet");
    assert_eq!(p.stats().expired, 2);
    // Its in-flight mark ends after eight views; then it expires too.
    reap(&mut p, 0, 14 + 8 + 1, &[]);
    assert!(!held(&p, &net, 102, 1));
    assert_eq!(p.stats().expired, 3);
    // A filled gap is not waiting: 103's nonce 1 outlives the expiry.
    p.admit(&tx(&net, 103, 1, b""), &zero).unwrap();
    p.admit(&tx(&net, 103, 0, b""), &zero).unwrap();
    reap(&mut p, 0, 100, &[]);
    assert!(held(&p, &net, 103, 1));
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
    let first = p.reap(10, 3 * size, Round::new(1), []);
    assert_eq!(first.len(), 3, "byte limit");
    let first = who(&net, &first);
    let second = who(&net, &reap(&mut p, 2, 1, &[]));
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
    let id = p.id_of(&a).unwrap();
    assert_eq!(p.state(&id), Some(TxState::InFlight(Round::new(4))));
    // Building on that proposal, only the other is new; on another branch,
    // both are (D-144).
    assert_eq!(
        who(&net, &reap(&mut p, 10, 5, std::slice::from_ref(&a))),
        [(101, 0)]
    );
    assert_eq!(reap(&mut p, 10, 5, &[]).len(), 2);
    // A transaction proposed before gossip delivers it arrives in flight,
    // until the proposal is too old.
    let c = tx(&net, 102, 0, b"");
    let d = tx(&net, 103, 0, b"");
    p.observe_proposal([c.as_slice(), d.as_slice()], Round::new(6));
    p.admit(&c, &zero).unwrap();
    let id = p.id_of(&c).unwrap();
    assert_eq!(p.state(&id), Some(TxState::InFlight(Round::new(6))));
    p.observe_proposal([], Round::new(6 + 8 + 1));
    p.admit(&d, &zero).unwrap();
    let id = p.id_of(&d).unwrap();
    assert_eq!(p.state(&id), Some(TxState::Pending));
}

#[derive(Clone, Debug)]
enum Op {
    Admit {
        seed: u8,
        nonce: u64,
        body: u8,
    },
    /// Propose on the current chain; the payload becomes its newest block.
    Reap {
        max: usize,
        bytes: usize,
    },
    /// The newest uncommitted block is lost: the next one builds on its parent.
    Lose,
    Commit {
        seed: u8,
    },
    Tick,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        5 => (100u8..106, 0u64..12, any::<u8>()).prop_map(|(seed, nonce, body)| Op::Admit { seed, nonce, body }),
        2 => (1usize..8, 100usize..2000).prop_map(|(max, bytes)| Op::Reap { max, bytes }),
        1 => Just(Op::Lose),
        1 => (100u8..106).prop_map(|seed| Op::Commit { seed }),
        1 => Just(Op::Tick),
    ]
}

/// Held transactions of `seed` that wait behind a gap: (nonce, bytes).
fn waiting_of(
    present: &[(u8, u64, Vec<u8>)],
    seed: u8,
    committed: u64,
) -> impl Iterator<Item = &(u8, u64, Vec<u8>)> {
    let held = |n: u64| present.iter().any(|(s, m, _)| *s == seed && *m == n);
    // At most `per_sender` nonces are held, so a gap comes within that.
    let first_gap = (committed..=committed + 64)
        .find(|n| !held(*n))
        .unwrap_or(committed);
    present
        .iter()
        .filter(move |(s, n, _)| *s == seed && *n > first_gap)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Bounds always hold. Each reap carries, per sender, contiguous nonces
    /// starting exactly after those its chain carries, counted as execution
    /// would (D-144), so a lost block never leaves a gap. Admission never
    /// evicts a ready transaction, and a single eviction takes the highest
    /// waiting nonce of the sender with the most waiting (D-110), as the
    /// index chooses it (D-143). After a reap, nothing waits behind a gap
    /// longer than `waiting_views` (D-143).
    #[test]
    fn invariants_hold_under_any_sequence(ops in proptest::collection::vec(op(), 1..120)) {
        let net = TestNetwork::new(&[1, 1, 1, 1]);
        let limits = MempoolLimits {
            max_txs: 20,
            max_bytes: 4000,
            per_sender: 6,
            nonce_window: 8,
            in_flight_views: 3,
            waiting_views: 4,
        };
        let mut p = pool(&net, limits);
        let mut committed: BTreeMap<u8, u64> = BTreeMap::new();
        let mut chain: Vec<Vec<Vec<u8>>> = Vec::new();
        let mut view = 1u64;
        let mut pool_view = 0u64;
        let mut since: BTreeMap<Vec<u8>, u64> = BTreeMap::new();
        // Transactions admitted and not known to be gone, as (seed, nonce, bytes).
        let mut present: Vec<(u8, u64, Vec<u8>)> = Vec::new();
        let gone = |p: &Pool, b: &[u8]| p.id_of(b).and_then(|id| p.state(&id)).is_none();
        for op in ops {
            present.retain(|(_, _, b)| !gone(&p, b));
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
                    // The victim D-110 names, over waiting transactions not in flight.
                    let victim = (100u8..106)
                        .filter_map(|seed| {
                            let c = *committed.get(&seed).unwrap_or(&0);
                            let pending: Vec<u64> = waiting_of(&present, seed, c)
                                .filter(|(_, _, b)| {
                                    p.id_of(b).and_then(|id| p.state(&id)) == Some(TxState::Pending)
                                })
                                .map(|(_, n, _)| *n)
                                .collect();
                            let highest = *pending.iter().max()?;
                            Some(((pending.len(), account(seed)), (seed, highest)))
                        })
                        .max_by_key(|(key, _)| *key)
                        .map(|(_, v)| v);
                    let before = present.clone();
                    if p.admit(&bytes, &nonces).is_ok_and(|a| a.fresh) {
                        present.push((seed, nonce, bytes.clone()));
                        since.insert(bytes, pool_view);
                    }
                    for b in &ready_before {
                        prop_assert!(!gone(&p, b), "a ready transaction was evicted");
                    }
                    let evicted: Vec<(u8, u64)> = before.iter()
                        .filter(|(_, _, b)| gone(&p, b))
                        .map(|(s, n, _)| (*s, *n))
                        .collect();
                    if evicted.len() == 1 {
                        prop_assert_eq!(Some(evicted[0]), victim);
                    }
                }
                Op::Reap { max, bytes } => {
                    let ancestry: Vec<&[u8]> = chain.iter().flatten().map(Vec::as_slice).collect();
                    let out = p.reap(max, bytes, Round::new(view), ancestry);
                    pool_view = pool_view.max(view);
                    prop_assert!(out.len() <= max);
                    prop_assert!(out.iter().map(Vec::len).sum::<usize>() <= bytes);
                    // Each sender's next nonce after the chain, as execution counts it.
                    let mut after: BTreeMap<u8, u64> = BTreeMap::new();
                    for (s, n) in chain.iter().flat_map(|b| who(&net, b)) {
                        let next = after.entry(s).or_insert(*committed.get(&s).unwrap_or(&0));
                        if n == *next {
                            *next += 1;
                        }
                    }
                    let mut last: BTreeMap<u8, u64> = BTreeMap::new();
                    for (s, n) in who(&net, &out) {
                        let expected = last.get(&s).map_or_else(
                            || after.get(&s).copied().unwrap_or(*committed.get(&s).unwrap_or(&0)),
                            |prev| prev + 1,
                        );
                        prop_assert_eq!(n, expected, "a gap or a repeat in the chain");
                        last.insert(s, n);
                    }
                    if !out.is_empty() {
                        chain.push(out);
                    }
                    // D-143: nothing waits longer than `waiting_views`.
                    present.retain(|(_, _, b)| !gone(&p, b));
                    for seed in 100u8..106 {
                        let c = *committed.get(&seed).unwrap_or(&0);
                        for (_, n, b) in waiting_of(&present, seed, c) {
                            if p.id_of(b).and_then(|id| p.state(&id)) == Some(TxState::Pending) {
                                prop_assert!(
                                    since[b] + limits.waiting_views >= view,
                                    "nonce {} of {} waited too long", n, seed
                                );
                            }
                        }
                    }
                }
                Op::Lose => {
                    chain.pop();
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
            waiting_views: 4,
        };
        let mut pools = [pool(&net, limits), pool(&net, limits)];
        let mut committed: BTreeMap<u8, u64> = BTreeMap::new();
        let mut chain: Vec<Vec<Vec<u8>>> = Vec::new();
        let mut view = 1u64;
        for op in ops {
            let mut reaped = None;
            let answers: Vec<String> = pools
                .iter_mut()
                .map(|p| match &op {
                    Op::Admit { seed, nonce, body } => {
                        let c = *committed.get(seed).unwrap_or(&0);
                        let bytes = tx(&net, *seed, *nonce, &vec![*body; usize::from(*body) % 64]);
                        format!("{:?}", p.admit(&bytes, &move |_: &AccountId| c))
                    }
                    Op::Reap { max, bytes } => {
                        let ancestry = chain.iter().flatten().map(Vec::as_slice);
                        let out = p.reap(*max, *bytes, Round::new(view), ancestry);
                        let answer = format!("{out:?}");
                        reaped = Some(out);
                        answer
                    }
                    Op::Commit { seed } => {
                        p.committed([(account(*seed), committed.get(seed).unwrap_or(&0) + 2)]);
                        String::new()
                    }
                    Op::Lose | Op::Tick => String::new(),
                })
                .collect();
            prop_assert_eq!(&answers[0], &answers[1]);
            match op {
                Op::Commit { seed } => *committed.entry(seed).or_insert(0) += 2,
                Op::Tick => view += 1,
                Op::Lose => {
                    chain.pop();
                }
                Op::Reap { .. } => chain.extend(reaped.filter(|out: &Vec<Vec<u8>>| !out.is_empty())),
                Op::Admit { .. } => {}
            }
            prop_assert_eq!(
                (pools[0].len(), pools[0].bytes(), pools[0].senders(), pools[0].stats()),
                (pools[1].len(), pools[1].bytes(), pools[1].senders(), pools[1].stats())
            );
        }
    }
}
