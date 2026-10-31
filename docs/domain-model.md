# Initial domain model

Status: the identity, transaction, payload, block, certificate, message, and
configuration rows are implemented (M1) in `sagittarius-types` and
`sagittarius-config`, with tests listed in the
[M1 coverage map](verification.md#m1-coverage). Safety, progress, and committed
state rows are contracts or later milestones. Unless
explicitly marked future, each invariant needs a validation test before its type
can be used by consensus. Wire values are untrusted; successful parsing is not
successful validation. Constructors keep validated fields private.

## Identity, stake, and epochs

| Entity | Fields / relations | Invariant and enforcement owner |
| --- | --- | --- |
| ProtocolContext | chain_id (BLAKE3 of the canonical genesis config), protocol_version | Genesis validation pins context; all consensus signing preimages and block IDs bind it. The chain ID doubles as the config hash. |
| ValidatorId / NodeId | domain-separated hash of canonical consensus public key | Identity constructor recomputes ID; transport peer identity is separately authenticated and mapped to validator identity. |
| Validator | id, consensus_pubkey, network_address, voting_power, status | Registry constructor checks key/ID consistency and valid weight; an address is a mutable local routing hint, not consensus identity. |
| VotingPower / Stake | nonnegative integer units | Proposed u64 individual power, u128 checked total; active voters have positive power. No floating point. |
| ValidatorSet | epoch, ordered active validators, total_power, set_hash | Constructor rejects duplicate IDs and keys, zero total, more than 128 validators, arithmetic overflow, and noncanonical order. Active set is immutable for its epoch. |
| Epoch | number, validator_set, start_round, start_height, config_hash | Genesis fixes epoch zero. Future activation requires a committed transition certified by the preceding set plus a specified handoff protocol. |
| Round / View | u64 logical view | Reducer uses checked increments; stale events cannot move backwards. Round does not equal height; empty/failed views are possible. |
| Height | u64 block distance from genesis | Genesis height is zero; branch blocks have heights before commitment. A separate committed_height tracks finalized length. |

Validator order is lexicographic canonical ID order; bitmap index refers to this
order. Jailing does not remove power mid-epoch. Inactive/jailed registry entries
are excluded when constructing a future active set; MVP rejects live changes.

For total active power `W`, quorum is `floor(2W/3)+1`, and weak quorum is
`floor(W/3)+1`. An overflow-safe quorum expression is `W - (W-1)/3` for `W > 0`.
`power_of(ids)` rejects duplicates and unknown IDs; it never counts an ID twice.
Weak quorum is not sufficient to finalize a block. The familiar `n >= 3f+1`
condition applies to equal weights; the actual assumption here is `3B < W` for
Byzantine power `B`. Membership changes cannot repair an invalid fault assumption.

`LeaderElection.leader(epoch, round)` returns an active validator deterministically,
by stake-weighted sampling from a hash of the validator set hash, epoch, and view
(algorithm in [protocol](protocol.md#leader-election)). No node-local randomness
or map order may affect the answer. Weighting determines influence, not an implementation shortcut
that allocates a list with one entry per stake unit.

## Transactions and payloads

| Entity | Fields | Invariant and enforcement owner |
| --- | --- | --- |
| Transaction | sender public key, nonce, payload bytes, Ed25519 signature, tx_id | Transaction validator checks bounded canonical bytes, the signature, and ID = H(domain, chain, canonical body excluding signature). Sender account = domain-separated hash of the public key. Nonces are strictly sequential `u64`; execution rejects stale or gapped nonces deterministically. No fee field in the MVP. |
| Batch / Payload | Inline(ordered transactions); future References(ordered batch digests) | Payload validator enforces byte/count limits and committed order; hash commits to canonical ordered contents. Reference-only payloads are rejected in MVP. |
| Mempool state | tx index, sender queues, byte/count accounting | Admission checks syntax/auth, dedupes IDs, bounds per-sender gaps and resources; reap is bounded and preserves eligible sender nonce order. |

Mempool admission is local policy, not consensus validity. Execution is the
authority for balance, fee, nonce, and order validity. It must define repeated or
stale transactions deterministically even if honest mempools would filter them.
Selection/replacement/eviction policies must be explicit and bounded. Removing
committed transactions uses their IDs and refreshes sender eligibility from the
executor; proposing a transaction does not remove it permanently.

## Blocks, proposals, and certificates

| Entity | Fields | Invariant and enforcement owner |
| --- | --- | --- |
| BlockHeader | parent_id, height, round, epoch, proposer, payload_hash, justify, optional logical timestamp | Block validator requires known parent, height = parent.height+1, justify certifies parent, parent QC round matches parent round, and block.round > justify.round. Timestamp is omitted in MVP; future semantics require a protocol rule. |
| Block | header, payload, derived block_id | Hash/encoding validator computes ID = H(block-domain, context, canonical header). Payload hash matches available bytes. Cached IDs are checked, never trusted. |
| Proposal | block, optional entry TC, proposer_signature | Proposal validator checks leader, signature binding the block ID, epoch, all block invariants, and view-entry evidence: `justify.view == round - 1` or a valid TC for `round - 1` ([protocol](protocol.md) V1). |
| Vote | epoch, view, block_id, voter, signature | Verifier checks context, membership, statement, and signature. Pipelined HotStuff-2 has one vote kind; safety authorizer reserves at most one block per (epoch, view). |
| QC | epoch, view, block_id, signer_bitmap (u128), proof | Certificate verifier rejects bits beyond the set size, wrong epoch/context, insufficient power, unknown proof tags, or invalid signatures. The epoch selects the validator set. QC view must equal the referenced block's round. |
| Timeout | epoch, view, sender, signature | Signature binds only context, epoch, and view, so every timeout for a view signs the same statement. |
| TC | epoch, view, signer_bitmap, proof | Verifier requires quorum power of unique signers over the same timeout statement. |
| NewView | view, high_qc | Sent to the view's leader after entering by TC. Unsigned; the QC is validated independently and cannot be from a view at or above `view`. |

Proposals, votes, and timeouts use distinct signing domains, which prevents one
signed statement from being replayed as another.

`CertificateProof` supports `IndividualSignatures`, `AggregateSignature`, and
future `ThresholdSignature` as distinct capabilities. An Ed25519 implementation
does not fabricate an aggregate signature. Votes and timeouts both sign one
statement per certificate, so a later same-message aggregation scheme fits both.
BLS needs appropriate key-registration/rogue-key protection. Threshold signing
additionally requires a weighted access structure and a key lifecycle, deferred
from MVP.

Genesis is a pinned block and a dedicated `GenesisCertificate` variant accepted
only for that block/context. A normal empty QC never passes verification. MVP
accepts only epoch zero; unknown epoch data cannot select its own trust root.

Canonical header encoding includes the complete bounded parent QC and its
canonical proof order. This is nonrecursive: a QC contains a parent block ID,
not the parent's full header. Different valid signer subsets can produce
different header IDs; the protocol must treat these as distinct blocks. A future
normalized certificate reference would require a separately specified encoding.

## Safety, progress, and committed state

| Entity | Fields / relations | Invariant and enforcement owner |
| --- | --- | --- |
| ConsensusState | current epoch/view, high_qc, block view, pending effects | Reducer processes validated data only and emits deterministic ordered effects. Resource windows bound uncommitted/future data. |
| SafetyState | version, last_voted_view, last_proposed_view, locked_qc, high_qc, pending sign intent | Safety/storage contracts prevent conflicting authorization, lock regression, and signing before durable acknowledgment. Recovery restores exact signed/authorized bytes. |
| PacemakerState | current_round, timer_generation, base timeout, multiplier, cap, backoff count | Pacemaker ignores stale generations; checked/saturating timeout calculation; only protocol-authorized evidence advances a view. Clock belongs to runtime. |
| CommitDecision | ordered finalized block IDs, supporting certificates | Commit rule validates required ancestry and certificates before extending committed prefix; never replaces a committed block. |
| BlockStore / Ledger | block tree, QC index, committed tip, execution cursor | Storage validates parent links, persists atomic updates, preserves proof/recovery data, and prunes only when no safety/sync dependency needs it. |
| ExecutionResult | block_id, height, state_root, ordered receipts | Executor applies next committed height, matches block identity, and reproduces results on replay. Persisted application cursor advances atomically with application state. |
| EquivocationEvidence | two signed conflicting statements, offender, epoch/view/statement kind | Evidence verifier checks same signer and slot, valid signatures, and different block IDs. Duplicate delivery is not evidence. No slashing in MVP. |

The vote rule, lock update, and commit predicate come from HotStuff-2 as specified
in [protocol](protocol.md): vote only if the proposal's certificate ranks at least
as high as the lock, move the lock to that certificate when voting, and commit a
block once its child is certified in the next view. The lock is never raised by a
merely observed certificate; `high_qc` tracks those separately.

High QC only advances to a strictly higher view. Distinct valid QCs at the same
view imply Byzantine power at least `W/3`; record evidence and halt voting rather
than choosing one. Ancestor traversal is
bounded and missing ancestry triggers fetching, not optimistic acceptance.

## Wire and configuration entities

`ConsensusMsg = Proposal | Vote | Timeout | TC | NewView | SyncRequest | SyncResponse`.
Sync responses carry bounded blocks and certificates; every returned object is
validated as untrusted data. State transfer cannot overwrite finalized history.
`MempoolMsg = Tx | Batch`; peer discovery is separate.

An envelope binds chain/version, epoch, message kind, authenticated sender, and
body hash. Body signatures still matter when forwarded. Decode limits apply
before allocation: frame size, vector lengths, payload bytes, certificate size,
ancestor depth, and outstanding fetches. Rate limits apply to valid traffic too.

Protocol config commits membership, wire/hash/crypto version, leader schedule,
payload limits, and execution rules. Local config holds storage paths, listening
addresses, peers, and operational metrics. Timeout base/multiplier/cap must be
validated; a finite cap too short for eventual network delay defeats liveness.
`epoch_length` is reserved and cannot activate membership changes in MVP. TPS
targets influence local batch tuning; they are not a consensus validity rule.
