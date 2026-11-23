# Scope and architecture

Status: proposed design, 2026-10-30. This documentation adapts the supplied entity
brief into a staged project plan. It specifies contracts; it does not implement or
prove a consensus protocol.

## Product boundary

The long-term system has two main components:

- **Consensus engine:** authenticate validators, order transaction payloads,
  certify proposals, finalize one history, and recover that history after failure.
- **Execution core:** apply the agreed history to application state. Later this
  includes accounts, orders, cancels, matching, balances, fees, and any risk rules.

Consensus treats transaction bodies as application data. Matching logic must not
leak into leader election, quorum math, view changes, or vote validity. Consensus
ordering is not a promise of fair ordering or protection against proposer reordering.

## MVP scope

The initial implementation target is a deterministic, single-process multi-node
simulator with a static genesis validator set, stake-weighted certificates,
leader rotation, full inline payloads, and in-memory adapters. A toy executor
demonstrates ordered application and equal state roots. No actual staking economics
are needed: voting weights come from genesis configuration.

A subsequent runnable devnet adds real transport and durable storage. These are
separate milestones: in-memory crash models exercise the storage contract but do
not establish real disk durability. No full network or storage implementation is
part of the initial entity/interface milestone.

Deferred: order book, token economics, staking transactions, slashing enforcement,
dynamic validator activation, DAG dissemination, threshold-key ceremonies, public
RPC/indexing, snapshots for untrusted fast sync, and production deployment.

## System assumptions

- Byzantine voting power is strictly less than one third of total active power
  in the epoch. Validator count alone does not establish this condition.
- Correct replicas share genesis, protocol version, configuration commitment,
  canonical encoding, and epoch membership.
- Safety is required during arbitrary network delay and partitions. Progress
  requires eventual synchrony, enough responsive honest power, fair scheduling,
  payload availability, and an adequate timeout bound.
- Signatures cannot be forged and the selected hash resists collisions.
- Correct nodes recover their durable safety state before signing. Restoring an
  old backup or running two instances with one validator key violates this assumption.

## Modules and dependency direction

Names below are logical modules. Each becomes a Rust workspace crate named
`sagittarius-<name>` when its milestone starts; `types`, `crypto`, `config`,
`pacemaker`, `safety`, and `consensus` exist.

| Module | Responsibility | Interface dependencies |
| --- | --- | --- |
| types | IDs, wire records, validated domain values, canonical encoding contracts | None |
| crypto | Signing, verification, hashing, certificate proof capabilities | types |
| config | Genesis, local settings, protocol configuration validation | types, crypto contracts |
| safety | Vote authorization, durable signing intents, lock state | types, crypto contracts |
| pacemaker | Logical view progression and timer intents | types |
| consensus | Pure event reducer; proposal, certificate, commit orchestration | types, crypto contracts, safety, pacemaker |
| mempool | Bounded admission, deduplication, transaction selection (`sagittarius-mempool`, D-86) | types (nonces read from execution through a callback) |
| storage | Safety journal, block tree, committed ledger, recovery contracts | types |
| network | Bounded wire decoding, routing, peer transport adapters | types, crypto contracts |
| execution | Application validation, deterministic execution, replay contracts | types |
| sim | Virtual scheduler, mocks, faults, assertions, trace replay | All public interfaces |

```mermaid
flowchart TD
    Runtime[Runtime / simulator] --> Consensus[Consensus reducer]
    Runtime --> Network[Network adapter]
    Runtime --> Storage[Storage adapter]
    Runtime --> Executor[Execution adapter]
    Runtime --> Mempool[Mempool]
    Consensus --> Safety[Safety rules]
    Consensus --> Pacemaker[Logical pacemaker]
    Consensus --> Crypto[Crypto contracts]
    Consensus --> Types[Domain types]
    Safety --> Types
    Pacemaker --> Types
    Network --> Types
    Storage --> Types
    Executor --> Types
```

The runtime wires adapters together. Consensus never imports transport clients,
databases, a system clock, random generators, or an async runtime. An immutable
validated block view may be supplied to a transition; the reducer never fetches
missing data itself. Missing ancestors produce explicit fetch effects.

## Deterministic event and effect boundary

`transition(state, input) -> (next_state, effects)` is reproducible for the same
ordered inputs, protocol config, and validated data. Timeouts are named events;
wall time is not consulted. Cryptographic verification must be deterministic.
Signature production is an external effect, allowing hardware signers and schemes
that use randomness without introducing randomness into the reducer.

Inputs include received messages, available blocks, transaction batches, tagged
timer expirations, persistence acknowledgments, signing completions, and execution
results. Effects include send/broadcast, request ancestors, arm/cancel timer,
persist safety intent, sign authorized bytes, persist finality, and execute commits.
Every asynchronous effect has a correlation ID. Duplicate, stale, and unexpected
completions are handled explicitly and cannot authorize a new vote.

The required vote path is:

1. Validate proposal, ancestry, epoch, leader, payload availability, and safety rule.
2. Reserve the exact signable bytes and associated safety update in a pending intent.
3. Request atomic durable storage of that intent and its lock/round updates.
4. Only after its matching durable acknowledgment, request signing.
5. Only after the matching signing result, release the vote for transmission.

Persisting only a round number loses the identity of the authorized vote. Recovery
must retain the exact intent so retries cannot sign a conflicting block. An
in-memory pending reservation also prevents concurrent events authorizing two
votes while persistence is outstanding. Write failure halts signing.

## Future order-book integration

For the first MVP, execution happens **after finality**. A finalized block is
applied once logically, in height order. Replaying the same block is idempotent;
the same height with a different ID is a fatal consistency error. A deterministic
rejected transaction produces a receipt and a specified state effect (initially
none); it does not undo consensus finality.

The proposed MVP header omits `state_root`. Execution produces a local
`ExecutionResult { block_id, height, state_root, receipts }`. Matching roots across
honest nodes are tested, but roots are not independently certified by consensus.
This explicitly resolves the supplied brief's ambiguous “possibly lagged” root.
A future protocol version must choose pre-vote execution or a precisely indexed
execution commitment before offering certified state proofs.

Later the order-book core implements the same execution interface. Its spec must
define fixed-point arithmetic and rounding, order priority using committed
`(height, transaction_index, operation_index)`, nonce consumption, authorization,
rejection behavior, and deterministic fees. Wall-clock reads, floating-point
price arithmetic, external HTTP calls, and iteration over unordered maps cannot
affect replicated results. Speculative execution and rollback are optional future
capabilities, separate from the initial committed-only interface.
