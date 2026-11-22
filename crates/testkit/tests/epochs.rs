//! E6.3: validator-set changes in execution (D-149, D-161 to D-164), with
//! real keys, in both applications. The second required case of the
//! verification review: a live set change is accepted only as the specified
//! set-change entry, signed by a quorum of the outgoing set.

use sagittarius_config::{AppExecutor, Application};
use sagittarius_crypto::{Blake3Hasher, Ed25519Signer, Ed25519Verifier};
use sagittarius_execution::{Receipt, SetChangeOutcome, SystemState};
use sagittarius_orderbook::ExchangeReceipt;
use sagittarius_testkit::{TestNetwork, signer};
use sagittarius_types::{
    ENTRY_SET_CHANGE, Encode, EpochNumber, Executor, Height, ProtocolLimits, PublicKeyBytes,
    SetChange, SignatureBytes, SignerBitmap, Statement, Timing, ValidatorEntry, ValidatorIdScheme,
    VotingPower, entries_hash,
};

use SetChangeOutcome::{AlreadyPending, BadSignature, InvalidSet, NoQuorum, Pending, WrongEpoch};

fn v2(powers: &[u64]) -> TestNetwork {
    TestNetwork::v2(powers)
}

fn exchange_v2() -> TestNetwork {
    let genesis = sagittarius_orderbook::ExchangeGenesis::devnet(
        [sagittarius_types::account_id(
            &Blake3Hasher,
            &signer(9).public_key(),
        )],
        1 << 40,
        None,
    );
    TestNetwork::with_version(
        &[1, 1, 1, 1],
        Timing::DEFAULT,
        ProtocolLimits::DEFAULT,
        Application::Exchange(genesis),
        Some(2),
    )
}

fn entry_for(key: PublicKeyBytes, power: u64) -> ValidatorEntry {
    ValidatorEntry {
        id: sagittarius_crypto::Blake3IdScheme.validator_id(&key),
        public_key: key,
        voting_power: VotingPower::new(power),
    }
}

fn entries(net: &TestNetwork) -> Vec<ValidatorEntry> {
    net.set()
        .validators()
        .iter()
        .map(|v| entry_for(*v.public_key(), v.voting_power().get()))
        .collect()
}

/// The set with the last validator replaced by the key of seed 50.
fn replaced(net: &TestNetwork) -> Vec<ValidatorEntry> {
    let mut set = entries(net);
    set.pop();
    set.push(entry_for(
        Ed25519Signer::from_seed([50; 32]).public_key(),
        1,
    ));
    set.sort_by_key(|e| e.id);
    set
}

/// A set change to `validators` for `next_epoch`, signed by `signers` (set
/// indices of `net`'s set) over epoch `epoch`'s statement.
fn change(
    net: &TestNetwork,
    epoch: u64,
    next_epoch: u64,
    validators: Vec<ValidatorEntry>,
    signers: &[usize],
) -> SetChange {
    let mut signers = signers.to_vec();
    signers.sort_unstable();
    let unsigned = SetChange {
        next_epoch: EpochNumber::new(next_epoch),
        validators,
        signers: SignerBitmap::from_indices(signers.iter().copied(), 128).unwrap(),
        signatures: Vec::new(),
    };
    let statement = unsigned.statement(*net.context(), EpochNumber::new(epoch), &Blake3Hasher);
    SetChange {
        signatures: signers
            .iter()
            .map(|&i| statement.sign_with(net.signer(i)))
            .collect(),
        ..unsigned
    }
}

fn entry(change: &SetChange) -> Vec<u8> {
    let mut out = vec![ENTRY_SET_CHANGE];
    change.encode(&mut out);
    out
}

/// Executes one block per payload on a fresh executor; the receipts of each.
fn run(
    net: &TestNetwork,
    payloads: Vec<Vec<Vec<u8>>>,
) -> (
    AppExecutor<Blake3Hasher, Ed25519Verifier>,
    Vec<Vec<Vec<u8>>>,
) {
    let mut exec = AppExecutor::new(net.genesis(), Blake3Hasher, Ed25519Verifier);
    let receipts = net
        .chain_of(payloads)
        .iter()
        .map(|b| exec.apply_committed(b).unwrap().receipts)
        .collect();
    (exec, receipts)
}

fn outcomes(receipts: &[Vec<u8>]) -> Vec<SetChangeOutcome> {
    receipts
        .iter()
        .map(|r| match Receipt::from_bytes(r).unwrap() {
            Receipt::SetChange(o) => o,
            other => panic!("not a set-change receipt: {other:?}"),
        })
        .collect()
}

#[test]
fn a_quorum_signed_change_is_pending_and_a_second_is_refused() {
    let net = v2(&[1, 1, 1, 1]);
    let new_set = replaced(&net);
    let first = change(&net, 0, 1, new_set.clone(), &[0, 1, 2]);
    let second = change(&net, 0, 1, entries(&net), &[0, 1, 2, 3]);
    let (exec, receipts) = run(
        &net,
        vec![vec![entry(&first)], vec![entry(&second)], vec![]],
    );
    assert_eq!(outcomes(&receipts[0]), vec![Pending]);
    assert_eq!(outcomes(&receipts[1]), vec![AlreadyPending]);
    let system = exec.system().unwrap();
    assert_eq!(system.pending(), Some(&new_set[..]));
    assert_eq!(system.current(), &entries(&net)[..]);
    assert_eq!(system.recompute(&Blake3Hasher), *system.accumulator());

    // The pending set is part of the state root.
    let (unchanged, _) = run(&net, vec![vec![], vec![], vec![]]);
    assert_ne!(
        exec.last_result().unwrap().state_root,
        unchanged.last_result().unwrap().state_root
    );
}

#[test]
fn each_refusal_is_its_own_receipt_and_changes_nothing() {
    let net = v2(&[1, 1, 1, 1]);
    let new_set = replaced(&net);
    let ok = change(&net, 0, 1, new_set.clone(), &[0, 1, 2]);

    let mut forged = ok.clone();
    forged.signatures[1] = SignatureBytes::new([7; 64]);
    let mut stolen = ok.clone();
    // A real signature, but over epoch 1's statement.
    stolen.signatures = change(&net, 1, 1, new_set.clone(), &[0, 1, 2]).signatures;
    let mut duplicate = new_set.clone();
    duplicate.push(duplicate[0]);
    let mut zero = new_set.clone();
    zero[0].voting_power = VotingPower::ZERO;
    let mut mismatch = new_set.clone();
    mismatch[0].id = mismatch[1].id;
    let mut weak = new_set.clone();
    // The identity point has small order: no validator may hold it (D-142).
    let mut identity = [0u8; 32];
    identity[0] = 1;
    weak[0] = entry_for(PublicKeyBytes::new(identity), 1);
    weak.sort_by_key(|e| e.id);
    let mut beyond = ok.clone();
    beyond.signers = SignerBitmap::from_indices([0, 1, 4], 128).unwrap();
    let mut truncated = entry(&ok);
    truncated.pop();

    let cases: Vec<(Vec<u8>, Option<SetChangeOutcome>)> = vec![
        (
            entry(&change(&net, 0, 2, new_set.clone(), &[0, 1, 2])),
            Some(WrongEpoch),
        ),
        (
            entry(&change(&net, 0, 0, new_set.clone(), &[0, 1, 2])),
            Some(WrongEpoch),
        ),
        (
            entry(&change(&net, 0, 1, vec![], &[0, 1, 2])),
            Some(InvalidSet),
        ),
        (
            entry(&change(&net, 0, 1, duplicate, &[0, 1, 2])),
            Some(InvalidSet),
        ),
        (
            entry(&change(&net, 0, 1, zero, &[0, 1, 2])),
            Some(InvalidSet),
        ),
        (
            entry(&change(&net, 0, 1, mismatch, &[0, 1, 2])),
            Some(InvalidSet),
        ),
        (
            entry(&change(&net, 0, 1, weak, &[0, 1, 2])),
            Some(InvalidSet),
        ),
        (
            entry(&change(&net, 0, 1, new_set.clone(), &[0, 1])),
            Some(NoQuorum),
        ),
        (entry(&beyond), Some(NoQuorum)),
        (entry(&forged), Some(BadSignature)),
        (entry(&stolen), Some(BadSignature)),
        (truncated, None),
        // Cheap checks first: a wrong epoch with too few signers.
        (
            entry(&change(&net, 0, 2, new_set.clone(), &[0])),
            Some(WrongEpoch),
        ),
    ];
    let (exec, receipts) = run(&net, vec![cases.iter().map(|(e, _)| e.clone()).collect()]);
    for ((_, want), got) in cases.iter().zip(&receipts[0]) {
        let got = Receipt::from_bytes(got).unwrap();
        match want {
            Some(outcome) => assert_eq!(got, Receipt::SetChange(*outcome)),
            None => assert_eq!(got, Receipt::Malformed),
        }
    }
    let (empty, _) = run(&net, vec![vec![]]);
    assert_eq!(exec.system(), empty.system(), "refusals change nothing");
    // After all of them, the valid one is still accepted.
    let mut all: Vec<Vec<u8>> = cases.into_iter().map(|(e, _)| e).collect();
    all.push(entry(&ok));
    let (_, receipts) = run(&net, vec![all]);
    assert_eq!(
        Receipt::from_bytes(receipts[0].last().unwrap()).unwrap(),
        Receipt::SetChange(Pending)
    );
}

/// Quorum is measured in power, `W − ⌊(W − 1)/3⌋`: with powers 1 to 4 (W =
/// 10) it takes 7.
#[test]
fn quorum_is_power_not_count() {
    let net = v2(&[1, 2, 3, 4]);
    let index = |power: u64| (0..4).find(|&i| net.power(i) == power).unwrap();
    let new_set = replaced(&net);
    let at = change(&net, 0, 1, new_set.clone(), &[index(4), index(3)]);
    let mut below = vec![index(4), index(2)];
    below.sort_unstable();
    let below = change(&net, 0, 1, new_set.clone(), &below);
    let mut three_small = vec![index(1), index(2), index(3)];
    three_small.sort_unstable();
    let three_small = change(&net, 0, 1, new_set, &three_small);
    let (_, receipts) = run(
        &net,
        vec![
            vec![entry(&below)],
            vec![entry(&three_small)],
            vec![entry(&at)],
        ],
    );
    assert_eq!(outcomes(&receipts[0]), vec![NoQuorum]);
    assert_eq!(
        outcomes(&receipts[1]),
        vec![NoQuorum],
        "6 of 10 by three signers"
    );
    assert_eq!(
        outcomes(&receipts[2]),
        vec![Pending],
        "7 of 10 by two signers"
    );
}

/// The boundary claim names the pending set; the next epoch's first block
/// makes it current and clears it (D-161), and from then on a change must be
/// signed by the new set for the epoch after.
#[test]
fn the_pending_set_takes_over_at_the_boundary() {
    let net = v2(&[1, 1, 1, 1]);
    let new_set = replaced(&net);
    let mut payloads = vec![vec![]; 1_001];
    payloads[0] = vec![entry(&change(&net, 0, 1, new_set.clone(), &[0, 1, 2]))];
    let blocks = net.chain_of(payloads);
    let mut exec = AppExecutor::new(net.genesis(), Blake3Hasher, Ed25519Verifier);
    for block in &blocks[..1_000] {
        exec.apply_committed(block).unwrap();
        if block.height().get() < 1_000 {
            assert_eq!(exec.boundary_set_hash(block.height()), None);
        }
    }
    let expected = entries_hash(&Blake3Hasher, EpochNumber::new(1), &new_set);
    assert_eq!(exec.boundary_set_hash(Height::new(1_000)), Some(expected));
    assert_ne!(
        Some(expected),
        net.genesis().unchanged_next_set_hash(Height::new(1_000))
    );
    let system = exec.system().unwrap();
    assert_eq!(system.epoch(), EpochNumber::ZERO);

    exec.apply_committed(&blocks[1_000]).unwrap();
    let system = exec.system().unwrap();
    assert_eq!(system.epoch(), EpochNumber::new(1));
    assert_eq!(system.current(), &new_set[..]);
    assert_eq!(system.pending(), None);
    assert_eq!(system.recompute(&Blake3Hasher), *system.accumulator());
    assert_eq!(exec.boundary_set_hash(Height::new(1_001)), None);
}

/// The roll and the epoch rule at the system level, with a short epoch.
#[test]
fn epochs_follow_the_height_and_roll_without_a_change() {
    let net = v2(&[1, 1, 1, 1]);
    let current = entries(&net);
    let mut system = SystemState::genesis(&Blake3Hasher, 10, current.clone());
    assert_eq!(system.epoch_of(Height::new(1)), EpochNumber::ZERO);
    assert_eq!(system.epoch_of(Height::new(10)), EpochNumber::ZERO);
    assert_eq!(system.epoch_of(Height::new(11)), EpochNumber::new(1));
    system.enter(&Blake3Hasher, Height::new(10));
    assert_eq!(
        system.boundary_set_hash(&Blake3Hasher, Height::new(10)),
        Some(entries_hash(&Blake3Hasher, EpochNumber::new(1), &current))
    );
    // No change pending: the same validators run epoch 1.
    system.enter(&Blake3Hasher, Height::new(11));
    assert_eq!(system.epoch(), EpochNumber::new(1));
    assert_eq!(system.current(), &current[..]);
    // A change for epoch 2 needs epoch 1's statement.
    let body = change(&net, 1, 2, replaced(&net), &[0, 1, 2]).to_canonical_bytes();
    let stale = change(&net, 0, 2, replaced(&net), &[0, 1, 2]).to_canonical_bytes();
    let apply = |system: &mut SystemState, body: &[u8]| {
        system
            .apply_set_change(body, net.context(), &Blake3Hasher, &Ed25519Verifier)
            .unwrap()
    };
    assert_eq!(apply(&mut system, &stale), BadSignature);
    assert_eq!(apply(&mut system, &body), Pending);
    // Two epochs at once (a snapshot far behind is never restored this way,
    // but the rule holds): the pending set runs the next one, then carries on.
    system.enter(&Blake3Hasher, Height::new(31));
    assert_eq!(system.epoch(), EpochNumber::new(3));
    assert_eq!(system.current(), &replaced(&net)[..]);
    assert_eq!(system.recompute(&Blake3Hasher), *system.accumulator());
}

/// D-164: version 2 snapshots carry the system section and restore to the
/// same root; another format, a tampered section or an epoch that is not the
/// height's is refused.
#[test]
fn snapshots_carry_the_system_section() {
    for net in [v2(&[1, 1, 1, 1]), exchange_v2()] {
        let exchange = matches!(net.genesis().application(), Application::Exchange(_));
        let new_set = replaced(&net);
        let (exec, _) = run(
            &net,
            vec![
                vec![entry(&change(&net, 0, 1, new_set.clone(), &[0, 1, 2]))],
                vec![],
            ],
        );
        let snapshot = exec.snapshot().unwrap();
        assert_eq!(snapshot.state[0], if exchange { 4 } else { 3 });
        let mut restored = AppExecutor::new(net.genesis(), Blake3Hasher, Ed25519Verifier);
        restored.restore(&snapshot).unwrap();
        assert_eq!(restored.system(), exec.system());
        assert_eq!(restored.snapshot(), Some(snapshot.clone()));

        let fresh = || AppExecutor::new(net.genesis(), Blake3Hasher, Ed25519Verifier);
        let mut old_format = snapshot.clone();
        old_format.state[0] = if exchange { 2 } else { 1 };
        assert!(fresh().restore(&old_format).is_err());
        let mut no_pending = snapshot.clone();
        // Drop the pending set: the root no longer recomputes.
        let cut = no_pending.state.len() - (4 + 4 * 72) - 1;
        no_pending.state.truncate(cut);
        no_pending.state.push(0);
        assert!(fresh().restore(&no_pending).is_err());
        let mut late = snapshot.clone();
        late.height = Height::new(1_001);
        assert!(fresh().restore(&late).is_err());
    }
}

#[test]
fn the_exchange_executes_set_changes_too() {
    let net = exchange_v2();
    let new_set = replaced(&net);
    let ok = change(&net, 0, 1, new_set.clone(), &[0, 1, 2]);
    let few = change(&net, 0, 1, new_set.clone(), &[0]);
    let (exec, receipts) = run(&net, vec![vec![entry(&few), entry(&ok), entry(&ok)]]);
    let got: Vec<ExchangeReceipt> = receipts[0]
        .iter()
        .map(|r| ExchangeReceipt::from_bytes(r).unwrap())
        .collect();
    assert_eq!(
        got,
        vec![
            ExchangeReceipt::SetChange(NoQuorum),
            ExchangeReceipt::SetChange(Pending),
            ExchangeReceipt::SetChange(AlreadyPending),
        ]
    );
    assert_eq!(exec.system().unwrap().pending(), Some(&new_set[..]));
    assert_eq!(
        exec.boundary_set_hash(Height::new(1)),
        None,
        "height 1 is no boundary"
    );
}

/// Before version 2 there is no system section: a set-change entry is just
/// an entry that is not a transaction, and roots and snapshots are unchanged.
#[test]
fn version_1_chains_have_no_system_section() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let new_set = replaced(&net);
    let (exec, receipts) = run(
        &net,
        vec![vec![entry(&change(&net, 0, 1, new_set, &[0, 1, 2]))]],
    );
    assert!(exec.system().is_none());
    assert_eq!(
        Receipt::from_bytes(&receipts[0][0]).unwrap(),
        Receipt::Malformed
    );
    assert_eq!(exec.snapshot().unwrap().state[0], 1);
}
