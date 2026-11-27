//! E9.3 (D-217 to D-220): evidence, slashing and removal in the exchange.
//! The vectors of `vectors/accountability.txt` (from `tools/vectors/gen.py`)
//! recomputed in Rust, and version 5 chains run end to end: evidence of
//! each kind caught and slashed at the correlated rate, every refusal, the
//! caught key gone from the next set and barred from set changes, a chain
//! with no member left halting, snapshots.

use std::collections::BTreeMap;

use sagittarius_config::{Application, GenesisConfig};
use sagittarius_crypto::{Blake3Hasher, Ed25519Verifier, WalletChecks};
use sagittarius_execution::{ExecutionError, SetChangeOutcome, SystemState};
use sagittarius_orderbook::element;
use sagittarius_orderbook::{
    AssetId, BondGenesis, Bonding, EvidenceOutcome, ExchangeExecutor, ExchangeGenesis,
    ExchangeReceipt, FLOOR_PPB, GenesisStake, PPB, SNAPSHOT_VERSION_STAKE,
};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    AccountId, BlockId, ClaimBody, ClaimOrBlock, Digest, Domain, ENTRY_SET_CHANGE, Encode,
    EpochNumber, Evidence, ExecutionResult, Executor, Hasher, Height, Millis, ParentCertificate,
    Payload, ProtocolLimits, Round, SetChange, SetChangeStatement, SignerBitmap, Slot, Statement,
    Timing, ValidatedBlock, ValidatorEntry, Wire, decode_exact_with, entries_hash,
};

type Exec = ExchangeExecutor<Blake3Hasher, Ed25519Verifier, WalletChecks>;

const VECTORS: &str = include_str!("vectors/accountability.txt");
const STAKE: AssetId = AssetId(2);
const BOND: u64 = 10_000;
/// The test chains' evidence window: 5 s of block time.
const WINDOW: u64 = 5_000;
const T0: u64 = 1_800_000_000_000;

fn vectors() -> BTreeMap<&'static str, Vec<u8>> {
    VECTORS
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| {
            let (name, hex) = l.split_once(' ').expect("name hex");
            let bytes = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
                .collect();
            (name, bytes)
        })
        .collect()
}

fn wire() -> Wire {
    Wire::with_epochs(5, ProtocolLimits::DEFAULT, 1_000)
}

fn decode(entry: &[u8]) -> Option<Evidence> {
    assert_eq!(entry[0], sagittarius_types::ENTRY_EVIDENCE);
    decode_exact_with::<Evidence>(&entry[1..], &wire()).ok()
}

#[test]
#[allow(clippy::too_many_lines)] // one pass over the vector file
fn rust_matches_the_accountability_vectors() {
    let v = vectors();
    let config = GenesisConfig::from_bytes(&v["genesis_config"]).expect("decodes");
    assert_eq!(config.to_bytes(), v["genesis_config"]);
    let genesis = config.validate().expect("a valid version 5 genesis");
    assert_eq!(genesis.chain_id().as_bytes(), v["chain_id"].as_slice());
    let context = *genesis.context();
    assert_eq!(context.to_canonical_bytes(), v["context"]);
    let Application::Exchange(exchange) = genesis.application() else {
        panic!("the exchange");
    };
    let bonds = exchange.bonding.as_ref().expect("the bond section");
    assert_eq!(bonds.to_canonical_bytes(), v["bond_genesis"]);
    let entries = genesis.config().validators.clone();
    let epoch3 = entries_hash(&Blake3Hasher, EpochNumber::new(3), &entries);
    assert_eq!(epoch3.as_bytes(), v["epoch3.set_hash"].as_slice());

    // Evidence of each kind: decodes, re-encodes, checks, verifies.
    let offender = entries.iter().find(|e| e.voting_power.get() == 2).unwrap();
    let ids = sagittarius_types::HashedIds(&Blake3Hasher);
    for name in [
        "evidence.proposals.entry",
        "evidence.votes.entry",
        "evidence.state.entry",
        "evidence.boundary.entry",
    ] {
        let e = decode(&v[name]).unwrap_or_else(|| panic!("{name} decodes"));
        assert_eq!(e.entry(), v[name], "{name}");
        e.check(&ids, &Ed25519Verifier).expect(name);
        assert!(e.verify(context, &Ed25519Verifier), "{name}");
        assert_eq!(e.member(), Some(offender), "{name}");
        assert_eq!(e.set_hash(&Blake3Hasher), epoch3, "{name}");
    }
    let votes = decode(&v["evidence.votes.entry"]).unwrap();
    assert_eq!(
        votes.id(&Blake3Hasher, &context).as_bytes(),
        v["evidence.votes.id"].as_slice()
    );
    // Rebuilt from the two statements, in either order: the same bytes.
    let sagittarius_types::Offence::Votes {
        view,
        blocks,
        signatures,
    } = votes.offence
    else {
        panic!("votes");
    };
    let rebuilt = Evidence::new(
        votes.offender,
        votes.epoch,
        entries.clone(),
        Slot::Vote(view),
        (ClaimOrBlock::Block(blocks[1]), signatures[1]),
        (ClaimOrBlock::Block(blocks[0]), signatures[0]),
    )
    .unwrap();
    assert_eq!(rebuilt.entry(), v["evidence.votes.entry"]);

    // Refusals, each where the spec puts it.
    for name in [
        "refused.identical",
        "refused.order",
        "refused.state_outside_epoch",
    ] {
        assert!(decode(&v[name]).is_none(), "{name}: Malformed");
    }
    let wrong = decode(&v["refused.wrong_set"]).unwrap();
    assert_ne!(wrong.set_hash(&Blake3Hasher), epoch3, "WrongSet");
    assert!(decode(&v["refused.not_member"]).unwrap().member().is_none());
    for name in ["refused.forged", "refused.other_chain"] {
        let e = decode(&v[name]).unwrap();
        assert!(
            e.member().is_some() && !e.verify(context, &Ed25519Verifier),
            "{name}"
        );
    }
    for (name, epoch) in [("refused.too_old", 2), ("refused.unknown_epoch", 4)] {
        let e = decode(&v[name]).unwrap();
        assert_eq!(e.epoch, EpochNumber::new(epoch));
        assert!(e.verify(context, &Ed25519Verifier), "{name}: signed");
    }

    // Receipts.
    let slashed = ExchangeReceipt::Evidence(EvidenceOutcome::Slashed {
        amount: 600,
        rate_ppb: 600_000_000,
    });
    assert_eq!(slashed.to_canonical_bytes(), v["receipt.evidence.slashed"]);
    assert_eq!(
        ExchangeReceipt::from_bytes(&v["receipt.evidence.slashed"]).unwrap(),
        slashed
    );
    assert_eq!(
        ExchangeReceipt::SetChange(SetChangeOutcome::RemovedKey).to_canonical_bytes(),
        v["receipt.set_change.removed_key"]
    );

    // State elements: tags, keys and two leaves.
    for name in [
        "registration",
        "bond",
        "unbonding",
        "caught",
        "served",
        "burnt",
        "epoch",
    ] {
        let e = &v[format!("element.{name}").as_str()];
        assert_eq!(
            element::key(e).unwrap(),
            v[format!("element.{name}.key_v2").as_str()].as_slice(),
            "{name}"
        );
    }
    let off = offender.id;
    assert_eq!(
        element::stake(element::BOND, &[&off, &400u64]),
        v["element.bond"]
    );
    assert_eq!(
        element::stake(
            element::CAUGHT,
            &[
                &off,
                &3u64,
                &2u64,
                &10u64,
                &0u64,
                &1_000u64,
                &600_000_000u32,
                &600u64
            ]
        ),
        v["element.caught"]
    );
    assert_eq!(
        element::stake(element::EPOCH, &[&3u64, &epoch3, &10u64, &0u64]),
        v["element.epoch"]
    );
    for name in ["bond", "caught"] {
        let e = &v[format!("element.{name}").as_str()];
        let path = Blake3Hasher.digest(Domain::StateKey, element::key(e).unwrap());
        let mut leaf = path.as_bytes().to_vec();
        leaf.extend_from_slice(e);
        assert_eq!(
            Blake3Hasher.digest(Domain::StateLeaf, &leaf).as_bytes(),
            v[format!("element.{name}.leaf").as_str()].as_slice()
        );
    }
}

// ---- version 5 chains ----

/// Four validators of powers 1 to 4, each bonded `BOND` STAKE from its
/// operator account, a 5 s evidence window and 6 s unbonding.
fn network(powers: &[u64]) -> TestNetwork {
    let ids: Vec<_> = (1..=powers.len())
        .map(|seed| {
            let key = sagittarius_testkit::signer(u8::try_from(seed).unwrap()).public_key();
            sagittarius_types::ValidatorIdScheme::validator_id(
                &sagittarius_types::HashedIds(&Blake3Hasher),
                &key,
            )
        })
        .collect();
    let mut sorted = ids.clone();
    sorted.sort();
    let mut exchange = ExchangeGenesis::devnet([], 0, None);
    exchange.assets.push(sagittarius_orderbook::Asset {
        id: STAKE,
        symbol: b"STAKE".to_vec(),
        decimals: 0,
    });
    exchange.bonding = Some(BondGenesis {
        bonding: Bonding {
            asset: STAKE,
            min_bond: 1_000,
            evidence_window_ms: WINDOW,
            unbonding_ms: WINDOW + 1_000,
        },
        validators: sorted
            .iter()
            .map(|&validator| GenesisStake {
                validator,
                operator: AccountId::new(Digest::new([0x0B; 32])),
                bond: BOND,
            })
            .collect(),
    });
    TestNetwork::with_version(
        powers,
        Timing::DEFAULT,
        ProtocolLimits::DEFAULT,
        Application::Exchange(exchange),
        Some(5),
    )
}

fn exchange_of(net: &TestNetwork) -> ExchangeGenesis {
    match net.genesis().application() {
        Application::Exchange(e) => e.clone(),
        Application::KeyValue => unreachable!(),
    }
}

fn executor(net: &TestNetwork) -> Exec {
    ExchangeExecutor::new(
        Blake3Hasher,
        Ed25519Verifier,
        WalletChecks,
        *net.context(),
        ProtocolLimits::DEFAULT,
        &exchange_of(net),
    )
    .unwrap()
    .with_system(SystemState::genesis(
        &Blake3Hasher,
        1_000,
        net.genesis().config().validators.clone(),
    ))
}

/// Builds blocks of consecutive heights, 10 ms apart, across epochs as
/// `TestNetwork::epoch_chain` does (D-166).
struct Chain {
    net: TestNetwork,
    parent: sagittarius_types::ParentRef,
    justify: ParentCertificate,
    validator: sagittarius_types::BlockValidator<Blake3Hasher, Ed25519Verifier>,
    round: u64,
    time: u64,
}

impl Chain {
    fn new(net: TestNetwork) -> Self {
        let parent = net.genesis_parent();
        let validator = net.block_validator();
        Self {
            net,
            parent,
            justify: ParentCertificate::Genesis,
            validator,
            round: 0,
            time: T0,
        }
    }

    fn block(&mut self, entries: Vec<Vec<u8>>) -> ValidatedBlock {
        let height = self.parent.height.get() + 1;
        let epoch = EpochNumber::new((height - 1) / 1_000);
        if epoch != self.validator.certs().set().epoch() {
            self.validator = self.net.validator_in(epoch, self.parent.id);
            self.justify = ParentCertificate::EpochStart(epoch);
            self.parent.round = Round::ZERO;
            self.round = 0;
        }
        self.round += 1;
        self.time += 10;
        let mut block = self.net.block_at(
            &self.parent,
            self.justify.clone(),
            Round::new(self.round),
            Payload::new(entries),
            Millis::new(self.time),
        );
        block.header.epoch = epoch;
        let block = self
            .validator
            .validate_block(block, &self.parent)
            .expect("fixture block is valid");
        self.parent = block.as_parent();
        self.justify = ParentCertificate::Quorum(self.net.qc_in(
            epoch,
            block.round(),
            block.id(),
            0..self.net.len(),
        ));
        block
    }

    fn run(&mut self, exec: &mut Exec, entries: Vec<Vec<u8>>) -> Vec<ExchangeReceipt> {
        let block = self.block(entries);
        let result = exec.apply_committed(&block).unwrap();
        exec.state().audit().expect("invariants hold");
        receipts(&result)
    }

    /// Empty blocks up to height `height` (inclusive).
    fn up_to(&mut self, exec: &mut Exec, height: u64) -> Result<(), ExecutionError> {
        while exec.applied_height().get() < height {
            let block = self.block(vec![]);
            exec.apply_committed(&block)?;
        }
        Ok(())
    }
}

fn receipts(result: &ExecutionResult) -> Vec<ExchangeReceipt> {
    result
        .receipts
        .iter()
        .map(|r| ExchangeReceipt::from_bytes(r).unwrap())
        .collect()
}

/// Validator `index` votes for two blocks in `view` of `epoch`, with the
/// set `entries` carried.
fn double_vote(
    net: &TestNetwork,
    index: usize,
    epoch: u64,
    view: u64,
    entries: Vec<ValidatorEntry>,
) -> Vec<u8> {
    let signer = net.signer(index);
    let vote = |block: u8| {
        let block = BlockId::new(Digest::new([block; 32]));
        let s = net.vote_statement_in(EpochNumber::new(epoch), Round::new(view), block);
        let sig = signer.sign(Domain::VoteSignature, &s.to_canonical_bytes());
        (ClaimOrBlock::Block(block), sig)
    };
    Evidence::new(
        signer.public_key(),
        EpochNumber::new(epoch),
        entries,
        Slot::Vote(Round::new(view)),
        vote(0xA1),
        vote(0xB2),
    )
    .unwrap()
    .entry()
}

/// Validator `index` signs two state roots for height `height`.
fn double_claim(net: &TestNetwork, index: usize, height: u64) -> Vec<u8> {
    let signer = net.signer(index);
    let claim = |root: u8| {
        let body = ClaimBody {
            block_id: BlockId::new(Digest::new([0x44; 32])),
            state_root: Digest::new([root; 32]),
            next_set_hash: None,
        };
        let s = sagittarius_types::StateStatement {
            context: *net.context(),
            epoch: EpochNumber::ZERO,
            claim: sagittarius_types::StateClaim {
                height: Height::new(height),
                block_id: body.block_id,
                commitment: 2,
                state_root: body.state_root,
                next_set_hash: None,
            },
        };
        (
            ClaimOrBlock::Claim(body),
            signer.sign(Domain::StateSignature, &s.to_canonical_bytes()),
        )
    };
    Evidence::new(
        signer.public_key(),
        EpochNumber::ZERO,
        net.genesis().config().validators.clone(),
        Slot::State(Height::new(height), 2),
        claim(0x33),
        claim(0x34),
    )
    .unwrap()
    .entry()
}

fn index_of_power(net: &TestNetwork, power: u64) -> usize {
    (0..net.len()).find(|&i| net.power(i) == power).unwrap()
}

#[test]
fn evidence_is_caught_slashed_at_the_correlated_rate_and_burnt() {
    let net = network(&[1, 2, 3, 4]);
    let entries = net.genesis().config().validators.clone();
    let mut exec = executor(&net);
    let mut chain = Chain::new(network(&[1, 2, 3, 4]));
    let supply = exec.state().supply_of(STAKE);
    let one = index_of_power(&net, 1);
    let two = index_of_power(&net, 2);
    // Power 1 of 10: 10%, tripled to 30%.
    let r = chain.run(
        &mut exec,
        vec![double_vote(&net, one, 0, 7, entries.clone())],
    );
    assert_eq!(
        r,
        [ExchangeReceipt::Evidence(EvidenceOutcome::Slashed {
            amount: 3_000,
            rate_ppb: 300_000_000
        })]
    );
    // Power 2, in the same window: 30% caught, 90% for both. The first is
    // raised by 6,000 more.
    let r = chain.run(&mut exec, vec![double_claim(&net, two, 10)]);
    assert_eq!(
        r,
        [ExchangeReceipt::Evidence(EvidenceOutcome::Slashed {
            amount: 9_000,
            rate_ppb: 900_000_000
        })]
    );
    let state = exec.state();
    let first = state.caught(&net.id(one)).unwrap();
    assert_eq!((first.rate_ppb, first.slashed), (900_000_000, 9_000));
    assert_eq!(state.bonded(&net.id(one)), BOND - 9_000);
    assert_eq!(state.burnt(STAKE), 18_000);
    assert_eq!(state.supply_of(STAKE), supply - 18_000);
    // Each offence counts once per key, whatever slot.
    let r = chain.run(&mut exec, vec![double_vote(&net, one, 0, 8, entries)]);
    assert_eq!(
        r,
        [ExchangeReceipt::Evidence(EvidenceOutcome::AlreadyCaught)]
    );
    const { assert!(PPB == 1_000_000_000) };
}

#[test]
fn every_refusal_comes_in_order() {
    let net = network(&[1, 2, 3, 4]);
    let entries = net.genesis().config().validators.clone();
    let mut exec = executor(&net);
    let mut chain = Chain::new(network(&[1, 2, 3, 4]));
    let three = index_of_power(&net, 3);
    // A future epoch; another set; a non-member; a forged signature.
    let future = double_vote(&net, three, 1, 7, entries.clone());
    let mut other = entries.clone();
    other[0].voting_power = sagittarius_types::VotingPower::new(9);
    let wrong_set = double_vote(&net, three, 0, 7, other);
    let outsider = {
        let signer = sagittarius_testkit::signer(5);
        let vote = |b: u8| {
            let block = BlockId::new(Digest::new([b; 32]));
            let s = net.vote_statement(Round::new(7), block);
            (
                ClaimOrBlock::Block(block),
                signer.sign(Domain::VoteSignature, &s.to_canonical_bytes()),
            )
        };
        Evidence::new(
            signer.public_key(),
            EpochNumber::ZERO,
            entries.clone(),
            Slot::Vote(Round::new(7)),
            vote(1),
            vote(2),
        )
        .unwrap()
        .entry()
    };
    let mut forged = double_vote(&net, three, 0, 7, entries.clone());
    let last = forged.len() - 1;
    forged[last] ^= 1;
    let mut malformed = double_vote(&net, three, 0, 7, entries.clone());
    malformed.push(0);
    let r = chain.run(
        &mut exec,
        vec![future, wrong_set, outsider, forged, malformed],
    );
    assert_eq!(
        r,
        [
            ExchangeReceipt::Evidence(EvidenceOutcome::UnknownEpoch),
            ExchangeReceipt::Evidence(EvidenceOutcome::WrongSet),
            ExchangeReceipt::Evidence(EvidenceOutcome::NotMember),
            ExchangeReceipt::BadSignature,
            ExchangeReceipt::Malformed,
        ]
    );
    assert!(exec.state().caught_keys().is_empty());
    // Epoch 0 ends at 1,000; more than the window later its evidence is too
    // old.
    chain.up_to(&mut exec, 1_000).unwrap();
    let ended = exec
        .state()
        .epoch_times(EpochNumber::ZERO)
        .unwrap()
        .ended_at;
    assert_eq!(ended, chain.time);
    let late = double_vote(&net, three, 0, 9, entries.clone());
    let r = chain.run(&mut exec, vec![late.clone()]);
    assert!(matches!(
        r[0],
        ExchangeReceipt::Evidence(EvidenceOutcome::Slashed { .. })
    ));
    // Exactly the window after its epoch's end it is still accepted; a
    // millisecond later it is too old.
    for (after, outcome) in [(WINDOW, None), (WINDOW + 1, Some(EvidenceOutcome::TooOld))] {
        let net2 = network(&[1, 2, 3, 4]);
        let mut exec2 = executor(&net2);
        let mut chain2 = Chain::new(network(&[1, 2, 3, 4]));
        chain2.up_to(&mut exec2, 1_000).unwrap();
        // The next block is `after` past the end.
        chain2.time += after - 10;
        let r = chain2.run(&mut exec2, vec![late.clone()]);
        match outcome {
            Some(o) => assert_eq!(r, [ExchangeReceipt::Evidence(o)]),
            None => assert!(matches!(
                r[0],
                ExchangeReceipt::Evidence(EvidenceOutcome::Slashed { .. })
            )),
        }
    }
}

#[test]
fn a_lone_small_offender_pays_the_floor() {
    // Power 1 of 100: three times 1% is 3%, under the 5% floor.
    let net = network(&[1, 33, 33, 33]);
    let entries = net.genesis().config().validators.clone();
    let mut exec = executor(&net);
    let mut chain = Chain::new(network(&[1, 33, 33, 33]));
    let one = index_of_power(&net, 1);
    let r = chain.run(&mut exec, vec![double_vote(&net, one, 0, 4, entries)]);
    assert_eq!(
        r,
        [ExchangeReceipt::Evidence(EvidenceOutcome::Slashed {
            amount: 500,
            rate_ppb: u32::try_from(FLOOR_PPB).unwrap()
        })]
    );
}

#[test]
fn frozen_offenders_are_raised_across_epochs_and_rates_never_fall() {
    let net = network(&[1, 2, 3, 4]);
    let entries = net.genesis().config().validators.clone();
    let mut exec = executor(&net);
    let mut chain = Chain::new(network(&[1, 2, 3, 4]));
    let (one, two) = (index_of_power(&net, 1), index_of_power(&net, 2));
    let (a, b) = (net.id(one), net.id(two));
    // A, power 1 of 10, in epoch 0: 30%.
    chain.run(
        &mut exec,
        vec![double_vote(&net, one, 0, 3, entries.clone())],
    );
    assert_eq!(exec.state().caught(&a).unwrap().rate_ppb, 300_000_000);
    chain.up_to(&mut exec, 1_000).unwrap();
    let end0 = chain.time;
    // Its bond (7,000) is above the minimum: it leaves for being caught.
    assert!(exec.state().bonded(&a) >= 1_000);
    let kept: Vec<_> = entries.iter().copied().filter(|e| e.id != a).collect();
    assert_eq!(exec.system().unwrap().next_validators(), kept.as_slice());
    // B, power 2 of 9, in epoch 1, exactly the window after A's offence:
    // both count, 1/10 + 2/9 tripled, and A, still frozen, is raised too.
    chain.time = end0 + WINDOW - 10;
    let r = chain.run(&mut exec, vec![double_vote(&net, two, 1, 3, kept.clone())]);
    let rate = 3 * (100_000_000 + 222_222_222);
    assert_eq!(
        r,
        [ExchangeReceipt::Evidence(EvidenceOutcome::Slashed {
            amount: 9_666,
            rate_ppb: rate
        })]
    );
    let state = exec.state();
    assert_eq!(state.caught(&a).unwrap().rate_ppb, rate);
    assert_eq!(state.bonded(&a), BOND - 9_666);
    // Epoch 1 ends: B's offence now dates from its end, more than the
    // window after A's, but its rate does not fall.
    chain.up_to(&mut exec, 2_000).unwrap();
    let record = exec.state().caught(&b).unwrap();
    assert_eq!(record.offence_time, chain.time);
    assert!(record.offence_time - end0 > WINDOW);
    assert_eq!((record.rate_ppb, record.slashed), (rate, 9_666));
    assert_eq!(exec.state().bonded(&b), BOND - 9_666);
    assert_eq!(exec.state().burnt(STAKE), 2 * 9_666);
}

#[test]
fn a_caught_key_leaves_the_next_set_for_good() {
    let net = network(&[1, 2, 3, 4]);
    let entries = net.genesis().config().validators.clone();
    let mut exec = executor(&net);
    let mut chain = Chain::new(network(&[1, 2, 3, 4]));
    let four = index_of_power(&net, 4);
    let caught = net.id(four);
    chain.run(
        &mut exec,
        vec![double_vote(&net, four, 0, 3, entries.clone())],
    );
    // A set change naming it is refused, after the set's own checks.
    let statement = |set: &[ValidatorEntry]| SetChangeStatement {
        context: *net.context(),
        epoch: EpochNumber::ZERO,
        next_epoch: EpochNumber::new(1),
        set_hash: entries_hash(&Blake3Hasher, EpochNumber::new(1), set),
    };
    let signed = |set: Vec<ValidatorEntry>| {
        let bytes = statement(&set).to_canonical_bytes();
        let mut entry = vec![ENTRY_SET_CHANGE];
        SetChange {
            next_epoch: EpochNumber::new(1),
            signatures: (0..net.len())
                .map(|i| net.signer(i).sign(SetChangeStatement::DOMAIN, &bytes))
                .collect(),
            validators: set,
            signers: SignerBitmap::from_indices(0..net.len(), net.len()).unwrap(),
        }
        .encode(&mut entry);
        entry
    };
    let r = chain.run(&mut exec, vec![signed(entries.clone())]);
    assert_eq!(
        r,
        [ExchangeReceipt::SetChange(SetChangeOutcome::RemovedKey)]
    );
    // At the boundary the next set drops it; the claim names that set.
    chain.up_to(&mut exec, 1_000).unwrap();
    let kept: Vec<_> = entries.iter().copied().filter(|e| e.id != caught).collect();
    assert_eq!(exec.system().unwrap().next_validators(), kept.as_slice());
    assert_eq!(
        exec.boundary_set_hash(Height::new(1_000)),
        Some(entries_hash(&Blake3Hasher, EpochNumber::new(1), &kept))
    );
    let record = exec.state().caught(&caught).unwrap();
    assert_eq!(record.offence_time, chain.time, "its epoch's end");
    assert_eq!(exec.state().served_until(&caught), chain.time);
    chain.run(&mut exec, vec![]);
    assert_eq!(exec.system().unwrap().current(), kept.as_slice());
    assert!(exec.state().epoch_times(EpochNumber::new(1)).is_some());
    // Snapshots carry the stake and restore the same root.
    let snapshot = exec.snapshot().unwrap();
    assert_eq!(snapshot.state[0], SNAPSHOT_VERSION_STAKE);
    let mut restored = executor(&net);
    restored.restore(&snapshot).unwrap();
    assert_eq!(restored.state(), exec.state());
    assert_eq!(
        restored.state().recompute(&Blake3Hasher),
        *exec.state().accumulator()
    );
}

#[test]
fn with_every_member_caught_the_chain_halts_at_the_boundary() {
    let net = network(&[1, 1, 1, 1]);
    let entries = net.genesis().config().validators.clone();
    let mut exec = executor(&net);
    let mut chain = Chain::new(network(&[1, 1, 1, 1]));
    let evidence = (0..4)
        .map(|i| double_vote(&net, i, 0, 5, entries.clone()))
        .collect();
    let r = chain.run(&mut exec, evidence);
    // 25%, 50%, 75%, then 100% for everyone.
    assert!(matches!(
        r[3],
        ExchangeReceipt::Evidence(EvidenceOutcome::Slashed {
            rate_ppb: 1_000_000_000,
            ..
        })
    ));
    for i in 0..4 {
        assert_eq!(exec.state().bonded(&net.id(i)), 0);
    }
    assert_eq!(exec.state().burnt(STAKE), 4 * BOND);
    assert_eq!(
        chain.up_to(&mut exec, 1_000),
        Err(ExecutionError::NoValidators { epoch: 0 })
    );
}

#[test]
fn before_version_5_evidence_is_malformed_and_genesis_refuses_bonds() {
    let v5 = network(&[1, 1, 1, 1]);
    let entries = v5.genesis().config().validators.clone();
    let evidence = double_vote(&v5, 0, 0, 5, entries);
    let v4 = TestNetwork::with_version(
        &[1, 1, 1, 1],
        Timing::DEFAULT,
        ProtocolLimits::DEFAULT,
        Application::Exchange(ExchangeGenesis::devnet([], 0, None)),
        Some(4),
    );
    let mut exec = ExchangeExecutor::new(
        Blake3Hasher,
        Ed25519Verifier,
        WalletChecks,
        *v4.context(),
        ProtocolLimits::DEFAULT,
        &exchange_of(&v4),
    )
    .unwrap()
    .with_system(SystemState::genesis(
        &Blake3Hasher,
        1_000,
        v4.genesis().config().validators.clone(),
    ));
    let mut chain = Chain::new(TestNetwork::with_version(
        &[1, 1, 1, 1],
        Timing::DEFAULT,
        ProtocolLimits::DEFAULT,
        Application::Exchange(ExchangeGenesis::devnet([], 0, None)),
        Some(4),
    ));
    let block = chain.block(vec![evidence]);
    assert_eq!(
        receipts(&exec.apply_committed(&block).unwrap()),
        [ExchangeReceipt::Malformed]
    );
    // A version 4 genesis with bonds, and version 5 without, are refused.
    let mut config = v5.genesis().config().clone();
    config.protocol_version = 4;
    assert!(config.validate().is_err());
    let mut config = v5.genesis().config().clone();
    if let Application::Exchange(e) = &mut config.application {
        e.bonding = None;
    }
    assert!(config.validate().is_err());
}
