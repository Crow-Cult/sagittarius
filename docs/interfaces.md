# Interface contracts and Rust sketches

These are illustrative design sketches, not compilable source. Implemented types
live in the workspace crates and take precedence where they differ. Supporting
types and error variants are abbreviated. Implementations
must use private fields and validated constructors as specified in the
[domain model](domain-model.md).

## Language-neutral contracts

| Interface | Operations | Required behavior |
| --- | --- | --- |
| CanonicalCodec | encode(value), decode_bounded(bytes, limits) | Unique versioned encoding; reject noncanonical forms, unknown required versions, and trailing bytes. |
| Hasher | digest(domain, bytes) | Fixed scheme per protocol version; unambiguous length-delimited preimage. |
| Signer | sign(authorized_intent) | External effect; only sign intents acknowledged durable by the safety coordinator. |
| Verifier | verify(key, statement, signature) | Deterministic rejection of malformed keys/signatures and context mismatch. |
| Aggregator | combine_same_statement(votes), verify_proof(statement, signers, proof) | Scheme-dependent capability; never infer signer weights from signature count. Applies to both QCs and TCs. |
| LeaderElection | leader(epoch, round) | Total deterministic function over valid active sets and supported rounds. |
| Consensus | transition(state, input) | Pure state/effect result; no I/O or implicit nondeterminism. |
| SafetyRules | authorize(candidate, state, ancestry), acknowledge(intent_id) | Returns rejection or pending journal intent; exact lock transitions are protocol-gated. |
| CommitRule | evaluate(certified_block_view) | Returns an ordered extension of committed history and proof; paired with the selected safety protocol. |
| Pacemaker | on_evidence(evidence), on_timeout(timer_id) | Logical state transitions and timer requests, not wall-clock reads. |
| Clock / Scheduler | arm(timer_id, duration), cancel(timer_id) | Runtime translates time passage into explicit events; simulation uses virtual time. |
| Mempool | admit(tx), reap(limits, execution_view), remove_committed(ids) | Bounded resources, deduplication, per-sender eligibility, explicit eviction. |
| SafetyJournal | append_atomic(intent), recover() | Durable ordered acknowledgment; no rollback of acknowledged records. In-memory mock models crash boundaries. |
| BlockStore | get(id), insert_validated(block), index_qc(qc), finalize(batch), prune(retention) | Atomic finalized-prefix update; preserve required safety and sync references. |
| Network | send(peer, msg), broadcast(msg), gossip(msg) | Best-effort external effects; duplication/reordering/failure are expected. |
| Executor | validate_tx(tx, view), apply_committed(block), recover(cursor) | Deterministic receipts/root; atomic application state and cursor, idempotent replay. |
| SpeculativeExecutor (future) | execute_on(parent_snapshot, block), discard(snapshot) | Optional branch-scoped execution; cannot roll back finalized state. |

`CommitRule` is replaceable at configuration/build time only as part of a coherent
protocol bundle including safety and pacemaker rules. It is not a live toggle
between two-chain and three-chain algorithms.

## Domain sketches

```rust
struct ValidatorId(Digest);
struct EpochNumber(u64);
struct Round(u64);
struct Height(u64);
struct VotingPower(u64);

struct ValidatorSet {
    epoch: EpochNumber,
    validators: Vec<Validator>, // sorted, positive active weights, unique keys/IDs
    total_power: u128,          // checked sum, > 0
    set_hash: Digest,
}
impl ValidatorSet {
    // Reject duplicates, bad key-derived IDs, zero/overflowing total, size limits.
    fn try_new(epoch: EpochNumber, entries: Vec<Validator>) -> Result<Self, Error>;
    fn quorum(&self) -> u128;      // W - (W - 1) / 3
    fn weak_quorum(&self) -> u128; // W / 3 + 1
    fn power_of(&self, ids: &[ValidatorId]) -> Result<u128, Error>;
}

enum CertificateProof {
    Individual(Vec<Signature>), // canonical bitmap order, one per signer
    Aggregate(AggregateSignature),
    Threshold(ThresholdSignature), // reserved, not accepted by initial verifier
}
struct QuorumCertificate {
    epoch: EpochNumber,
    round: Round,
    block_id: BlockId,
    signers: SignerBitmap, // u128, bit i = canonical validator index i
    proof: CertificateProof,
}
enum ParentCertificate {
    Genesis(GenesisCertificate),
    Quorum(VerifiedQc),
}
struct BlockHeader {
    parent_id: BlockId,
    height: Height,
    round: Round,
    epoch: EpochNumber,
    proposer: ValidatorId,
    payload_hash: Digest,
    justify: ParentCertificate,
    // No timestamp or application state root in the proposed initial wire version.
}
struct Block { header: BlockHeader, payload: InlinePayload }
struct VoteStatement {
    context: ProtocolContext,
    epoch: EpochNumber,
    round: Round,
    block_id: BlockId,
}
```

Raw wire structs must be separate from `VerifiedQc`, `ValidatedBlock`, and other
trusted wrappers. Only validators can construct those wrappers, and their context
(epoch/set/protocol version) must remain available to callers. A previously
verified object cannot be reused under a different context without checks.

## Reducer and effect sketches

```rust
trait ConsensusEngine {
    fn transition(&self, state: ConsensusState, input: Input) -> Transition;
}
struct Transition { state: ConsensusState, effects: Vec<Effect> }
enum Input {
    Message(ValidatedEnvelope),
    BlocksAvailable(FetchId, Vec<ValidatedBlock>),
    BatchReady(RequestId, InlinePayload),
    TimerExpired(TimerId),
    SafetyPersisted(IntentId, JournalSequence),
    SignatureReady(IntentId, Signature),
    FinalityPersisted(CommitId),
    ExecutionApplied(CommitId, ExecutionResult),
    EffectFailed(EffectId, FailureKind),
}
enum Effect {
    Send(ValidatorId, ConsensusMsg),
    Broadcast(ConsensusMsg),
    FetchAncestors(FetchId, BlockId),
    RequestBatch(RequestId, BlockId, BatchLimits), // the parent to extend (D-144)
    ArmTimer(TimerId, DurationUnits),
    CancelTimer(TimerId),
    PersistSafety(SignIntent),
    SignAuthorized(DurableIntent),
    PersistFinality(CommitId, FinalityRecord),
    ApplyCommitted(CommitId, Vec<ValidatedBlock>),
}
struct SignIntent {
    id: IntentId,
    expected_journal_sequence: JournalSequence,
    exact_statement_bytes: Vec<u8>,
    next_safety_state: SafetyState,
}
trait Signer {
    fn sign(&mut self, intent: &DurableIntent) -> Result<Signature, SignError>;
}
trait Verifier {
    fn verify(&self, key: &PublicKey, bytes: &[u8], sig: &Signature)
        -> Result<(), VerifyError>;
}
trait Hasher { fn hash(&self, domain: Domain, bytes: &[u8]) -> Digest; }
trait Aggregator {
    fn aggregate_same_statement(&self, votes: &[VerifiedVote])
        -> Result<CertificateProof, AggregateError>;
}
trait Executor {
    fn apply_committed(&mut self, block: &CommittedBlock)
        -> Result<ExecutionResult, ExecutionError>;
}
```

`DurableIntent` is constructed only by the acknowledgment/recovery path. The
runtime must protect this boundary; type names alone do not enforce durability.
Block bytes/proofs needed for restart must be persisted with or before finality.
Execution starts after finality storage acknowledgment; finality is irrevocable
even if execution stalls. Recovery resumes from the persisted execution cursor.

Mocks planned for the first implementation: deterministic keys/verifier for
simulation (clearly nonproduction), a production-crypto adapter once selected,
virtual clock, message queue, in-memory block store, crashable journal separating
volatile from acknowledged records, and a deterministic toy key-value executor.
