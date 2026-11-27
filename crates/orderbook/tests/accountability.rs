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
use sagittarius_orderbook::wallet::{Proof, SolanaFormat};
use sagittarius_orderbook::{
    Action, ActionResult, BOND_TYPE, Body, Reason, RegistrationOutcome, UNBOND_TYPE, Wallet,
    WalletAction, WalletOp, WalletOutcome,
};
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
use sagittarius_types::{
    DecodeLimits, ENTRY_REGISTRATION, Registration, Transaction, decode_exact,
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
/// Validator key `seed`'s ID.
fn validator_of(seed: u8) -> sagittarius_types::ValidatorId {
    sagittarius_types::ValidatorIdScheme::validator_id(
        &sagittarius_types::HashedIds(&Blake3Hasher),
        &sagittarius_testkit::signer(seed).public_key(),
    )
}

/// The operator key of validator key `seed` (genesis validators 1 to n,
/// and keys outside the set that register later).
fn operator_key(seed: u8) -> sagittarius_crypto::Ed25519Signer {
    sagittarius_testkit::signer(40 + seed)
}

fn operator_of(seed: u8) -> AccountId {
    sagittarius_types::account_id(&Blake3Hasher, &operator_key(seed).public_key())
}

/// Every operator holds this much of the bond asset, available, at genesis:
/// those of validators 1 to 6.
const OPERATOR_FUNDS: u64 = 5_000;

/// A version 5 network of `powers`, each genesis validator `seed`
/// registered to [`operator_of`]`(seed)` and bonded [`BOND`].
fn network(powers: &[u64]) -> TestNetwork {
    let mut stakes: Vec<_> = (1..=powers.len())
        .map(|seed| {
            let seed = u8::try_from(seed).unwrap();
            (validator_of(seed), operator_of(seed))
        })
        .collect();
    stakes.sort();
    let mut exchange = ExchangeGenesis::devnet([], 0, None);
    let mut funded: Vec<AccountId> = (1..=6).map(operator_of).collect();
    funded.push(sol_wallet().account(&Blake3Hasher));
    funded.sort();
    exchange.balances = funded
        .into_iter()
        .map(|account| sagittarius_orderbook::GenesisBalance {
            account,
            asset: STAKE,
            amount: OPERATOR_FUNDS,
        })
        .collect();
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
        validators: stakes
            .iter()
            .map(|&(validator, operator)| GenesisStake {
                validator,
                operator,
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
    // both count, 1/10 + 2/9 tripled (2/9 rounded up, D-224), and A, still
    // frozen, is raised too.
    chain.time = end0 + WINDOW - 10;
    let r = chain.run(&mut exec, vec![double_vote(&net, two, 1, 3, kept.clone())]);
    let rate = 3 * (100_000_000 + 222_222_223);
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

/// E9.5's scenario (D-219, D-223): a third of the power equivocating in one
/// window loses everything, the rest lose nothing, and the chain goes on
/// without them from the boundary.
#[test]
fn a_third_of_the_power_caught_together_loses_everything() {
    let net = network(&[1; 6]);
    let entries = net.genesis().config().validators.clone();
    let mut exec = executor(&net);
    let mut chain = Chain::new(network(&[1; 6]));
    let supply = exec.state().supply_of(STAKE);
    // E9.2's `rule.third` (D-224): rate ‖ slash, then cap ‖ both slashes.
    let v = &vectors()["rule.third"];
    let u32_at = |i: usize| u32::from_be_bytes(v[i..i + 4].try_into().unwrap());
    let u64_at = |i: usize| u64::from_be_bytes(v[i..i + 8].try_into().unwrap());
    // One sixth, its share rounded up: 3 × 166,666,667 ppb.
    let r = chain.run(&mut exec, vec![double_vote(&net, 0, 0, 4, entries.clone())]);
    assert_eq!(
        r,
        [ExchangeReceipt::Evidence(EvidenceOutcome::Slashed {
            amount: BOND / 2,
            rate_ppb: 500_000_001
        })]
    );
    assert_eq!((u32_at(0), u64_at(4)), (500_000_001, BOND / 2));
    // Then a third: 100%, the first raised to it. Rounded down, it would
    // stop at 999,999,999 ppb.
    let r = chain.run(&mut exec, vec![double_claim(&net, 1, 10)]);
    assert_eq!(
        r,
        [ExchangeReceipt::Evidence(EvidenceOutcome::Slashed {
            amount: BOND,
            rate_ppb: 1_000_000_000
        })]
    );
    assert_eq!(
        (u32_at(12), u64_at(16), u64_at(24)),
        (1_000_000_000, BOND / 2, BOND)
    );
    for i in 0..6 {
        let expected = if i < 2 { 0 } else { BOND };
        assert_eq!(exec.state().bonded(&net.id(i)), expected, "validator {i}");
    }
    assert_eq!(exec.state().caught(&net.id(0)).unwrap().slashed, BOND);
    assert_eq!(exec.state().burnt(STAKE), 2 * BOND);
    assert_eq!(exec.state().supply_of(STAKE), supply - 2 * BOND);
    // The other two thirds take over at the boundary, and the chain goes on.
    chain.up_to(&mut exec, 1_000).unwrap();
    let kept: Vec<_> = entries
        .iter()
        .copied()
        .filter(|e| e.id != net.id(0) && e.id != net.id(1))
        .collect();
    assert_eq!(kept.len(), 4);
    assert_eq!(exec.system().unwrap().next_validators(), kept.as_slice());
    chain.run(&mut exec, vec![]);
    assert_eq!(exec.system().unwrap().current(), kept.as_slice());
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

// ---- E9.4 (D-220, D-222): registration, Bond, Unbond, release ----

fn sol_key() -> ed25519_dalek::SigningKey {
    ed25519_dalek::SigningKey::from_bytes(&[0x31; 32])
}

fn sol_wallet() -> Wallet {
    Wallet::Solana(sagittarius_types::PublicKeyBytes::new(
        sol_key().verifying_key().to_bytes(),
    ))
}

/// A transaction of `actions` by `key` at `nonce`, as a payload entry.
fn tx(
    net: &TestNetwork,
    key: &sagittarius_crypto::Ed25519Signer,
    nonce: u64,
    actions: Vec<Action>,
) -> Vec<u8> {
    let body = Body::new(actions).to_canonical_bytes();
    let tx = Transaction::sign(key, net.context(), nonce, body);
    Transaction::to_entry(&tx.to_canonical_bytes(), net.context())
}

/// The Solana test wallet's action `op` at `nonce`, signed over the raw text.
fn sol_action(net: &TestNetwork, nonce: u64, op: WalletOp) -> Vec<u8> {
    use ed25519_dalek::Signer as _;
    let mut action = WalletAction {
        wallet: sol_wallet(),
        nonce,
        op,
        proof: Proof::Solana {
            format: SolanaFormat::RawText,
            signature: sagittarius_types::SignatureBytes::new([0; 64]),
        },
    };
    let signature = sol_key().sign(&action.solana_message(net.context(), SolanaFormat::RawText));
    action.proof = Proof::Solana {
        format: SolanaFormat::RawText,
        signature: sagittarius_types::SignatureBytes::new(signature.to_bytes()),
    };
    let mut entry = vec![sagittarius_types::ENTRY_WALLET_ACTION];
    action.encode(&mut entry);
    entry
}

fn applied(r: &ExchangeReceipt) -> Vec<ActionResult> {
    match r {
        ExchangeReceipt::Applied(results) => results.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
#[allow(clippy::too_many_lines)] // one pass over the vector file
fn rust_matches_the_stake_vectors() {
    let v = vectors();
    let genesis = GenesisConfig::from_bytes(&v["genesis_config"])
        .unwrap()
        .validate()
        .unwrap();
    let context = *genesis.context();
    let ids = sagittarius_types::HashedIds(&Blake3Hasher);
    // Registrations: the statement, its digest and ID, the signature.
    let entry = &v["registration.entry"];
    assert_eq!(entry[0], ENTRY_REGISTRATION);
    let r: Registration = decode_exact(&entry[1..], DecodeLimits::new(0, 0)).unwrap();
    assert_eq!(&r.entry(), entry);
    assert_eq!(r.statement(context), v["registration.statement"]);
    assert_eq!(
        Blake3Hasher
            .digest(Domain::OperatorRegistration, &r.statement(context))
            .as_bytes(),
        v["registration.digest"].as_slice()
    );
    assert_eq!(
        r.id(&Blake3Hasher, context).as_bytes(),
        v["registration.id"].as_slice()
    );
    assert_eq!(
        r.validator(&ids).as_bytes(),
        v["registration.validator"].as_slice()
    );
    assert!(r.verify(context, &Ed25519Verifier));
    assert_eq!(
        Registration::sign(&sagittarius_testkit::signer(5), context, r.operator),
        r,
        "seed 5 signs the same bytes"
    );
    let wallet_reg: Registration = decode_exact(
        &v["registration.wallet.entry"][1..],
        DecodeLimits::new(0, 0),
    )
    .unwrap();
    assert!(wallet_reg.verify(context, &Ed25519Verifier));
    let forged: Registration = decode_exact(
        &v["refused.registration.operator"][1..],
        DecodeLimits::new(0, 0),
    )
    .unwrap();
    assert!(!forged.verify(context, &Ed25519Verifier));
    // Bond and Unbond actions, in transactions.
    let validator = r.validator(&ids);
    let bond = Action::Bond {
        validator,
        amount: 700,
    };
    let unbond = Action::Unbond {
        validator,
        amount: 200,
    };
    assert_eq!(bond.to_canonical_bytes(), v["action.bond"]);
    assert_eq!(unbond.to_canonical_bytes(), v["action.unbond"]);
    assert_eq!(
        decode_exact::<Action>(&v["action.unbond"], DecodeLimits::new(0, 0)).unwrap(),
        unbond
    );
    let operator = sagittarius_testkit::signer(15);
    for (name, nonce, action) in [("bond.tx_entry", 0, bond), ("unbond.tx_entry", 1, unbond)] {
        let body = Body::new(vec![action]).to_canonical_bytes();
        let tx = Transaction::sign(&operator, &context, nonce, body);
        assert_eq!(
            Transaction::to_entry(&tx.to_canonical_bytes(), &context),
            v[name],
            "{name}"
        );
    }
    // Wallet bonds: EIP-712 types and digests, the Solana texts, and every
    // signature; a changed amount is refused.
    assert_eq!(BOND_TYPE, v["eip712.bond_type"].as_slice());
    assert_eq!(UNBOND_TYPE, v["eip712.unbond_type"].as_slice());
    let wallet_action = |name: &str| WalletAction::from_entry(&v[name][1..], 65_536).unwrap();
    for (name, digest, op) in [
        (
            "eth.bond.entry",
            "eth.bond.digest",
            WalletOp::Bond {
                validator,
                amount: 700,
            },
        ),
        (
            "eth.unbond.entry",
            "eth.unbond.digest",
            WalletOp::Unbond {
                validator,
                amount: 200,
            },
        ),
    ] {
        let a = wallet_action(name);
        assert_eq!(a.op, op, "{name}");
        assert_eq!(
            a.eip712_digest(&context, &WalletChecks).as_slice(),
            v[digest].as_slice()
        );
        assert!(a.verify(&context, &WalletChecks).is_ok(), "{name}");
        let mut again = vec![sagittarius_types::ENTRY_WALLET_ACTION];
        a.encode(&mut again);
        assert_eq!(again, v[name]);
    }
    for kind in ["bond", "unbond"] {
        for format in ["ocms", "raw"] {
            let name = format!("sol.{kind}.{format}.entry");
            let a = wallet_action(&name);
            assert_eq!(
                a.solana_text(&context).as_bytes(),
                v[format!("sol.{kind}.text").as_str()].as_slice()
            );
            assert!(a.verify(&context, &WalletChecks).is_ok(), "{name}");
        }
    }
    for name in [
        "refused.wallet.bond_amount",
        "refused.wallet.eth_bond_amount",
    ] {
        assert!(
            wallet_action(name).verify(&context, &WalletChecks).is_err(),
            "{name}"
        );
    }
    // Receipts and results.
    assert_eq!(
        ExchangeReceipt::Registration(RegistrationOutcome::Registered).to_canonical_bytes(),
        v["receipt.registered"]
    );
    assert_eq!(
        ActionResult::Rejected(Reason::NotOperator).to_canonical_bytes(),
        v["result.not_operator"]
    );
    assert_eq!(
        ExchangeReceipt::Wallet(WalletOutcome::Bonded).to_canonical_bytes(),
        v["wallet_outcome.bonded"]
    );
    for code in 0..=10 {
        let outcome = WalletOutcome::from_code(code).unwrap();
        assert_eq!(outcome.code(), code);
    }
    assert!(WalletOutcome::from_code(11).is_none());
    for code in 0..=2 {
        assert_eq!(RegistrationOutcome::from_code(code).unwrap().code(), code);
    }
    assert!(ExchangeReceipt::from_bytes(&[8, 3]).is_err());
}

#[test]
#[allow(clippy::too_many_lines)] // one validator's life, step by step
fn a_validator_registers_bonds_unbonds_and_is_paid_back_once_out_of_the_set() {
    let net = network(&[1, 1, 1, 1]);
    let mut exec = executor(&net);
    let mut chain = Chain::new(network(&[1, 1, 1, 1]));
    let ctx = *net.context();
    // Key 5, outside the set, names operator 5's account.
    let new = validator_of(5);
    let op = operator_key(5);
    let registration = Registration::sign(&sagittarius_testkit::signer(5), ctx, operator_of(5));
    let mut forged = registration;
    forged.operator = operator_of(6);
    // A key that may not be a validator's (D-142): the identity point.
    let mut identity = [0u8; 32];
    identity[0] = 1;
    let weak = Registration {
        key: sagittarius_types::PublicKeyBytes::new(identity),
        operator: operator_of(6),
        signature: sagittarius_types::SignatureBytes::new([0; 64]),
    };
    let r = chain.run(
        &mut exec,
        vec![
            registration.entry(),
            registration.entry(),
            forged.entry(),
            weak.entry(),
        ],
    );
    assert_eq!(
        r,
        [
            ExchangeReceipt::Registration(RegistrationOutcome::Registered),
            ExchangeReceipt::Registration(RegistrationOutcome::AlreadyRegistered),
            ExchangeReceipt::BadSignature,
            ExchangeReceipt::Malformed,
        ]
    );
    assert_eq!(exec.state().operator(&new), Some(operator_of(5)));
    // Bond: another operator, nothing, too much, then 2,000.
    let bond = |amount| Action::Bond {
        validator: new,
        amount,
    };
    let r = chain.run(
        &mut exec,
        vec![
            tx(&net, &operator_key(6), 0, vec![bond(10)]),
            tx(
                &net,
                &op,
                0,
                vec![bond(0), bond(OPERATOR_FUNDS + 1), bond(2_000)],
            ),
        ],
    );
    assert_eq!(
        applied(&r[0]),
        [ActionResult::Rejected(Reason::NotOperator)]
    );
    assert_eq!(
        applied(&r[1]),
        [
            ActionResult::Rejected(Reason::ZeroAmount),
            ActionResult::Rejected(Reason::InsufficientBalance),
            ActionResult::Done
        ]
    );
    let state = exec.state();
    assert_eq!(state.bonded(&new), 2_000);
    assert_eq!(
        state.balance(&operator_of(5), STAKE).available,
        OPERATOR_FUNDS - 2_000
    );
    // Unbond: too much, nothing, then 500 twice in one block (added up).
    let unbond = |amount| Action::Unbond {
        validator: new,
        amount,
    };
    let r = chain.run(
        &mut exec,
        vec![
            tx(&net, &op, 1, vec![unbond(2_001), unbond(0), unbond(500)]),
            tx(&net, &operator_key(6), 1, vec![unbond(1)]),
            tx(&net, &op, 2, vec![unbond(500)]),
        ],
    );
    assert_eq!(
        applied(&r[0]),
        [
            ActionResult::Rejected(Reason::InsufficientBond),
            ActionResult::Rejected(Reason::ZeroAmount),
            ActionResult::Done
        ]
    );
    assert_eq!(
        applied(&r[1]),
        [ActionResult::Rejected(Reason::NotOperator)]
    );
    let asked = chain.time;
    assert_eq!(exec.state().unbonding_of(&new), [(asked, 1_000)]);
    assert_eq!(exec.state().bonded(&new), 1_000);
    // Key 5 never served: its funds return U after they were asked, not a
    // block sooner.
    let due = asked + WINDOW + 1_000;
    assert_eq!(exec.state().release_time(&new, asked), due);
    chain.time = due - 20;
    chain.run(&mut exec, vec![]);
    assert_eq!(exec.state().unbonding_of(&new).len(), 1, "a block early");
    chain.run(&mut exec, vec![]);
    assert!(exec.state().unbonding_of(&new).is_empty());
    assert_eq!(
        exec.state().balance(&operator_of(5), STAKE).available,
        OPERATOR_FUNDS - 1_000
    );
    // The whole bond, exactly, may be unbonded.
    let r = chain.run(&mut exec, vec![tx(&net, &op, 3, vec![unbond(1_000)])]);
    assert_eq!(applied(&r[0]), [ActionResult::Done]);
    assert_eq!(exec.state().bonded(&new), 0);
    // Snapshots carry registrations, bonds and unbonding funds.
    let snapshot = exec.snapshot().unwrap();
    let mut restored = executor(&net);
    restored.restore(&snapshot).unwrap();
    assert_eq!(restored.state(), exec.state());
}

#[test]
fn a_member_that_unbonds_below_the_minimum_leaves_and_is_paid_after_its_epoch() {
    let net = network(&[1, 1, 1, 1]);
    let entries = net.genesis().config().validators.clone();
    let mut exec = executor(&net);
    let mut chain = Chain::new(network(&[1, 1, 1, 1]));
    let (seed, member) = (1, validator_of(1));
    let r = chain.run(
        &mut exec,
        vec![tx(
            &net,
            &operator_key(seed),
            0,
            vec![Action::Unbond {
                validator: member,
                amount: BOND - 999,
            }],
        )],
    );
    assert_eq!(applied(&r[0]), [ActionResult::Done]);
    let asked = chain.time;
    // A member's funds wait however long it stays.
    chain.time += 10 * WINDOW;
    chain.run(&mut exec, vec![]);
    assert_eq!(
        exec.state().unbonding_of(&member).len(),
        1,
        "still a member"
    );
    // 999 is below the minimum: it leaves at the boundary.
    chain.up_to(&mut exec, 1_000).unwrap();
    let end0 = chain.time;
    let kept: Vec<_> = entries.iter().copied().filter(|e| e.id != member).collect();
    assert_eq!(exec.system().unwrap().next_validators(), kept.as_slice());
    assert_eq!(exec.state().served_until(&member), end0);
    // Out of the set from epoch 1: paid U after the end of its last epoch.
    assert_eq!(
        exec.state().release_time(&member, asked),
        end0 + WINDOW + 1_000
    );
    chain.time = end0 + WINDOW + 1_000 - 20;
    chain.run(&mut exec, vec![]);
    assert_eq!(exec.state().unbonding_of(&member).len(), 1, "a block early");
    chain.run(&mut exec, vec![]);
    assert!(exec.state().unbonding_of(&member).is_empty());
    assert_eq!(
        exec.state().balance(&operator_of(seed), STAKE).available,
        OPERATOR_FUNDS + BOND - 999
    );
    assert_eq!(exec.system().unwrap().current(), kept.as_slice());
}

#[test]
fn slashing_takes_the_bond_then_unbonding_funds_oldest_first_and_they_stay_frozen() {
    let net = network(&[1, 1, 1, 1]);
    let entries = net.genesis().config().validators.clone();
    let mut exec = executor(&net);
    let mut chain = Chain::new(network(&[1, 1, 1, 1]));
    let (seed, v) = (1, validator_of(1));
    let index = (0..net.len()).find(|&i| net.id(i) == v).unwrap();
    let unbond = |nonce, amount| {
        tx(
            &net,
            &operator_key(seed),
            nonce,
            vec![Action::Unbond {
                validator: v,
                amount,
            }],
        )
    };
    chain.run(&mut exec, vec![unbond(0, 3_000)]);
    let t1 = chain.time;
    chain.run(&mut exec, vec![unbond(1, 1_000)]);
    let t2 = chain.time;
    // A quarter of the power: 75% of 10,000 is 7,500: the bond's 6,000,
    // then 1,500 of the oldest unbonding funds (E9.2's `rule.take`, ×10).
    let r = chain.run(&mut exec, vec![double_vote(&net, index, 0, 4, entries)]);
    assert_eq!(
        r,
        [ExchangeReceipt::Evidence(EvidenceOutcome::Slashed {
            amount: 7_500,
            rate_ppb: 750_000_000
        })]
    );
    assert_eq!(exec.state().bonded(&v), 0);
    assert_eq!(exec.state().unbonding_of(&v), [(t1, 1_500), (t2, 1_000)]);
    let take = &vectors()["rule.take"];
    assert_eq!(
        &take[..8],
        0u64.to_be_bytes(),
        "the vector's bond is gone too"
    );
    // Unbonding a caught key's bond is allowed (here there is none left).
    let r = chain.run(&mut exec, vec![unbond(2, 1)]);
    assert_eq!(
        applied(&r[0]),
        [ActionResult::Rejected(Reason::InsufficientBond)]
    );
    // Removed at the boundary; its funds are due U after its epoch's end,
    // but stay frozen until 2W after it.
    chain.up_to(&mut exec, 1_000).unwrap();
    let end0 = chain.time;
    assert_eq!(exec.state().release_time(&v, t1), end0 + WINDOW + 1_000);
    chain.time = end0 + 2 * WINDOW - 20;
    chain.run(&mut exec, vec![]);
    assert_eq!(exec.state().unbonding_of(&v).len(), 2, "frozen");
    chain.run(&mut exec, vec![]);
    assert!(exec.state().unbonding_of(&v).is_empty());
    assert_eq!(
        exec.state().balance(&operator_of(seed), STAKE).available,
        OPERATOR_FUNDS + 2_500
    );
    // A caught key can't be bonded to or registered again.
    let r = chain.run(
        &mut exec,
        vec![
            tx(
                &net,
                &operator_key(seed),
                3,
                vec![Action::Bond {
                    validator: v,
                    amount: 1,
                }],
            ),
            Registration::sign(net.signer(index), *net.context(), operator_of(seed)).entry(),
        ],
    );
    assert_eq!(applied(&r[0]), [ActionResult::Rejected(Reason::KeyRemoved)]);
    assert_eq!(
        r[1],
        ExchangeReceipt::Registration(RegistrationOutcome::Removed)
    );
}

#[test]
fn a_wallet_account_operates_a_validator() {
    let net = network(&[1, 1, 1, 1]);
    let mut exec = executor(&net);
    let mut chain = Chain::new(network(&[1, 1, 1, 1]));
    let ctx = *net.context();
    let account = sol_wallet().account(&Blake3Hasher);
    let new = validator_of(7);
    let bond = |amount| WalletOp::Bond {
        validator: new,
        amount,
    };
    let r = chain.run(
        &mut exec,
        vec![
            sol_action(&net, 0, bond(100)),
            Registration::sign(&sagittarius_testkit::signer(7), ctx, account).entry(),
            sol_action(&net, 1, bond(0)),
            sol_action(&net, 2, bond(OPERATOR_FUNDS + 1)),
            sol_action(&net, 3, bond(3_000)),
            sol_action(
                &net,
                4,
                WalletOp::Unbond {
                    validator: new,
                    amount: 3_001,
                },
            ),
            sol_action(
                &net,
                5,
                WalletOp::Unbond {
                    validator: new,
                    amount: 1_000,
                },
            ),
        ],
    );
    let wallet = |o| ExchangeReceipt::Wallet(o);
    assert_eq!(
        r,
        [
            wallet(WalletOutcome::NotOperator),
            ExchangeReceipt::Registration(RegistrationOutcome::Registered),
            wallet(WalletOutcome::ZeroAmount),
            wallet(WalletOutcome::InsufficientBalance),
            wallet(WalletOutcome::Bonded),
            wallet(WalletOutcome::InsufficientBond),
            wallet(WalletOutcome::Unbonded),
        ]
    );
    let state = exec.state();
    assert_eq!(state.nonce(&account), 6, "every outcome takes its nonce");
    assert_eq!(state.bonded(&new), 2_000);
    assert_eq!(state.unbonding_of(&new), [(chain.time, 1_000)]);
    assert_eq!(
        state.balance(&account, STAKE).available,
        OPERATOR_FUNDS - 3_000
    );
    // An agent may not bond for it (D-220): its scope is places and cancels.
}

#[test]
fn before_version_5_stake_entries_and_actions_do_not_decode() {
    let v4 = TestNetwork::with_version(
        &[1, 1, 1, 1],
        Timing::DEFAULT,
        ProtocolLimits::DEFAULT,
        Application::Exchange(ExchangeGenesis::devnet([operator_of(1)], 1_000, None)),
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
        Application::Exchange(ExchangeGenesis::devnet([operator_of(1)], 1_000, None)),
        Some(4),
    ));
    let validator = validator_of(1);
    let block = chain.block(vec![
        tx(
            &v4,
            &operator_key(1),
            0,
            vec![Action::Bond {
                validator,
                amount: 1,
            }],
        ),
        sol_action(
            &v4,
            0,
            WalletOp::Bond {
                validator,
                amount: 1,
            },
        ),
        Registration::sign(
            &sagittarius_testkit::signer(1),
            *v4.context(),
            operator_of(1),
        )
        .entry(),
    ]);
    assert_eq!(
        receipts(&exec.apply_committed(&block).unwrap()),
        [
            ExchangeReceipt::Malformed,
            ExchangeReceipt::Malformed,
            ExchangeReceipt::Malformed
        ]
    );
    assert_eq!(
        exec.state().nonce(&operator_of(1)),
        1,
        "the nonce still advances"
    );
}
