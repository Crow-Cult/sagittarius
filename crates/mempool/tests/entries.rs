//! D-214: entries other than transactions (wallet actions and agent
//! transactions, D-212) in the mempool, through the application's
//! `EntryRules`. The rules here are a stand-in: an entry is
//! `kind ‖ account ‖ agent ‖ nonce ‖ signed`, one byte each.

use std::cell::Cell;
use std::collections::BTreeMap;

use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier};
use sagittarius_mempool::{Mempool, MempoolLimits, Rejection, TxState};
use sagittarius_testkit::signer;
use sagittarius_types::{
    AccountId, ChainId, Digest, ENTRY_AGENT_TRANSACTION, ENTRY_TRANSACTION, ENTRY_WALLET_ACTION,
    Encode, EntryRules, Identified, Lane, ProtocolContext, ProtocolLimits, PublicKeyBytes, Round,
    Transaction, TxId, account_id,
};

type Pool = Mempool<Blake3Hasher, Ed25519Verifier>;

fn context() -> ProtocolContext {
    ProtocolContext::new(ChainId::new(Digest::new([9; 32])), 4)
}

fn pool(limits: MempoolLimits) -> Pool {
    Mempool::new(
        Blake3Hasher,
        Ed25519Verifier,
        context(),
        ProtocolLimits::DEFAULT,
        limits,
    )
}

fn account(seed: u8) -> AccountId {
    AccountId::new(Digest::new([seed; 32]))
}

fn agent(seed: u8) -> PublicKeyBytes {
    PublicKeyBytes::new([seed; 32])
}

fn wallet_action(account: u8, nonce: u8, signed: bool) -> Vec<u8> {
    vec![ENTRY_WALLET_ACTION, account, 0, nonce, u8::from(signed)]
}

fn agent_tx(account: u8, agent: u8, nonce: u8, signed: bool) -> Vec<u8> {
    vec![
        ENTRY_AGENT_TRANSACTION,
        account,
        agent,
        nonce,
        u8::from(signed),
    ]
}

/// The stand-in rules: committed nonces by lane, a refusal per lane, and a
/// count of signature checks.
#[derive(Default)]
struct Rules {
    next: BTreeMap<Lane, u64>,
    refused: BTreeMap<Lane, &'static str>,
    checks: Cell<u32>,
}

impl EntryRules for Rules {
    fn identify(&self, entry: &[u8]) -> Option<Identified> {
        let &[kind, a, g, nonce, _] = entry else {
            return None;
        };
        let lane = match kind {
            ENTRY_WALLET_ACTION => Lane::Account(account(a)),
            ENTRY_AGENT_TRANSACTION => Lane::Agent(account(a), agent(g)),
            _ => return None,
        };
        let mut id = [0; 32];
        id[..5].copy_from_slice(entry);
        Some(Identified {
            id: TxId::new(Digest::new(id)),
            lane,
            nonce: u64::from(nonce),
        })
    }

    fn next_nonce(&self, _: &[u8], found: &Identified) -> Result<u64, &'static str> {
        if let Some(reason) = self.refused.get(&found.lane) {
            return Err(reason);
        }
        Ok(self.next.get(&found.lane).copied().unwrap_or(0))
    }

    fn verify(&self, entry: &[u8]) -> bool {
        self.checks.set(self.checks.get() + 1);
        entry[4] == 1
    }
}

#[test]
fn entries_are_admitted_in_their_own_lanes_by_the_same_rules() {
    let mut p = pool(MempoolLimits::DEFAULT);
    let mut rules = Rules::default();
    rules.next.insert(Lane::Account(account(1)), 3);
    // A wallet action and two agents of one account: three lanes.
    let w = p.admit_entry(&wallet_action(1, 3, true), &rules).unwrap();
    assert_eq!(
        (w.lane, w.nonce, w.fresh),
        (Lane::Account(account(1)), 3, true)
    );
    let a = p.admit_entry(&agent_tx(1, 7, 0, true), &rules).unwrap();
    assert_eq!(a.lane, Lane::Agent(account(1), agent(7)));
    p.admit_entry(&agent_tx(1, 8, 0, true), &rules).unwrap();
    assert_eq!(p.senders(), 3);
    assert_eq!(p.state(&w.id), Some(TxState::Pending));
    // A duplicate is known, not an error, and checks no signature.
    let before = rules.checks.get();
    assert!(
        !p.admit_entry(&wallet_action(1, 3, true), &rules)
            .unwrap()
            .fresh
    );
    assert_eq!(rules.checks.get(), before);
    // Stale, too far ahead and taken, all before any signature.
    assert_eq!(
        p.admit_entry(&wallet_action(1, 2, true), &rules),
        Err(Rejection::Stale { nonce: 2, next: 3 })
    );
    assert_eq!(
        p.admit_entry(&agent_tx(1, 7, 64, true), &rules),
        Err(Rejection::TooFarAhead { nonce: 64, next: 0 })
    );
    assert_eq!(
        p.admit_entry(&agent_tx(1, 7, 0, false), &rules),
        Err(Rejection::NonceTaken { nonce: 0 })
    );
    assert_eq!(rules.checks.get(), before);
    // A bad signature, after the cheap checks.
    assert_eq!(
        p.admit_entry(&agent_tx(1, 7, 1, false), &rules),
        Err(Rejection::BadSignature)
    );
    assert_eq!(rules.checks.get(), before + 1);
    // Not identified: malformed; the application's refusal: refused, with
    // no signature checked.
    assert_eq!(
        p.admit_entry(&[ENTRY_WALLET_ACTION, 1], &rules),
        Err(Rejection::Malformed)
    );
    rules
        .refused
        .insert(Lane::Agent(account(2), agent(7)), "unknown agent");
    assert_eq!(
        p.admit_entry(&agent_tx(2, 7, 0, true), &rules),
        Err(Rejection::Refused("unknown agent"))
    );
    assert_eq!(rules.checks.get(), before + 1);
    assert_eq!(p.len(), 3);
}

#[test]
fn reaping_keeps_kind_bytes_counts_ancestry_and_commit_drops_dead_lanes() {
    let mut p = pool(MempoolLimits::DEFAULT);
    let rules = Rules::default();
    let ctx = context();
    let tx = Transaction::sign(&signer(5), &ctx, 0, vec![]).to_canonical_bytes();
    p.admit(&tx, &|_: &AccountId| 0).unwrap();
    for n in 0..3 {
        p.admit_entry(&agent_tx(1, 7, n, true), &rules).unwrap();
    }
    p.admit_entry(&wallet_action(1, 0, true), &rules).unwrap();
    // The ancestry already carries the agent's nonce 0: its run starts at 1.
    let out = p.reap_with(
        100,
        1 << 20,
        Round::new(1),
        [agent_tx(1, 7, 0, true).as_slice()],
        &rules,
    );
    let mut expected = vec![
        Transaction::to_entry(&tx, &ctx),
        agent_tx(1, 7, 1, true),
        agent_tx(1, 7, 2, true),
        wallet_action(1, 0, true),
    ];
    let mut got = out.clone();
    expected.sort();
    got.sort();
    assert_eq!(
        got, expected,
        "entries keep their kind; the transaction gets 0x00"
    );
    assert!(out.iter().any(|e| e[0] == ENTRY_TRANSACTION));
    let id = rules.identify(&agent_tx(1, 7, 1, true)).unwrap().id;
    assert_eq!(p.state(&id), Some(TxState::InFlight(Round::new(1))));

    // A proposal seen from another leader marks its entries in flight.
    let mut q = pool(MempoolLimits::DEFAULT);
    q.admit_entry(&wallet_action(3, 0, true), &rules).unwrap();
    let wid = rules.identify(&wallet_action(3, 0, true)).unwrap().id;
    q.observe_proposal_with(
        [wallet_action(3, 0, true).as_slice()],
        Round::new(4),
        &rules,
    );
    assert_eq!(q.state(&wid), Some(TxState::InFlight(Round::new(4))));

    // Committed: the agent's lane is dead (revoked), its entries go.
    p.committed_lanes([(Lane::Agent(account(1), agent(7)), u64::MAX)]);
    assert_eq!(p.state(&id), None);
    assert_eq!(p.len(), 2);
    // Without rules, the same entries are neither held nor counted.
    let mut r = pool(MempoolLimits::DEFAULT);
    assert_eq!(
        r.admit_entry(&wallet_action(1, 0, true), &sagittarius_mempool::NoEntries),
        Err(Rejection::Malformed)
    );
    let _ = account_id(&Blake3Hasher, &signer(5).public_key()).to_canonical_bytes();
}

#[test]
fn entries_share_the_pools_bounds() {
    let limits = MempoolLimits {
        max_txs: 2,
        per_sender: 2,
        ..MempoolLimits::DEFAULT
    };
    let mut p = pool(limits);
    let rules = Rules::default();
    p.admit_entry(&agent_tx(1, 7, 0, true), &rules).unwrap();
    p.admit_entry(&agent_tx(1, 7, 1, true), &rules).unwrap();
    assert_eq!(
        p.admit_entry(&agent_tx(1, 7, 2, true), &rules),
        Err(Rejection::SenderFull)
    );
    assert_eq!(
        p.admit_entry(&wallet_action(2, 0, true), &rules),
        Err(Rejection::PoolFull)
    );
}
