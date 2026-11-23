//! E6.4: the safety journal across epochs (D-167). Each epoch starts fresh at
//! its root; earlier epochs' records only order the journal, a later epoch's
//! record or an earlier halt stops recovery, and records written before
//! epochs decode as epoch 0.

mod common;

use common::{Node, decoded, r};
use sagittarius_crypto::Ed25519Verifier;
use sagittarius_safety::{
    Authorization, CompletionError, HaltEvidence, RECORD_VERSION, RecoveryError, SafetyConfig,
    SafetyRecord, SafetyRules,
};
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    CertVerifier, EpochNumber, JournalSequence, ParentCertificate, ValidatedBlock, VerifiedParent,
};

const E1: EpochNumber = EpochNumber::new(1);

struct Epochs {
    net: TestNetwork,
    chain: Vec<ValidatedBlock>,
}

impl Epochs {
    fn new() -> Self {
        let net = TestNetwork::v2(&[1, 1, 1, 1]);
        let chain = net.epoch_chain(1_002);
        Self { net, chain }
    }

    fn certs(&self) -> CertVerifier<Ed25519Verifier> {
        self.net
            .validator_in(E1, self.chain[999].id())
            .certs()
            .clone()
    }

    fn config(&self) -> SafetyConfig {
        SafetyConfig::new(*self.net.context(), &self.net.set_in(E1), self.net.id(0)).unwrap()
    }

    fn recover(
        &self,
        records: &[(JournalSequence, SafetyRecord)],
    ) -> Result<sagittarius_safety::Recovered, RecoveryError> {
        SafetyRules::recover(self.config(), &self.certs(), records)
    }
}

#[test]
fn each_epoch_starts_fresh_at_its_root_after_the_last_sequence() {
    let epochs = Epochs::new();
    let chain = &epochs.chain;
    let mut node = Node::new(&epochs.net, 0);
    for block in &chain[..3] {
        node.vote(block).unwrap();
    }
    node.timeout(4).unwrap();
    let epoch_0 = decoded(&node.journal);
    assert!(epoch_0.iter().all(|(_, r)| r.epoch == EpochNumber::ZERO));

    // Epoch 1 recovers nothing from epoch 0's records but their order: no
    // vote, the root as its lock, nothing to resume.
    let recovered = epochs.recover(&epoch_0).unwrap();
    assert!(recovered.resume.is_none());
    let mut rules = recovered.rules;
    assert_eq!(rules.durable().last_voted_view(), r(0));
    assert_eq!(rules.durable().last_proposed_view(), r(0));
    assert_eq!(
        *rules.durable().locked_qc(),
        VerifiedParent::EpochStart {
            root: chain[999].id(),
            epoch: E1
        }
    );
    // Epoch 1's first block, at round 1 on the root, gets a vote.
    let intent = rules.authorize_vote(&chain[1_000], r(1)).unwrap();
    let Authorization::Vote(statement) = *intent.authorization() else {
        panic!("a vote");
    };
    assert_eq!(statement.epoch, E1);
    assert_eq!(intent.record().epoch, E1);
    // Its record must come after every record of epoch 0.
    let last = epoch_0.last().unwrap().0;
    let mut stale = rules.clone();
    assert!(matches!(
        stale.persisted(intent.id(), last),
        Err(CompletionError::SequenceNotIncreasing { .. })
    ));
    let next = last.checked_next().unwrap();
    let durable = rules.persisted(intent.id(), next).unwrap().unwrap();
    assert_eq!(durable.sequence(), next);

    // With that record, epoch 1 resumes its vote.
    let mut journal = epoch_0.clone();
    journal.push((next, intent.record().clone()));
    let recovered = epochs.recover(&journal).unwrap();
    assert_eq!(recovered.rules.durable().last_voted_view(), r(1));
    assert_eq!(
        recovered.resume.map(|d| *d.authorization()),
        Some(Authorization::Vote(statement))
    );

    // Epoch 0's rules refuse a journal that is already in epoch 1.
    let certs = epochs.net.cert_verifier();
    let config = common::config(&epochs.net, 0);
    assert_eq!(
        SafetyRules::recover(config, &certs, &journal).err(),
        Some(RecoveryError::FutureEpoch(next))
    );
    // Sequences are checked across epochs.
    let mut reordered = journal.clone();
    reordered.last_mut().unwrap().0 = last;
    assert!(matches!(
        epochs.recover(&reordered),
        Err(RecoveryError::SequenceNotIncreasing { .. })
    ));
    // An epoch 1 record relabelled as epoch 0's does not verify there: its
    // lock is epoch 1's root (and its vote names epoch 1).
    let mut relabelled = journal;
    relabelled.last_mut().unwrap().1.epoch = EpochNumber::ZERO;
    assert_eq!(
        SafetyRules::recover(common::config(&epochs.net, 0), &certs, &relabelled).err(),
        Some(RecoveryError::Certificate(
            next,
            sagittarius_types::CertError::GenesisMismatch
        ))
    );
}

#[test]
fn a_halt_carries_over_into_later_epochs() {
    let epochs = Epochs::new();
    let chain = &epochs.chain;
    let mut node = Node::new(&epochs.net, 0);
    node.vote(&chain[0]).unwrap();
    let evidence =
        HaltEvidence::conflicting_commit(chain[0].height(), chain[0].id(), chain[1].id()).unwrap();
    let intent = node.rules.halt(evidence).unwrap();
    node.persist(&intent).unwrap();
    let journal = decoded(&node.journal);
    assert!(journal.last().unwrap().1.halt.is_some());
    assert_eq!(
        epochs.recover(&journal).err(),
        Some(RecoveryError::HaltedInEarlierEpoch(EpochNumber::ZERO))
    );
    // In its own epoch the halt is recovered as before.
    let recovered = SafetyRules::recover(
        common::config(&epochs.net, 0),
        &epochs.net.cert_verifier(),
        &journal,
    )
    .unwrap();
    assert!(recovered.rules.is_halted());
}

#[test]
fn records_written_before_epochs_are_epoch_0() {
    let record = SafetyRecord {
        epoch: EpochNumber::ZERO,
        last_voted_view: r(2),
        last_proposed_view: r(1),
        locked_qc: ParentCertificate::Genesis,
        halt: None,
        authorization: Authorization::Nothing,
    };
    let bytes = record.to_bytes();
    assert_eq!(bytes[0], RECORD_VERSION);
    assert_eq!(bytes[1..9], 0u64.to_be_bytes());
    // Format 0: no epoch after the version byte.
    let mut v0 = vec![0];
    v0.extend_from_slice(&bytes[9..]);
    assert_eq!(SafetyRecord::from_bytes(&v0), Ok(record.clone()));
    // Format 1 with another epoch keeps it.
    let later = SafetyRecord {
        epoch: EpochNumber::new(5),
        ..record
    };
    assert_eq!(SafetyRecord::from_bytes(&later.to_bytes()), Ok(later));
}
