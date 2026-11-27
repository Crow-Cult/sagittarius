# Implementation plan

Status (2026-11-26): M0 to M6 and M8 complete; W1 to W3 done; M7 in progress; W4 in progress, then M9, B1 and M10 to M12; T1 in the backlog; leverage in Later. M0 to M5 complete. The [protocol](protocol.md) is specified and its
safety rules pass the TLC model check in `spec/tla/`. The domain types, genesis,
crypto adapters, contracts, and test kit are implemented in `sagittarius-types`,
`sagittarius-crypto`, `sagittarius-config`, and `sagittarius-testkit`; the exit
gate evidence is the [M1 coverage map](verification.md#m1-coverage). M2 is
complete: the logical pacemaker (E2.1), the safety rules and journal (E2.2), the
block tree (E2.3), the consensus reducer (E2.4), and the protocol trace tests
(E2.5) are in `sagittarius-pacemaker`, `sagittarius-safety`, and
`sagittarius-consensus`; the exit gate evidence is in the
[M2 coverage map](verification.md#m2-exit-gate). M3 is complete: the
simulator (E3.1 to E3.3), the scenario matrix and assertions (E3.5), and the demo
(E3.6) are in `sagittarius-sim`, and the toy executor (E3.4) in
`sagittarius-execution`; the evidence is the [M3 acceptance report](m3-acceptance.md)
and the [M3 coverage map](verification.md#m3-exit-gate). M4 is complete: the authenticated transport (E4.1) is in `sagittarius-network`, durable storage (E4.2) in `sagittarius-storage`, the node runtime with sync and recovery (E4.3) in `sagittarius-node`, and the mempool (E4.4) in `sagittarius-mempool` with gossip and an HTTP endpoint in the node. The `sagittarius-node` binary and the local devnet (E4.5) run four validator processes with a killed and restarted node in CI. The performance baseline (E4.6) is in [`m4-baseline.md`](m4-baseline.md); its two misses were fixed by an incremental state root and executor checkpoints (E4.7) and leader reputation (E4.8), and every target is now met. M5 is complete: the order-book engine (E5.2) and its executor (E5.3) are in `sagittarius-orderbook`, state certificates and certified checkpoint sync (E5.4) and reads (E5.5) in the node, and ZIP-215 signatures with batch verification (E5.6) in `sagittarius-crypto`; the evidence is the [M5 exit gate](verification.md#m5-exit-gate). M6 is complete: version 2 headers with block timestamps (E6.2), set changes in execution (E6.3), one reducer per epoch with sync, followers and checkpoint proofs across epochs (E6.4), and set-change submission, simulator membership scenarios and a devnet where a validator joins and one leaves (E6.5), checked against `spec/tla/Epochs.tla`; version 2 is the default for new chains, and the evidence is the [M6 exit gate](verification.md#m6-exit-gate). M8 is complete: the browser verifies its account against certified roots, and new exchange chains are protocol version 3 (D-207); the evidence is the [M8 coverage](verification.md#m8-coverage). Epics, tasks, and subtasks are tracked in [planning](planning.md).
Milestones are ordered by dependency; no calendar estimates or performance claims
are assumed.

## M0 — Freeze the protocol contract (done)

Tasks:

- Choose one published protocol/version and obtain its full specification.
- Document proposal, vote phases, lock update, QC/TC handling, view entry, leader
  transition, parent selection, commit predicate, genesis, and recovery transitions.
- Review the supplied two-chain candidate against that complete protocol; do not
  label it HotStuff-2 solely because it uses two consecutive certificates.
- Resolve language, initial crypto/hash/encoding, leader schedule, and test limits.
- Write cross-view safety scenarios and an argument connecting quorum intersection
  to lock preservation; define the assumptions needed for progress.
- Model the transition table in TLA+ under `spec/tla/` and model-check the safety
  theorem with TLC: 4 validators with one Byzantine (arbitrary votes and
  equivocation), views up to 6, plus unequal-weight configurations. Done; see
  [protocol](protocol.md#safety-model-check).

Exit gate: a reviewed protocol decision with source/version references, a complete
transition table, signed-byte definitions, and no unresolved safety-critical rule.
If two-chain design remains unresolved, explicitly choose and document a complete
three-chain baseline before proceeding; do not silently change the target.

## M1 — Domain types and contracts (done)

Depends on M0 for phase/wire definitions; generic modeling can start earlier.

Tasks: create the Rust workspace; implement bounded raw/validated
types, canonical encoding, genesis validation, quorum arithmetic, crypto traits,
individual-signature proof adapter if selected, module interfaces, and mocks.

Exit gate: every invariant in the domain model maps to a passing test; malformed
encoding and membership proofs are rejected; golden byte/hash/signature vectors
are stable; consensus dependency checks exclude I/O implementations.

## M2 — Deterministic consensus and safety journal (done)

Depends on M1. Implement the selected protocol's reducer, block tree, leader
schedule, logical pacemaker, safety intents, acknowledgment/signing handshake,
certificate collection, ancestor fetch effects, and finality output.

Exit gate: identical traces give identical effects; healthy fixtures commit;
duplicate/reordered events cannot double-vote or double-apply; missing ancestry
blocks acceptance; modeled crashes at every signing boundary preserve safety.

## M3 — Adversarial simulator: consensus MVP (done)

Depends on M2. Implement N-node virtual scheduling, deterministic seeds and trace
replay, Byzantine actors, partitions, message loss/reordering/duplication,
bounded queues, journal crashes, and a deterministic toy executor. Start with
four equal-weight nodes and one faulty actor, then seven nodes/two faulty actors
and unequal-weight configurations satisfying the power assumption.

Exit gate: invariant/property scenarios in [verification](verification.md) pass;
honest commits share one prefix; honest execution roots match at equal committed
heights; progress resumes after a modeled GST under explicit delay/scheduling
assumptions. Deliver a repeatable demo and saved fault traces. This is the initial
consensus MVP, not a deployable blockchain.

## M4 — Durable multi-process devnet

Depends on M3. Implement real bounded transport, authentication, persistent journal
and ledger, restart recovery, incremental sync from genesis/known finalized
history, basic transaction submission, and metrics. Keep production key handling
separate from simulation keys. Demonstrate at least four independently running
validators with a failed/restarted node.

Exit gate: actual process termination around writes/signing never produces a
conflicting vote; disk errors stop unsafe work; lagging nodes catch up; unavailable
quorum produces an observable stall without conflicting finality. Load tests
report hardware, topology, payload sizes, validator powers, fault conditions, and
latency distributions. Targets are set before judging performance.

Status (2026-11-05): met. Crash tests kill processes at every signing and storage
boundary; disk and journal failures stop the node; lagging and restarted nodes catch
up by committed ranges and executor checkpoints; [`m4-baseline.md`](m4-baseline.md)
states its conditions and meets every target set beforehand (D-96), including one
validator down, after leader reputation (D-102 to D-105).

## M5 — Order-book core specification and integration

Depends on stable consensus/execution contracts. Specify accounts, assets,
fixed-point arithmetic, transaction authorization/nonces, order types, price-time
priority, partial fills, cancels, fees, balances, and deterministic rejection.
The first version covers spot markets only (decision D-21); perpetuals, with
margin, funding, liquidation, and oracle requirements, come later.

Integrate the core through `Executor`; replay finalized history to reconstruct
the same book and balances. Decide certified state-root semantics before providing
state proofs. Add index/query APIs outside consensus.

Exit gate: replay equivalence, balance/asset conservation subject to explicit fee
rules, deterministic matching, rejection behavior, and agreement across nodes.
Consensus tests continue to pass without depending on matching internals.

Status (2026-11-10): met. Replay from finalized history reaches the roots live
nodes certified, the engine matches a naive model on random blocks with every
asset conserved under the fee rules, rejections change nothing, nodes agree under
crashes, lag and a Byzantine leader, and the full TLC set passes; see the
[M5 exit gate](verification.md#m5-exit-gate).

## M6 — Epoch reconfiguration and block timestamps

Depends on M5. Let the validator set change on a running chain (D-135): a set change
is an on-chain transaction that takes effect at an epoch boundary, finalized by the
outgoing set; the incoming set starts the next epoch at view 0, justified by that
commit. Specify and model-check the handoff in TLA+ before implementing it. Add the
proposer's time to the block header, bounded by the parent and by each voter's clock
(D-138).

Exit gate: the TLA+-checked handoff with its negative controls, live set changes that
stay safe and live under crashes, partitions and a Byzantine outgoing member,
signatures from one epoch refused in another, set changes accepted only as the
specified transaction, and timestamps within their bounds.

Status (2026-11-22): met. The handoff model passes TLC with its negative controls
caught; validators join, leave and replace a compromised key in the simulator under
crashes, a partition across the boundary and a Byzantine outgoing member, and on the
devnet while clients trade; signatures of one epoch are refused under another epoch's
different set; sets change only through the quorum-signed entry; and block times stay
within their bounds; see the [M6 exit gate](verification.md#m6-exit-gate).

## W1 — Trading web app (frontend track)

Depends on M5's read API; runs beside M6. A browser client for the devnet exchange,
in this repository under `web/`: markets, book, trades, balances and orders, and order
entry signed in the browser, through a TypeScript SDK that reproduces the golden
vectors it covers.

Exit gate: a browser user on the devnet creates a key, gets funds, places and cancels
orders, and sees fills and balances agree with every node; the SDK matches every
golden vector it covers, in CI.

Status (2026-11-24): met; the end-to-end suite is a required check (D-196).

## M7 — Architecture decision records and team workflow

Depends on M6. The single decision log (`docs/decisions.md`, over 150 decisions) keeps
context, options and consequences in two table columns, and which tests enforce which
decision lives in people's heads. Turn every decision into an architecture decision
record (ADR, MADR format with checkable front matter) that a team can propose, review,
find by area and check automatically, keeping every decision's number; add the review
rules and tooling for more than one contributor, and an advisory AI review on pull
requests, scoped to decisions visible in code.

Exit gate: every decision is an ADR with valid front matter and links; the ADR check is
a required CI check and passes; every `D-xx` reference resolves; every accepted ADR names
what enforces it, and the agreed share of code-visible decisions is enforced by tests or
scripts; the advisory review's precision and recall are measured and it runs on pull
requests; a contributor new to the codebase completes an ADR and a pull request using
only the documentation.

Status (2026-11-26): in progress. E7.1 to E7.3 done; E7.4 waits for calibration; E7.5
is built and waits for the repository rulesets.

## W2 — Landing page

Depends on W1; before M8. A landing page in the web app that explains Sagittarius with
live data from the devnet, in its own route group so it can move to its own site.

Exit gate: the landing passes the same end-to-end and accessibility checks, works with
the node down, and moving its folder out leaves the app building.

Status (2026-11-24): met (D-200, D-201).

## M8 — Verified state in the browser

Depends on M7's steps and W2. The browser verifies its account's balances, nonce and
resting orders against a state root certified by the current validator set, which it
learns from genesis through epoch links (D-197 to D-199): a binary sparse Merkle tree
(D-202), certified by protocol version 3 (D-203), with proofs served by nodes (D-205)
and a light client in the SDK.

Exit gate: on the devnet, the browser shows its account's values verified against the
current set's certified root, learnt from genesis, and the end-to-end suite catches a
lying node in CI.

Status (2026-11-25): met; version 3 is the exchange's default (D-207); see the
[M8 coverage](verification.md#m8-coverage).

## W3 — Partial fills on the screens

Depends on M8. Show what the engine already does (D-113): how far each order filled, its
fills and fees, market orders within a slippage bound, sizing from the balance, and
closed orders (D-208). No protocol change.

Exit gate: a partial fill is visible end to end, in the screens and the end-to-end
suite.

Status (2026-11-26): met; see [partial fills](verification.md#partial-fills-w3).

## W4 — Wallet connection

Depends on W3. Traders connect an existing wallet, Ethereum and Solana first, instead
of a key made in the browser. The wallet owns the account and approves, once per browser,
an Ed25519 agent key that places and cancels orders for 30 days without prompts and can
never move funds (D-209), in a new protocol version; funds stay devnet funds (D-210);
wallets are reached through the standards directly, EIP-1193 and EIP-6963 for Ethereum and
the Wallet Standard for Solana (D-211, D-215).

Exit gate: a trader connects an Ethereum or a Solana wallet, approves an agent once and
trades with no further prompt; a revoked, expired, replayed or out-of-scope agent
transaction is refused on every node; the vectors agree in Rust, Python and TypeScript;
the end-to-end suite runs both wallets.

Status (2026-11-27): met; see [the app](verification.md#app-w47). Version 4 is the
exchange's default (D-216).

## T1 — Public testnet

In the backlog (2026-11-26) until hosting is decided after comparing cloud services.
Validators in several regions, the app and faucet deployed, metrics and alerts.

Exit gate: a week of uptime with a published report, and the web app trading on it.

## M9 — Accountability: evidence, stake and slashing

Depends on M6 and W4. A validator that signs two conflicting statements in one slot is
caught: the evidence keeps both signed statements, verifies both against that epoch's
set and is persisted before it is acted on (the verification review's required case);
it is committed, the validator is slashed by rule and leaves the next set. Decides what
stake is, the offences, the penalties and the unbonding delay first.

Exit gate: an equivocating validator is caught in the simulator and on the devnet, its
evidence committed, slashed and removed from the next set; no honest validator is
slashed under crashes, restarts and partitions.

Status (2026-11-27): in progress; decided (D-217 to D-219): bonded collateral beside
D-149's set changes, conflicting votes, proposals and state claims as offences,
correlated slashing, burnt, offenders removed for good.

## B1 — Deposits and withdrawals

Depends on M9 and W4. Funds from Ethereum and Solana are credited to the depositor's
wallet account and withdrawn by the wallet alone, replacing the devnet faucet (D-116,
D-210), with attestations from validators that can be slashed for a false one.

Exit gate: a test-network deposit credited and a wallet-signed withdrawal paid out on the
other chain; a false attestation slashable; the custody code audited.

## M10 — Token economics

Depends on M9. Whether there is a native token, its supply and issuance, validator
rewards and their sources, where fees go, minimum stake and delegation. Economic,
product and legal decisions come before protocol ones.

Exit gate: the economics documented with their assumptions and reviewed legally;
rewards and fees distributed by rule, conserved and equal on every node.

## M11 — Aggregate or threshold signatures

Depends on M4 and M8. Certificates carry one signature per signer (D-25); a new proof
tag carries one aggregate, in a new protocol version, verified by nodes and by the
browser's light client.

Exit gate: nodes and the browser verify the new certificates, golden vectors pass in
Rust and TypeScript, TLC still passes, and the baseline is re-measured with certificate
size and verification cost.

## M12 — Separate data availability

Depends on M4 and M11. Payloads are batched inline by the leader and voted on only when
held in full (D-03, D-18); a DAG or digest mode in a new protocol version lifts the
leader's bandwidth bound.

Exit gate: the new voting rule passes TLC, the chain stays safe and live when data is
withheld, and measured throughput exceeds the inline mode's.

## Later

Leverage and perpetual markets: margin, funding, liquidation and oracle requirements
(D-21 left them out of the first version). Decided after W4.

## First implementation backlog

| ID | Work item | Dependency | Evidence of completion |
| --- | --- | --- | --- |
| SPEC-01 | Protocol decision and transition table | None | TLA+ safety model check and review notes |
| SPEC-02 | Encoding, domains, and genesis manifest | SPEC-01 | Canonical format and examples |
| TYPE-01 | IDs, weights, membership, round/height types | SPEC-02 | Boundary and duplicate tests |
| CERT-01 | Signature verifier and QC/TC validation | TYPE-01 | Valid/malformed weighted fixtures |
| SAFE-01 | Durable intent and recovery model | SPEC-01, TYPE-01 | Crash/retry and concurrent-input tests |
| CORE-01 | Reducer, safety, logical pacemaker | CERT-01, SAFE-01 | Protocol trace tests |
| SIM-01 | Virtual scheduler and network/journal mocks | TYPE-01 | Seed replay and fault injection |
| EXEC-01 | Toy executor and commit cursor | TYPE-01 | Root equality and idempotent replay |
| MVP-01 | Integrated adversarial demonstration | CORE-01, SIM-01, EXEC-01 | M3 acceptance report |

Changing membership, switching crypto, or changing commit rules requires a new
protocol/configuration decision and new verification evidence. Interface
modularity does not make these changes safe to activate mid-epoch.
