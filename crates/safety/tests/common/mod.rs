//! A validator's safety path with a crashable journal, a real signer, and a
//! ledger of every signature ever produced, across crashes.

#![allow(dead_code, unreachable_pub)]

use sagittarius_crypto::Ed25519Verifier;
use sagittarius_safety::{
    Authorization, CompletionError, DurableIntent, Refusal, SafetyConfig, SafetyIntent,
    SafetyRecord, SafetyRules, Signed,
};
use sagittarius_testkit::TestNetwork;
use sagittarius_testkit::mocks::{JournalFault, MemoryJournal};
use sagittarius_types::{
    CertVerifier, ParentCertificate, ParentRef, Payload, Round, SafetyJournal, SignatureBytes,
    ValidatedBlock,
};

pub fn r(view: u64) -> Round {
    Round::new(view)
}

/// Block fixtures over one network.
pub struct Blocks<'a> {
    pub net: &'a TestNetwork,
    /// Happy-path chain: `chain[i]` is at round `i + 1`.
    pub chain: Vec<ValidatedBlock>,
}

impl<'a> Blocks<'a> {
    pub fn new(net: &'a TestNetwork, len: u64) -> Self {
        Self {
            net,
            chain: net.chain(len),
        }
    }

    /// The chain block at `round`.
    pub fn at(&self, round: u64) -> &ValidatedBlock {
        &self.chain[usize::try_from(round - 1).unwrap()]
    }

    /// A block at `round` whose parent is the chain block at `parent_round`
    /// (0 for genesis), justified by a full QC for that parent. `tag` makes
    /// sibling blocks distinct.
    pub fn child(&self, parent_round: u64, round: u64, tag: u8) -> ValidatedBlock {
        let (parent, justify) = if parent_round == 0 {
            (self.net.genesis_parent(), ParentCertificate::Genesis)
        } else {
            let p = self.at(parent_round);
            (
                p.as_parent(),
                ParentCertificate::Quorum(self.net.full_qc(p.round(), p.id())),
            )
        };
        self.child_of(&parent, justify, round, tag)
    }

    pub fn child_of(
        &self,
        parent: &ParentRef,
        justify: ParentCertificate,
        round: u64,
        tag: u8,
    ) -> ValidatedBlock {
        let block = self
            .net
            .block(parent, justify, r(round), Payload::new(vec![vec![tag]]));
        self.net
            .block_validator()
            .validate_block(block, parent)
            .expect("fixture block is valid")
    }
}

/// Where a run can be cut off by a crash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    /// Authorized; the record never reached the journal.
    BeforePersist,
    /// The append failed and the record is not durable.
    WriteLost,
    /// The record is durable but the append reported failure.
    WrittenNotAcknowledged,
    /// Durable and acknowledged; the signer was not asked yet.
    AcknowledgedNotSigned,
    /// Signed; the signature never came back to the safety rules.
    SignedNotDelivered,
    /// Released by the safety rules; never sent.
    ReleasedNotSent,
    /// Sent.
    Sent,
}

pub const BOUNDARIES: [Boundary; 7] = [
    Boundary::BeforePersist,
    Boundary::WriteLost,
    Boundary::WrittenNotAcknowledged,
    Boundary::AcknowledgedNotSigned,
    Boundary::SignedNotDelivered,
    Boundary::ReleasedNotSent,
    Boundary::Sent,
];

pub struct Node<'a> {
    pub net: &'a TestNetwork,
    pub me: usize,
    pub certs: CertVerifier<'a, Ed25519Verifier>,
    pub rules: SafetyRules,
    /// Records are stored encoded, as a disk would hold them.
    pub journal: MemoryJournal<Vec<u8>>,
    /// Every statement the signer ever signed, in order, across crashes.
    pub signed_ever: Vec<(Authorization, SignatureBytes)>,
    /// Released and sent.
    pub sent: Vec<Signed>,
    pub crashes: usize,
}

impl<'a> Node<'a> {
    pub fn new(net: &'a TestNetwork, me: usize) -> Self {
        let certs = net.cert_verifier();
        let journal = MemoryJournal::new();
        let rules = recover(net, me, &certs, &journal).rules;
        Self {
            net,
            me,
            certs,
            rules,
            journal,
            signed_ever: Vec::new(),
            sent: Vec::new(),
            crashes: 0,
        }
    }

    pub fn config(&self) -> SafetyConfig {
        config(self.net, self.me)
    }

    /// Appends the intent's record and reports the outcome to the rules,
    /// with an optional injected fault.
    pub fn persist_with(
        &mut self,
        intent: &SafetyIntent,
        fault: JournalFault,
    ) -> Result<Option<DurableIntent>, CompletionError> {
        self.journal.inject(fault);
        match self.journal.append(intent.record().to_bytes()) {
            Ok(sequence) => self.rules.persisted(intent.id(), sequence),
            Err(_) => self.rules.persist_failed(intent.id()).map(|()| None),
        }
    }

    pub fn persist(
        &mut self,
        intent: &SafetyIntent,
    ) -> Result<Option<DurableIntent>, CompletionError> {
        self.persist_with(intent, JournalFault::None)
    }

    /// Signs with the node's key, recording the signature in the ledger. Checks
    /// that the statement is authorized by a durable journal record.
    pub fn sign(&mut self, durable: &DurableIntent) -> SignatureBytes {
        let authorized = self.journal.recover().unwrap().iter().any(|(_, bytes)| {
            SafetyRecord::from_bytes(bytes).unwrap().authorization == *durable.authorization()
        });
        assert!(
            authorized,
            "signing {} without a durable record",
            durable.authorization()
        );
        let signature = durable.sign_with(self.net.signer(self.me));
        self.signed_ever.push((*durable.authorization(), signature));
        signature
    }

    pub fn deliver(
        &mut self,
        id: sagittarius_types::IntentId,
        signature: SignatureBytes,
    ) -> Result<Signed, CompletionError> {
        self.rules.signed(id, signature, &Ed25519Verifier)
    }

    /// Runs the whole path for an authorized intent and sends the result.
    pub fn complete(&mut self, intent: &SafetyIntent) -> Signed {
        let durable = self.persist(intent).unwrap().expect("signable intent");
        let signature = self.sign(&durable);
        let signed = self.deliver(durable.id(), signature).unwrap();
        self.sent.push(signed.clone());
        signed
    }

    pub fn vote(&mut self, block: &ValidatedBlock) -> Result<Signed, Refusal> {
        let intent = self.rules.authorize_vote(block, block.round())?;
        Ok(self.complete(&intent))
    }

    pub fn timeout(&mut self, view: u64) -> Result<Signed, Refusal> {
        let intent = self.rules.authorize_timeout(r(view))?;
        Ok(self.complete(&intent))
    }

    /// Drives an intent to `boundary` and stops there. Returns the signature
    /// if one was produced.
    pub fn run_to(&mut self, intent: &SafetyIntent, boundary: Boundary) -> Option<SignatureBytes> {
        let fault = match boundary {
            Boundary::BeforePersist => return None,
            Boundary::WriteLost => JournalFault::BeforeWrite,
            Boundary::WrittenNotAcknowledged => JournalFault::AfterWrite,
            _ => JournalFault::None,
        };
        let durable = self.persist_with(intent, fault).unwrap();
        let durable = durable?;
        if boundary == Boundary::AcknowledgedNotSigned {
            return None;
        }
        let signature = self.sign(&durable);
        if boundary == Boundary::SignedNotDelivered {
            return Some(signature);
        }
        let signed = self.deliver(durable.id(), signature).unwrap();
        if boundary == Boundary::Sent {
            self.sent.push(signed);
        }
        Some(signature)
    }

    /// Crash and restart: in-memory state and in-flight work are lost; the
    /// journal keeps its durable records. Returns the resumable intent.
    pub fn crash(&mut self) -> Option<DurableIntent> {
        self.journal = self.journal.restart();
        let recovered = recover(self.net, self.me, &self.certs, &self.journal);
        self.rules = recovered.rules;
        self.crashes += 1;
        recovered.resume
    }

    /// Panics if the ledger holds two votes in one view for different blocks,
    /// or two proposals in one round for different blocks.
    pub fn assert_no_conflicting_signatures(&self) {
        assert_no_conflicts(&self.signed_ever);
    }
}

pub fn config(net: &TestNetwork, me: usize) -> SafetyConfig {
    SafetyConfig::new(*net.context(), net.set(), net.id(me)).unwrap()
}

pub fn decoded(
    journal: &MemoryJournal<Vec<u8>>,
) -> Vec<(sagittarius_types::JournalSequence, SafetyRecord)> {
    journal
        .recover()
        .unwrap()
        .into_iter()
        .map(|(s, bytes)| (s, SafetyRecord::from_bytes(&bytes).unwrap()))
        .collect()
}

pub fn recover(
    net: &TestNetwork,
    me: usize,
    certs: &CertVerifier<'_, Ed25519Verifier>,
    journal: &MemoryJournal<Vec<u8>>,
) -> sagittarius_safety::Recovered {
    SafetyRules::recover(config(net, me), certs, &decoded(journal)).expect("journal recovers")
}

pub fn assert_no_conflicts(ledger: &[(Authorization, SignatureBytes)]) {
    for (i, (a, _)) in ledger.iter().enumerate() {
        for (b, _) in &ledger[i + 1..] {
            match (a, b) {
                (Authorization::Vote(x), Authorization::Vote(y)) => assert!(
                    x.epoch != y.epoch || x.view != y.view || x.block_id == y.block_id,
                    "conflicting votes in view {}",
                    x.view
                ),
                (Authorization::Proposal(x), Authorization::Proposal(y)) => assert!(
                    x.epoch != y.epoch || x.round != y.round || x.block_id == y.block_id,
                    "conflicting proposals in round {}",
                    x.round
                ),
                _ => {}
            }
        }
    }
}
