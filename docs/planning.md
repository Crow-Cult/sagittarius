# Roadmap and task breakdown

Status: updated 2026-11-28. M0 to M6 and M8 are complete; W1 and W2 are done. M7, decision records and team workflow, is in progress (E7.1 to E7.3 done, E7.4 and E7.5 built). W3, partial fills on the screens, is done; W4, wallet connection (Ethereum and Solana first), is done (D-209 to D-216): traders connect a wallet, approve an agent key once and trade without prompts, and version 4 is the exchange's default. T1, the public testnet, is in the backlog until hosting is chosen. M9, accountability (evidence, stake and slashing), is done (D-217 to D-224): version 5 catches validators that sign two conflicting statements, slashes them by rule and removes them for good, opt-in on the devnet. Then come B1 deposits and withdrawals, M10 token economics, M11 aggregate signatures and M12 separate data availability; leverage stays in Later and is decided after W4. This document
breaks the milestones of the [implementation plan](implementation-plan.md) into
epics, tasks, and subtasks. The implementation plan stays the source for
milestone scope and exit gates; the [decisions](decisions.md) log stays the source
for design choices. No calendar estimates are given.

## How to read this

- **Epic** `E<milestone>.<n>`: a deliverable that closes part of a milestone exit
  gate. Each epic lists the backlog IDs from the implementation plan it covers and
  the crate it lands in.
- **Web track** `W<n>.<k>`: frontend epics, run beside the milestones; each names the
  milestone or epic it waits on.
- **Task** `E<m>.<n>.<k>`: a reviewable unit, normally one pull request.
- **Subtask**: a checklist item inside a task. `[x]` is done, `[ ]` is open.
- **Done when**: the evidence that closes the epic. An epic is not done because its
  code exists; it is done when that evidence passes.

Transition names (T1, V2, C1, ...) refer to the
[transition table](protocol.md#transition-table). Decision IDs (D-xx) refer to the
decisions log.

## Roadmap

| Milestone | Outcome | Status | Exit gate |
| --- | --- | --- | --- |
| M0 | Protocol contract frozen | Done | Reviewed protocol, transition table, signed bytes, TLC safety check |
| M1 | Domain types and contracts | Done | Domain invariants tested, golden vectors stable, consensus crates free of I/O |
| M2 | Deterministic consensus reducer and safety journal | Done | Deterministic traces, healthy commits, crash-safe signing |
| M3 | Adversarial simulator: **consensus MVP** | Done | Verification scenarios pass, prefix-compatible commits, progress after GST |
| M4 | Durable multi-process devnet | Done | Real crashes stay safe, lagging nodes catch up, measured baseline |
| M5 | Spot order-book core on the execution interface | Done | Replay equivalence, conservation, deterministic matching |
| M6 | Epoch reconfiguration and block timestamps (D-135, D-138) | Done | TLA+-checked handoff, live set changes stay safe and live, timestamps bounded |
| W1 | Trading web app, frontend track (parallel to M6) | Done (2026-11-24): W1.1 to W1.6; the end-to-end suite is a required check | A browser user trades on the devnet with keys that never leave the browser; the TypeScript SDK matches every golden vector it covers |
| M7 | Architecture decision records and team workflow (after M6) | In progress: E7.1 to E7.3 done; E7.4 waits for calibration; E7.5 built, waits for the rulesets to be applied; exit gate dry run done | Every decision a checked ADR; CI enforces ADR integrity and references; code-visible decisions enforced automatically; advisory AI review calibrated; a new contributor completes the workflow from the docs alone |
| W2 | Landing page in the web app (before M8) | Done (2026-11-24): Fathom's landing at `/`, the brand theme, in the end-to-end suite (D-200, D-201) | Visitors land on a page that explains Sagittarius with live data from the devnet; it passes the same end-to-end and accessibility checks; it can move to its own site by moving one folder |
| M8 | Verified state in the browser (D-136, D-197 to D-199) | Done (2026-11-25): E8.1 to E8.7; new exchange chains are version 3 (D-207); a lying node is caught in CI | The browser shows its account's balances, nonce and orders verified against a certified root of the current validator set, which it learns from genesis; a node that lies is caught in CI |
| W3 | Partial fills, market orders and order history on the screens | Done (2026-11-26, D-208) | A trader sees how far each order filled, its fills and fees, places market orders within a slippage bound, sizes orders from the balance, and sees closed orders; the end-to-end suite trades a partial fill |
| W4 | Wallet connection: Ethereum and Solana first | Done (2026-11-27, D-209 to D-216) | A trader connects an Ethereum or Solana wallet, approves an agent key once and trades without prompts; agents trade only, expire and can be revoked |
| T1 | Public testnet on real hosts | Backlog (2026-11-26): decided after comparing cloud services | Validators in several regions, the app and faucet deployed, metrics and alerts; a week of uptime with a published report |
| M9 | Accountability: equivocation evidence, stake and slashing (after W4) | Done (2026-11-28, D-217 to D-224): caught in the simulator and on the devnet, slashed by rule, removed for good; amnesia modelled and recorded | A validator that signs two conflicting statements is caught, its evidence is on chain, it is slashed by rule and leaves the next set; no honest validator is ever slashed, crashes and restarts included |
| B1 | Deposits and withdrawals from Ethereum and Solana (after M9) | Planned (2026-11-26, D-210) | Funds deposited on Ethereum or Solana are credited to the depositor's wallet account and can be withdrawn by the wallet alone, with attestations from slashable validators |
| M10 | Token economics (after M9) | Planned (2026-11-26) | Supply, rewards and fees decided, documented with their assumptions and reviewed legally; rewards and fees distributed by rule and conserved, equal on every node |
| M11 | Aggregate or threshold signatures (after M10) | Planned (2026-11-26) | Certificates of a new protocol version, verified by nodes and the browser, with golden vectors; certificate size and verification cost measured against the baseline |
| M12 | Separate data availability (after M11) | Planned (2026-11-26) | Throughput no longer bounded by the leader's bandwidth, measured; the new voting rule model-checked; the chain stays safe and live when a leader or batch holder withholds data |
| Later | Leverage and perpetual markets | Not planned; decided after W4 | Needs its own decisions: margin, funding, liquidation, oracle |

```mermaid
flowchart LR
    M0[M0 protocol] --> M1[M1 types]
    M1 --> M2[M2 reducer]
    M1 --> SIM[E3.1 to E3.2 scheduler and mocks]
    M1 --> EXEC[E3.4 toy executor]
    M2 --> M3[M3 consensus MVP]
    SIM --> M3
    EXEC --> M3
    M3 --> M4[M4 devnet]
    M3 --> M5S[E5.1 order-book spec]
    M4 --> M5[M5 order book]
    M5S --> M5
    M5 --> M6[M6 epochs and timestamps]
    M5 --> W1[W1 trading web app]
    M6 -.-> W1
    M6 --> M7[M7 ADRs and team workflow]
    W1 --> W2[W2 landing]
    M7 --> M8[M8 verified state in the browser]
    W2 --> M8
    M8 --> W3[W3 partial fills]
    W3 --> W4[W4 wallets]
    W4 --> M9[M9 evidence and slashing]
    M9 --> B1[B1 deposits and withdrawals]
    M9 --> M10[M10 token economics]
    M10 --> M11[M11 aggregate signatures]
    M11 --> M12[M12 separate data availability]
    W4 -.-> LEV[Later: leverage]
```

The simulator scheduler and the toy executor depend only on M1 types, so they can
proceed in parallel with the M2 reducer. The order-book specification can start
once M3 fixes the execution interface; its implementation waits for M4. The web
track builds on M5's read API, which M6 does not change; it waits on M6 only for
block times (E6.2) and epoch views (E6.5).

## Next up

In order, the work that unblocks the most:

1. Make the CI workflow a required check on the main branch (repository setting;
   closes E1.1).
2. ~~E2.2 safety rules and durable intents (SAFE-01), the core of crash-safe signing.~~ Done.
3. ~~E2.1 pacemaker view timer and view entry.~~ Done.
4. ~~E2.3 block tree, E2.4 reducer, and E2.5 protocol traces.~~ Done: M2 complete.
5. ~~E3.1 virtual scheduler.~~ Done: `sagittarius-sim`.
6. ~~E3.2 network, journal, and store mocks; seeded clients.~~ Done.
7. ~~E3.3 Byzantine actors and E3.4 toy executor.~~ Done.
8. ~~E3.5 scenarios and assertions, including verified committed-range sync (D-60).~~ Done.
9. ~~E3.6 demo command and generated M3 acceptance report (D-55).~~ Done: M3 complete.
10. ~~E4.1 transport: framing, authenticated peers, bounded queues (D-74 to D-77).~~ Done:
    `sagittarius-network`.
11. ~~E4.2 durable storage: data directory, safety journal, block store, crash tests (D-78 to
    D-81).~~ Done: `sagittarius-storage`.
12. ~~E4.3 sync and recovery: the node runtime, shared range serving, fetch routing, restart
    (D-82 to D-85).~~ Done: `sagittarius-node`.
13. ~~E4.4 mempool, gossip, and submission endpoint (D-86 to D-89).~~ Done: `sagittarius-mempool`
    and the node's HTTP endpoint.
14. ~~E4.5 node binary, configuration, keys, logs and metrics, and the devnet script (D-90 to
    D-93).~~ Done: `sagittarius-node` binary and `scripts/devnet.py`.
15. ~~E4.6 performance baseline (D-94 to D-97).~~ Done: `scripts/bench.py` and
    [`docs/m4-baseline.md`](m4-baseline.md); three targets met, two missed.
16. ~~E4.7 fix the two misses before closing M4 (D-98 to D-101).~~ Done: vote routing to two
    leaders with a QC relay, an incremental state root, and executor checkpoints. Restart met
    its target; crashed-validator liveness did not (D-101's rate assertion was out of reach).
17. ~~E4.8 leader reputation (D-102 to D-105).~~ Done: a down validator is replaced as leader
    once the activity window passes; the baseline meets every target and M4 closes.
18. ~~E4.9 throughput past 4,000 tx/s (D-106 to D-110).~~ Done: one signature check per node,
    checks off the loop, a realistic generator, a per-core target, and a mempool that survives
    overload. 8,000 tx/s needs at least 8 host cores; the 2-core container reaches 4,000.
19. M4 closed on 2026-11-05. Carried forward: the 8,000 tx/s step on an 8-core host (D-109;
    passed on two cores after E5.6),
    CI as a required check (E1.1), and batch signature verification as its own decision
    (taken as D-137 on 2026-11-09).
20. ~~E5.1 order-book specification (D-111 to D-118).~~ Done: [`orderbook.md`](orderbook.md).
21. ~~E5.2 matching engine (D-119 to D-122).~~ Done: `sagittarius-orderbook`, a naive-model
    property test, golden vectors, and about 360,000 actions per second on one core.
22. ~~E5.3 executor integration (D-123 to D-126).~~ Done: the exchange runs on the devnet and
    in the simulator, chosen by genesis; the baseline meets every target on it.
23. ~~E5.4 state root decision (D-127 to D-130).~~ Done: state certificates every ten heights
    and certified checkpoint sync.
24. ~~E5.5 query and indexing (D-131 to D-134).~~ Done: read endpoints and a bounded fill log.
25. ~~E5.6 ZIP-215 signatures and batch verification (D-137, D-139 to D-141).~~ Done: one
    validity rule, batched checks, and the 8,000 tx/s step passing on two cores; one finding open.
26. ~~Findings from E5.6 verification.~~ Done (D-143 to D-145): waiting transactions expire and
    eviction picks its victim from an index, so the baseline's overload row passes again;
    reaping follows the proposal's chain, so a lost proposal no longer leaves gapped receipts;
    `/tx` after a checkpoint restore is specified, and the devnet checks a restarted node only
    above its checkpoint.
27. ~~M5 exit gate review: replay equivalence, conservation, deterministic matching.~~ Done
    (2026-11-10): every criterion met, the recorded negative controls and four new ones
    caught, and the full TLC set passes; see [M5 exit gate](verification.md#m5-exit-gate).
28. ~~M6 planning.~~ Done (2026-11-11): M6 is epics E6.1 to E6.5 below, and the web track
    W1 (frontend) runs beside it.
29. ~~E6.1 specification and TLA+ model of the epoch handoff.~~ Done (2026-11-13):
    D-149 to D-153 and `spec/tla/Epochs.tla`.
30. W1.1 web-track decisions, then W1.2 the TypeScript SDK; in parallel with item 29, owned
    by the frontend side.
31. ~~E6.2 header version 2 with block timestamps.~~ Done (2026-11-13): D-154 to D-160.
    ~~E6.3 set changes in execution.~~ Done (2026-11-13): D-161 to D-164. E6.4 part 1, the
    handoff in consensus and storage, done (2026-11-14): D-165 to D-169. ~~E6.4 part 2,
    sync across epochs and followers.~~ Done (2026-11-22): D-170 to D-172. ~~E6.5 and the
    M6 exit gate.~~ Done (2026-11-22): D-173 to D-175; see the
    [M6 exit gate](verification.md#m6-exit-gate).
32. M7 after the M6 exit gate: ADRs and team workflow (E7.1 to E7.5 below). Its CI work
    absorbs item 1, CI as a required check.
33. ~~Hardening before W1: the findings left open at the M6 gate.~~ Done (2026-11-23):
    a node-level test of a root that differs from its certificate (and the stopped node's
    status now says `halted`); the benchmark measures timed-out views on views made to time
    out and fails a row without samples (D-190, `next_leader` in `/status`); a checkpoint
    more than 1,024 epochs ahead of the asker is not offered (D-171's cap, explicit and
    tested). See [verification](verification.md#hardening-2026-11-23).
34. ~~W1, the trading web app.~~ Done (2026-11-24): W1.1 decided; W1.2's encodings, W1.3's
    proxy and client, W1.4's market screens, W1.5's keys, faucet and order entry, and W1.6's
    end-to-end, accessibility and component tests, the end-to-end suite a required check
    (D-196). See [verification](verification.md#web-end-to-end-accessibility-and-components-w16).
35. ~~W2, the landing page, before M8.~~ Done (2026-11-24): Fathom's landing at `/`, the
    markets at `/markets`, the Deep Ocean & Ice theme, dark by default (D-200, D-201).
36. M8, verified state in the browser, and T1, the public testnet, in parallel: planned
    (2026-11-24), D-197 to D-199 `proposed`. E8.1 done (2026-11-24, D-202, D-203); E8.2
    done (2026-11-24, D-204); E8.3 done (2026-11-25, D-203 accepted); E8.4 done (2026-11-25,
    D-205), with two node fixes its light client found (D-206); E8.5 done (2026-11-25, D-198
    accepted); E8.6 done (2026-11-25, D-197 and D-199 accepted); E8.7 done (2026-11-25,
    D-207): M8 is done.
37. T1, the public testnet, moved to the backlog (2026-11-26): it is decided after the cloud
    services are compared.
38. ~~W3, partial fills on the screens.~~ Done (2026-11-26, D-208): fill progress and fills
    per order, market orders within a slippage bound, sizing from the balance, order history.
39. ~~W4, wallet connection, Ethereum and Solana first.~~ Done (2026-11-27, D-209 to
    D-216): wallet-owned accounts with agent keys, devnet funds until B1, the wallet
    standards reached directly (D-215, refining D-211), version 4 the exchange's default
    (D-216). Leverage is decided after W4, on that foundation, and stays in Later until
    then.
40. After W4, the protocol milestones from Later, in this order (decided 2026-11-26): M9
    accountability (equivocation evidence, stake and slashing), M10 token economics, M11
    aggregate or threshold signatures, M12 separate data availability. Each starts with its
    decisions; tasks are broken down then.
41. M9 started (2026-11-27). E9.1 decided (D-217 to D-219): bonded collateral in a
    genesis-named asset from an operator account, beside D-149's set changes; conflicting
    votes, proposals and state claims are offences; evidence for 14 days of block time,
    unbonding 15; correlated slashing with a 5% floor, burnt; offenders removed for good.
    E9.2 specified (D-220, protocol version 5, vectors). E9.3 done (D-221): version 5
    runs with genesis bonds; nodes catch, persist, gossip and propose evidence; execution
    slashes, burns and removes. E9.4 done (D-222): registration, Bond and Unbond from both
    account kinds, automatic release, reads and proofs of stake verified by the SDK, and a
    version 5 devnet in CI. E9.5 done (D-223, D-224), and M9 with it: the simulator checks every
    honest node's detector against the ground truth over every scenario; TLA+ shows that
    beyond the fault bound a fork needs no same-slot conflict ("amnesia") but leaves a
    third of the power provably culpable by lock violations, recorded in Later; split
    proposals are harmless alone; a fault-injection build double-votes on a version 5
    devnet in CI and is caught, slashed and removed on every node. Next: B1.

---

## M0 — Protocol contract (done)

### E0.1 Protocol specification (SPEC-01) — done

- **E0.1.1 Choose the protocol**
  - [x] Review the HotStuff-2 extended abstract (ePrint 2023/397) and cross-check against HotShot (D-09).
  - [x] Record taken versus derived rules (pipelining, lock timing, pacemaker, weights, entry evidence, leader wait, halting).
- **E0.1.2 Transition table**
  - [x] Per-validator state, messages, transitions T1 to H1.
  - [x] Safety argument for weighted quorums (Lemma 1, Lemma 2, theorem).
  - [x] Liveness argument and timer bound (D-14, D-22).
  - [x] Leader election (D-13) and halting on conflicting QCs (D-23).

### E0.2 Encodings and signed bytes (SPEC-02) — done

- [x] Protocol context = chain ID and protocol version (D-24).
- [x] Vote, timeout, and proposal statements; certificate encoding with a 128-bit signer bitmap (D-25).
- [x] Block header, block ID, payload, and message encodings.
- Golden vectors move to E1.6.

### E0.3 Formal safety check (D-16, D-26) — done

- [x] TLA+ model of the safety-critical rules in `spec/tla/HotStuff2.tla`.
- [x] TLC passes 4 equal validators with 1 Byzantine at views 1 to 6 (68.6 million states).
- [x] TLC passes unequal weights at the fault bound: 3 validators at views 1 to 6, and 4 validators at views 1 to 5.
- [x] Negative controls fail as expected: no lock rule, broken fault bound, and two reachability witnesses.
- [x] `spec/tla/run.sh` reproduces every result with a pinned, checksummed TLC jar.

---

## M1 — Domain types and contracts (done)

Test names for each domain-model row are in the
[M1 coverage map](verification.md#m1-coverage).

### E1.1 Workspace and tooling

Crates: workspace root.

- **E1.1.1 Workspace** — done
  - [x] Cargo workspace, edition 2024, `rust-version = "1.89"` (D-08).
  - [x] Workspace lints: `unsafe_code` forbidden, clippy pedantic.
- **E1.1.2 Continuous integration** — done (`.github/workflows/ci.yml`)
  - [x] Pin the exact toolchain in CI (D-08): Rust 1.89.0.
  - [x] Jobs: `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings`, `cargo test --workspace`.
  - [x] TLA+ in its own workflow, `.github/workflows/tla.yml`: the negative controls
        (`nolock broken witness_commit witness_fork`, seconds) on every change to
        `spec/tla/`, and the full set, about an hour, nightly or on demand.
  - [x] Cache the cargo registry and the TLC jar.
- **E1.1.3 Dependency policy** — done
  - [x] `cargo deny` for licenses, advisories, sources, and duplicate versions (`deny.toml`).
  - [x] `scripts/check_core_deps.py`: `types`, `crypto`, `safety`, `pacemaker`, and
        `consensus` must not depend on I/O, runtime, database, or randomness crates.
        It reads the resolved normal-dependency tree, so dev-dependencies do not
        count; `--self-test` shows it fails on a deliberate violation.

Done when: CI is required on the main branch and the I/O dependency check fails on
a deliberate violation. The check's self-test runs in CI; making the workflow a
required check is a repository setting to apply once the repository is hosted.

### E1.2 Core domain types (TYPE-01) — done

Crate: `sagittarius-types`.

- **E1.2.0 Foundations** — done
  - [x] Canonical codec with decode limits, strict booleans, no trailing bytes (D-11).
  - [x] Counters (`EpochNumber`, `Round`, `Height`, `VotingPower`) and fixed-size byte types.
  - [x] Quorum and weak-quorum thresholds with the verification-table tests.
  - [x] `ValidatorSet`: canonical order, key-derived IDs, size limit 128 (D-15), power lookups, `validator_at_power`.
- **E1.2.1 Protocol identifiers**
  - [x] `ProtocolContext { chain_id, protocol_version }` with codec (D-24).
  - [x] `ChainId`, `BlockId`, `PayloadHash`, `AccountId`, `TxId` newtypes over `Digest` so they cannot be swapped.
  - [x] `SignerBitmap(u128)`: bits beyond the set size rejected, popcount, iteration in index order.
- **E1.2.2 Payload and transactions**
  - [x] `InlinePayload` with byte and count limits (D-18), checked while decoding before any copy.
  - [x] Toy transaction envelope: account ID from the public key, sequential `u64` nonce, signature, no fee (D-17).
  - [x] Raw versus validated types: `Payload`/`InlinePayload`, `Transaction`/`VerifiedTransaction`.

### E1.3 Votes and certificates (CERT-01) — done

Crate: `sagittarius-types`, verifying through the `Verifier` trait that
`sagittarius-crypto` implements (D-27).

- **E1.3.1 Statements and messages**
  - [x] `VoteStatement`, `TimeoutStatement`, `ProposalStatement`, each with its own signing domain.
  - [x] `Vote` and `Timeout` messages with codec.
- **E1.3.2 Quorum certificate**
  - [x] Raw `QuorumCertificate` (epoch, view, block ID, bitmap, proof tag, signatures in bitmap order).
  - [x] `VerifiedQc` constructed only by `CertVerifier`, keeping its context and signer power.
  - [x] Rejections: below quorum by one power unit, signature count different from popcount, unknown proof tag, other epoch or chain ID, wrong block or view.
  - [x] `ParentCertificate::{Genesis, Quorum}`; the genesis certificate verifies only for the genesis block.
- **E1.3.3 Timeout certificate**
  - [x] Raw `TimeoutCertificate` and `VerifiedTc`; below-quorum power and signatures
        over another view rejected. Duplicate senders cannot be expressed: a signer
        is a bitmap bit.
- **E1.3.4 Fixtures**
  - [x] Weighted fixtures: few heavy versus many light validators, exact-quorum and quorum-minus-one sets.
  - [x] Property test: a quorum-power signer set always verifies, a sub-quorum set never does (fake and real keys).

### E1.4 Blocks and consensus messages — done

Crate: `sagittarius-types`.

- **E1.4.1 Block**
  - [x] `BlockHeader` and `block_id` per the encoding section; `Block { header, payload }`.
  - [x] Validation: parent link, height is parent height plus one, justify certifies the parent in the parent's round, round above justify view, payload limits and hash.
- **E1.4.2 Proposal**
  - [x] `Proposal` with optional entry TC; proposer signature over the proposal statement, which binds the block ID.
  - [x] Entry evidence check from V1: `justify.view == v - 1` with no TC, or `entry_tc` is `TC_{v-1}`.
- **E1.4.3 View change and sync messages**
  - [x] `NewView(view, high_qc)`, with `high_qc.view < view`.
  - [x] Sync request (ancestors or committed range, D-29) and response records with bounded counts.
- **E1.4.4 Envelope**
  - [x] One `ConsensusMsg` enum with a tag per message kind and decode limits per kind.

### E1.5 Configuration and genesis — done

Crate: `sagittarius-config`.

- **E1.5.1 Genesis manifest**
  - [x] Canonical binary genesis record (D-28): protocol version, validator entries, timer parameters, limits.
  - [x] `chain_id` = BLAKE3 of the canonical genesis in the protocol-config domain (D-24).
- **E1.5.2 Validation**
  - [x] `Δ > 0`, `base >= 4Δ`, `cap >= base` (D-22); defaults 250 ms, 1 s, 30 s (D-14).
  - [x] Limits are positive and below protocol maxima (D-31); unsupported versions and weak keys rejected.
- **E1.5.3 Local settings**
  - [x] `LocalSettings` (data directory, listen address, log level), never hashed.

### E1.6 Golden vectors — done

Crates: `sagittarius-crypto`, `sagittarius-testkit`.

- [x] Hash domain vectors (empty input, sample input, validator ID).
- [x] Byte vectors for genesis, every signed statement, certificate, block, payload,
      transaction, and message kind, in `crates/testkit/tests/vectors/v0.txt`.
- [x] Ed25519 signature vectors from fixed seeds.
- [x] Leader-election vectors for a fixed weighted set over views 1 to 32.
- [x] `tools/vectors/gen.py`, an independent Python implementation (`blake3`, `pynacl`),
      reproduces the file; CI diffs its output against the checked-in copy.

### E1.7 Interfaces and mocks — done

Crates: `sagittarius-types` (traits), `sagittarius-testkit` (test support).

- [x] `Signer`, `Verifier`, `Hasher` traits; production Ed25519 and BLAKE3 adapters in `sagittarius-crypto`.
- [x] Deterministic test keys and a weighted network builder, marked non-production.
- [x] `Executor`, `SafetyJournal`, `BlockStore` traits with in-memory mocks; the
      journal mock injects failures before and after the durable write.
- [x] Correlation IDs: `FetchId`, `RequestId`, `TimerId`, `IntentId`, `CommitId`, `EffectId`, `JournalSequence`.
- The `Input` and `Effect` enums moved to E2.4.1: `SignIntent` and `DurableIntent`
  need safety types whose constructors are private to the M2 safety crate.

---

## M2 — Deterministic consensus and safety journal (done)

### E2.1 Pacemaker (part of CORE-01) — done

Crate: `sagittarius-pacemaker`. Depends on `sagittarius-types` only; the
leader schedule is injected through `LeaderSchedule` (D-32). Tests are listed
in the [M2 coverage map](verification.md#m2-coverage).

- **E2.1.1 View timer** — done (`timer.rs`)
  - [x] `d_0 = base`, `d_{j+1} = min(d_j * 3/2, cap)` in integer arithmetic; `k = current_view - high_qc.view - 1`.
  - [x] Huge `k` saturates at the cap without looping or overflow.
- **E2.1.2 View entry (E1)** — done
  - [x] Enter on `Qc(v-1)` or `Tc(v-1)` evidence only; views are monotonic.
  - [x] Timer generations so a stale expiry after cancellation is ignored: every
        armed timer gets a fresh `TimerId`; exhausting them stops the pacemaker (D-32).
- **E2.1.3 Leader wait (P1, P1a, P1b)** — done
  - [x] Wait `max(2Δ, d_k / 3)` after entry by TC; propose at once on a previous-view QC.
  - [x] Recompute the deadline when `high_qc` rises; propose at once if it has passed.
        Elapsed time comes from a ladder of timers, not a clock (D-33).
- **E2.1.4 Timeouts (O1, O2, T2)** — done
  - [x] Own timeout on expiry; join at weak-quorum power; form TC at quorum power
        (`CertVerifier::assemble_tc` in `sagittarius-types`).
  - [x] Retransmission timer at the view timer interval (D-34).
  - [x] Timeout buffer bounded to two entries per validator (D-35).

Done when: the "Rounds/timers" and "HotStuff-2 view change" rows of the
verification matrix pass. Met for the pacemaker's share of both rows; the lock
half of the withheld-QC case is E2.2, and the reducer wiring (feeding
certificates, own timeouts, and `NewView` into the pacemaker) is E2.4.

### E2.2 Safety rules and journal (SAFE-01) — done

Crate: `sagittarius-safety`. Depends on `sagittarius-types` only. Tests are
listed in the [M2 coverage map](verification.md#m2-coverage); design choices
are D-36 to D-39.

- **E2.2.1 Vote authorization (V2)** — done
  - [x] Rule: not halted, current view, `v > last_voted_view`, `justify.view >= locked_qc.view`.
  - [x] Update: `last_voted_view := v`, `locked_qc := justify`, never moving the lock backwards.
  - [x] A justify and lock in the same view for different blocks return H1 evidence instead of a vote.
- **E2.2.2 Proposal and timeout authorization (P2, O1)** — done
  - [x] `last_proposed_view` and timeout updates as intents; only the round's proposer signs.
- **E2.2.3 Durable intents** — done
  - [x] Reserve exact signable bytes and the next safety state in a pending intent.
  - [x] Sign only after the matching journal acknowledgment; release only after the matching
        signature, which is verified against the node's key and the durable statement (D-39).
  - [x] An in-memory reservation blocks concurrent authorization while persistence is pending;
        non-conflicting intents stack, at most `MAX_PENDING` = 8 in flight (D-37).
  - [x] Out-of-order or non-increasing acknowledgments and any write failure stop signing until restart.
- **E2.2.4 Recovery and halting (H1)** — done
  - [x] Recovery restores the exact pending intent; a retry never signs a different block (D-38).
  - [x] Halt flag and evidence persisted atomically; survives restart.
  - [x] Records are versioned snapshots with a canonical encoding; recovery re-verifies every
        certificate and rejects lost or rewritten records (D-36).
- **E2.2.5 Crash model** — done
  - [x] `MemoryJournal` needed no change: `BeforeWrite`, `AfterWrite`, and `restart()` already
        separate volatile from acknowledged records. Tests store records as encoded bytes.
  - [x] Crash at each signing boundary: before persist, write lost, written but not acknowledged,
        acknowledged but not signed, signed but not delivered, released but not sent, sent.

Done when: crash and retry tests at every boundary show no conflicting signature, and concurrent
inputs cannot authorize two votes. Met: `safety/recovery` (every boundary, votes and proposals)
and `safety/crash_model` (generated runs with crashes, faults, and reordering). Negative controls:
ten deliberate rule breakages in `rules.rs` each fail the suite.

### E2.3 Block tree — done

Crate: `sagittarius-consensus` (`BlockTree`). Depends on `types` and `safety`.
Tests are listed in the [M2 coverage map](verification.md#m2-coverage); design
choices are D-40 to D-43.

- [x] Insert validated blocks; ancestry queries; conflict detection against the committed tip.
      Blocks enter only as leader-signed proposals or as wanted fetches (D-40); a block that
      cannot extend the committed tip is refused and never fetched (D-42).
- [x] Buffer blocks with missing ancestors and emit bounded fetch effects: orphans need a
      `justify` that certifies their parent; pool, fetches in flight, and blocks per round are
      bounded; failed fetches requeue (D-41).
- [x] QC index and `high_qc` tracking (T1); two QCs for one view and different blocks return
      H1 evidence, identical ones do not.
- [x] Pruning that keeps lock and sync dependencies: the committed chain from the retention
      height (lowered to any kept block) and every descendant of the tip (D-43).
- [x] `types`: `SignedProposal` and `BlockValidator::verify_proposal_signature` /
      `validate_signed_proposal`, so a proposal's signature is checked before its parent is
      known, once.

### E2.4 Consensus reducer (CORE-01) — done

Crate: `sagittarius-consensus` (`Engine`, `ConsensusState`, `Input`, `Effect`).
Depends on `types`, `safety`, and `pacemaker`. Tests are listed in the
[M2 coverage map](verification.md#m2-coverage); design choices are D-44 to D-47.

- **E2.4.1 Reducer skeleton** — done
  - [x] `Input` and `Effect` enums carrying the M1 correlation IDs (moved from E1.7).
        Messages arrive decoded with their sender and are verified in the reducer (D-44).
  - [x] `transition(state, input) -> (state, effects)` with no I/O, clock, or randomness
        (`Engine::transition`, and `Engine::step` in place).
  - [x] Stable effect order: each input runs to completion; effects are emitted in the
        transition table's order.
- **E2.4.2 Transitions** — done
  - [x] Proposal handling V1, vote collection Q1, NewView N1. The next leader collects votes
        for a window of views and forms the QC with `CertVerifier::assemble_qc` (D-45).
  - [x] Proposal construction P2: payload request, parent = `high_qc` block, entry TC when needed;
        waits for the `high_qc` block if it is still being fetched.
  - [x] Commit check C1: two-chain rule, finality in height order, waiting on missing ancestors.
        C1 runs on every block that becomes both stored and certified (D-46).
  - [x] Halt H1 on conflicting QCs or a non-extending commit; sync requests are still answered.
  - [x] Restart from the safety journal and the finality tip; a resumed vote or timeout is
        released, a resumed proposal is dropped (D-47).
- **E2.4.3 Finality output** — done
  - [x] `PersistFinality` then `ApplyCommitted`; duplicate finality ignored; batches apply strictly
        in order. `FinalityRecord` carries the blocks and both certificates of the commit rule.

### E2.5 Protocol trace tests — done

Tests: `crates/consensus/tests/traces.rs`, listed in the [M2 coverage map](verification.md#m2-coverage).

- [x] For every lock-updating or committing transition, a positive multi-view trace and a near-miss negative trace taken from the protocol, not from the code's own predicate.
      V2 lock (across a view change; justify one below the lock refused, equal accepted; an observed
      QC raises `high_qc` but not the lock), C1 (consecutive certificates commit ancestors in height
      order; a child two views later does not; commits wait for missing ancestors), and H1 (a
      conflicting commit halts, a certified fork that commits nothing does not; duplicate QCs with
      other signers do not).
- [x] Replay the TLC counterexample from `nolock.cfg` as a reducer trace; V2 must refuse the vote that breaks the lock.
      TLC 1.7.4 reproduces the 8-step trace; three honest reducers replay it with every certificate
      assembled from what they actually signed. Step 6 is refused and `QC_3` cannot form.
- [x] Determinism: identical input sequences give identical effects
      (`consensus/reducer::identical_inputs_give_identical_effects`; also per crate).
- [x] Duplicate and reordered inputs never double-vote or double-apply
      (`consensus/reducer::duplicated_and_reordered_delivery_never_double_votes_or_double_applies`,
      `duplicate_inputs_neither_vote_nor_apply_twice`).

Done when: the M2 exit gate in the implementation plan passes. Met; evidence in the
[M2 coverage map](verification.md#m2-coverage). CI on the pinned 1.89.0 toolchain is the final check.

---

## M3 — Adversarial simulator: consensus MVP (done)

Design decisions for M3: D-48 to D-73.

### E3.1 Virtual scheduler (SIM-01) — done

Crate: `sagittarius-sim` (new). The generic core depends on M1 only (a `SimNode`
trait over `types`); the `scenarios` module adapts the M2 reducer (D-48).

- [x] Event queue keyed by `(virtual_time, insertion_sequence)`.
- [x] Seeded schedule generator outside consensus; event budget (in-house PRNG, D-56).
- [x] Trace recording (seed, events, state and effect digests) and exact replay: a BLAKE3
      digest chain per event; replay reports the first divergent event (D-51).
- [x] Regression fixtures in `crates/sim/regressions/`, replayed by `cargo test` with a pinned trace head.
- Minimizing failing traces moves to E3.5: it shrinks fault programs, which arrive with E3.2 and E3.3.
- [x] Optimized third-party crates in the dev profile (D-54): the workspace suite runs about 46× faster.

### E3.2 Network, journal, and store mocks — done

- [x] Network mock with loss, delay, duplication, reordering, partitions, and a GST switch with delay bound Δ
      (after GST: delay in `[1, δ]`, `δ ≤ Δ`, no loss; D-50). Fault programs are phase timelines in
      fixtures (D-59).
- [x] Seeded clients and per-node transaction queues feeding `RequestBatch` (D-53). The transaction
      body is a placeholder until E3.4 defines the D-52 `Put`/`Delete` encoding.
- [x] Crashable journal and block store wired into node restarts (D-57).
- [x] Bounded queues with explicit overflow behavior: per-sender lanes and full-queue rejection (D-58).

Finding for E3.5: a node that falls more than `max_sync_blocks` (64) finalized blocks behind
never catches up. The reducer fetches only ancestors, and peers prune their trees to that
window, so the node keeps a vote out of every quorum. The reducer can serve `SyncKind::Committed`
but never requests it. Catch-up from the store is planned for E4.3; the "lagging recovery"
scenario needs either that pulled into M3 or a lag bound below the window. Resolved by D-60:
verified committed-range sync moves into M3 (E3.5 below).

### E3.3 Byzantine actors — done

Twins for equivocation, effect filters on real reducers for everything else (D-49).

- [x] Equivocating proposer (Twins); split proposals to different peers (`split=`).
- [x] Withholding votes, QCs, and payloads (`withhold=`; payloads are inline, so withholding one
      means withholding its proposal); revealing a QC late, the leader-wait attack (`delay=`).
- [x] Replaying old messages (`replay=`) and sending malformed data (`corrupt=`).
- [x] Signing only with compromised keys: forged votes (`impersonate`) are rejected, and every honest
      signature in a committed QC is re-verified (D-63).
- Programs and Twins are declared in fixtures (D-64).

### E3.4 Toy executor (EXEC-01) — done

Crate: `sagittarius-execution` (new). Depends on M1 only.

- [x] Key-value state applying the D-17 transaction envelope; stale and gapped nonces rejected with receipts.
      Body: canonical `Put`/`Delete` operations on sender-scoped keys (D-52, D-61).
- [x] Local state root and receipts (not certified, D-19); golden vectors from the Python generator.
- [x] Commit cursor: idempotent replay; a different block at an applied height is fatal.
- [x] Wired into the simulator: every node executes, the reducer receives `ExecutionApplied`, and
      state roots must match at equal heights. Clients send real bodies (D-62).

### E3.5 Scenarios and assertions — done

- [x] Per-event assertions (`scenarios::Monitor`): prefix-compatible commits, one authorized block per
      honest slot, equal roots at equal heights, cursors never regress, no forged attribution, no
      halt, and after GST no honest leader's proposal refused for the lock.
- [x] Scenarios from the verification strategy, in `scenarios::catalog`: healthy, faulty leader, delayed QC, isolated minority, no-quorum split, partition healing, repeated view changes, lagging recovery, crashes at each boundary, competing forks, duplicate traffic, payload withholding, unequal stake, resource floods (`flood=`).
- [x] The two-phase livelessness schedule (`lock-split`, and `twins-livelessness` with Twins): a
      Byzantine leader shows its proposal, and so its QC, to one honest node only. Without D-69 the
      chain never commits again; with it, it does, and no honest leader is refused for the lock.
- [x] Minimize failing traces (`sagittarius_sim::minimize`): shrinks the fault program and schedule;
      the beyond-the-bound fork is saved minimized as a regression fixture.
- [x] Verified committed-range sync (D-60, D-65 to D-68): a node hundreds of blocks behind catches up,
      also when a peer withholds sync and the network loses messages.
- [x] Liveness: progress within the derived bound after GST (D-50): `(1 + K) · (cap + 2Δ)`, `K` for
      a 10⁻⁹ chance of no three consecutive honest leaders, from the stake that is honest and up.
- [x] Configurations: 4 equal with 1 faulty, 7 with 2 faulty, unequal weights within the bound; a separate experiment beyond the bound (it forks).
- Found and fixed: honest nodes split across views by a QC only some received (D-69).

### E3.6 MVP demonstration (MVP-01) — done

- [x] Repeatable demo command and saved fault traces: `cargo run -p sagittarius-sim --release -- all` (D-55).
      Also `list`, `run NAME [--seed N] [--save PATH]`, `replay PATH`, `sweep NAME --seeds N`, and
      `minimize PATH`; argument parsing uses `std` only.
- [x] M3 acceptance report listing each scenario, its seed, and its result, generated as
      [`docs/m3-acceptance.md`](m3-acceptance.md). It contains no clock or host data; CI regenerates
      it and fails if the checked-in copy differs.
- [x] A sweep of 25 seeds for every asserted scenario (450 runs) meets every expectation.

Done when: the M3 exit gate passes. This is the consensus MVP; it is not a deployable blockchain.

---

## M4 — Durable multi-process devnet

Design decisions for M4: D-74 onward (E4.1: D-74 to D-77; E4.2: D-78 to D-81; E4.3: D-82 to D-85; E4.4: D-86 to D-89; E4.5: D-90 to D-93; E4.6: D-94 to D-97; E4.7: D-98 to D-101; E4.8: D-102 to D-105; E4.9: D-106 to D-110).

### E4.1 Transport (done)

Crate: `sagittarius-network` (new). Runtime: Tokio (D-74); core crates stay free of it.

- [x] Length-framed messages with per-kind size limits (D-76): `u32` length plus one canonical
      `ConsensusMsg`; the cap for the message tag is checked from the first five bytes, before
      the body is buffered. Sync responses are capped at `max(16 MiB, two maximal blocks plus a
      QC)`; the reducer and the simulator's storage return fewer blocks to fit.
- [x] Authenticated peers (D-75): Noise `XX_25519_ChaChaPoly_BLAKE2s` with the protocol
      context in the prologue; each side proves its validator by a consensus-key signature
      over `context ‖ Noise static key` under the new `NetworkIdentity` domain. Golden vectors
      from the Python generator.
- [x] Bounded per-peer queues and backpressure (D-77): outbound queues that outlive sessions
      (tail drop, counted); per-peer inbound lanes, so a full lane pauses only that peer's
      reader; dials with capped exponential backoff and jitter; the lower ID dials.
- [x] Retransmission matching the simulator's delivery assumptions (D-77): queued frames go
      out on reconnect; frames on a dying socket are lost, as before GST in the simulator, and
      timeouts, D-69, and range sync recover. No acknowledgments.

### E4.2 Durable storage (done)

Crate: `sagittarius-storage` (new). Engine: `redb` 4 for blocks; the journal is our own file.

- [x] Data directory (D-78): an exclusive OS lock and a manifest naming the chain and format;
      another process, chain, or format is refused. The manifest is written by write, sync,
      rename, sync directory.
- [x] Safety journal with fsync ordering and checksummed records; write failure halts signing
      (D-79): CRC-32C frames with a header checksum, synced before acknowledgment; a torn last
      frame is cut, corrupt history refuses to open; any write or sync error is final;
      compaction to the last record by write, sync, rename. Frame and manifest bytes are golden
      vectors from the Python generator.
- [x] Block store and committed ledger with atomic finality (D-78, D-80): `BlockDb` implements
      `BlockStore`; each finality batch is one durable transaction, other writes are not forced.
      Finalized blocks are read back by anchored validation (`BlockValidator::validate_anchored`)
      up to their batch's commit proof; pending blocks are revalidated in full on open;
      `BlockDb::range` serves a finalized range with its proof for two QC checks.
- [x] Kill-the-process tests around every write and signing step (D-81): a child process aborts
      at each of 64 crash points of a voting and finalizing workload, then restarts; plus seeded
      power cuts, failed syncs and writes, and bit flips on faulty disks.

### E4.3 Sync and recovery (done)

Crate: `sagittarius-node` (new; library now, binary in E4.5).

- [x] Node runtime (D-82): one reducer on a Tokio task; effects executed over the transport, the
      journal, the block store, the toy executor, and timers; proposals carry empty payloads until
      E4.4.
- [x] Incremental sync from genesis or the node's finalized tip; untrusted responses verified
      (D-83, D-84): committed ranges served by one pure function over `BlockStore`
      (`serve_committed`), shared with the simulator (the M3 report is unchanged), with the
      durable store answering `finalized_range` in one anchored read; fetches go to a connected
      peer chosen by fetch ID, only the asked peer's answer reaches the reducer, and fetches fail
      after 4Δ. Every block and certificate in a response is verified by the reducer (D-60).
      Checkpoint sync from a known height waits for certified state roots (M5).
- [x] Restart recovery to the correct tip and lock (D-85): data-directory lock, journal recovery,
      store tip checked against its proof, executor replay through anchored ranges, reducer rooted
      at the store's tip. Nodes keep every finalized block.

### E4.4 Mempool and submission (done)

Crate: `sagittarius-mempool` (new, core: no I/O, no clock; D-89).

- [x] Bounded admission, deduplication, per-sender nonce eligibility, eviction (D-86): size and
      signature checks, a 64-nonce window from the committed nonce, first seen wins per sender and
      nonce; round-robin reaping of contiguous runs; in-flight holds for reaped transactions and
      for those seen in proposals, expiring after 8 views; 10,000 transactions / 64 MiB / 64 per
      sender, evicting the largest sender's highest nonce; commits clear lanes. The mempool is
      volatile.
- [x] Dissemination (D-87): client transactions are gossiped once to every validator in a new
      `Transactions` message (tag 0x07, payload encoding and cap, golden vector).
- [x] Transaction submission endpoint for the devnet (D-88): `axum` on localhost by default;
      `POST /tx`, `GET /tx/{id}` with receipts from a bounded index, `GET /status`.

### E4.5 Node binary and operations (done)

- [x] `sagittarius-node` wiring reducer, adapters, and timers; key handling separate from
      simulation keys (D-90, D-91): `keygen`, `genesis`, `tx`, and `run --config node.toml`; the
      genesis file is the canonical bytes in hex; key files are 0600 hex, refused if readable by
      others or if they are test seeds; SIGTERM or Ctrl-C stops the node cleanly.
- [x] Structured logs and metrics (view, commits, timeouts, queue depth) (D-92): `tracing` JSON or
      text logs; Prometheus text at `GET /metrics`; `GET /block/{height}` for finalized block IDs.
- [x] Local four-validator devnet script with a kill and restart (D-93): `scripts/devnet.py`,
      run by CI.

### E4.6 Performance baseline (D-20) (done)

- [x] Define workload, hardware, and topology; then set targets (D-94 to D-96): four validator
      processes on one host over loopback, default timing; open-loop `sagittarius-node load`
      through `POST /txs`; targets fixed before measuring.
- [x] Measure proposal-to-finality, submission-to-receipt, throughput, view-change and catch-up
      duration, with p50, p95, and p99 (D-97): exact node samples at `GET /samples`;
      `scripts/bench.py` writes [`docs/m4-baseline.md`](m4-baseline.md); CI runs a smoke version.

Result on a 2-core container: sustained 3,863 tx/s (submission-to-receipt p99 1.4 s),
proposal-to-finality p99 674 ms: met. With one of four validators killed, finality fell from
about 20 to under 0.3 blocks/s and timed-out views reached 17 s at p99; a restart replayed 7,389
blocks in 25 s: missed.

### E4.7 Fix the baseline misses (done)

- [x] Crashed-validator liveness, first step (D-98): votes for `v` go to the leaders of `v + 1`
      and `v + 2`, and the second relays the QC after Δ in a `NewView`; the D-70 bound counts the
      `H H H` or `H H F H` leader patterns. Finality with one of four down rose from under 0.3 to
      about 1 block/s on the node, not enough: a down leader still costs a full timeout per view
      it holds (D-101's half-the-healthy-rate assertion measured 15 to 28%).
- [x] Execution cost (D-99): an LtHash16 multiset hash over entries and nonces, updated per
      change; golden vectors from the Python generator.
- [x] Restart cost (D-100): executor snapshots every 1,000 finalized blocks in the block store
      (newest two), restored on boot after checking the block and the root; replay only above it.
- [x] Rerun the baseline: throughput, finality and restart met; one validator down still missed,
      which E4.8 fixed.

### E4.8 Leader reputation (done)

- [x] Two schedules (D-102): on track, the leader follows from the chain under `QC_{v-1}`;
      after a timeout certificate, the D-13 leader, with a backup that proposes if it has not.
      Votes also go to the block's proposer, which relays the QC.
- [x] Activity (D-103): signers of the `justify` QCs of the last 10 blocks; full QCs, and a wait of
      at most Δ for a live validator at the edge of the window; root activity rebuilt on restart.
- [x] Selection (D-104): active validators keep their D-13 views; only views of inactive ones go
      to the D-13 sample among the active, leaving out the parent's proposer.
- [x] Verification (D-105): bound `(1 + W + K) · (cap + 2Δ)`; golden vectors for the sample among
      a subset; scenarios `crashed-validator` (82% of the healthy rate, at least 50% asserted),
      `slow-validator` and `dropped-votes`; reducer tests for replacement and the backup;
      re-pinned traces and a re-minimized fork fixture; baseline rerun with every target met.

Done when: the M4 exit gate passes and the baseline report states its conditions. Met.

### E4.9 Throughput past 4,000 tx/s (done)

The 8,000 tx/s step failed on the 2-core container. Profiling: 85% of a validator's CPU in
Ed25519 checks, every transaction checked twice per node; and the generator stalled accounts on
the first refusal, while full mempools filled with transactions stranded behind nonce gaps.

- [x] One signature check per node (D-106): a shared, bounded verifier memory for the mempool
      and the executor, with parsed public keys kept.
- [x] Checks off the consensus loop (D-107): HTTP, gossip and proposal transactions are checked
      on the blocking pool first.
- [x] Workload (D-108): accounts scale with the rate, one validator per account in order, and
      retryable refusals are resent.
- [x] Target per host core (D-109): 2,000 tx/s per core, up to 8,000 tx/s; the container (2
      cores) passes its 4,000 tx/s step. 8,000 tx/s is to be judged on an 8-core host.
- [x] Mempool overload (D-110): ready transactions are never evicted, refusals that need no
      signature come first, and the baseline requires recovery after an overload step.

Done when: the baseline meets the per-core target and recovers from overload. Met on the
container; the 8,000 tx/s step itself is still to be run on an 8-core host.

---

## M5 — Spot order-book core (D-21) (done)

### E5.1 Specification (done)

Decisions D-111 to D-118; the specification is [`orderbook.md`](orderbook.md).

- [x] Accounts, assets, and deposits for the devnet: genesis balances, a faucet key for `Mint`,
      `Transfer` between accounts, conservation of supply (D-116); markets fixed in genesis (D-117).
- [x] Fixed-point prices and quantities with defined rounding: `u64` ticks and lots, exact notional
      through a per-lot tick value, fees the only rounding, up (D-111).
- [x] Order types: GTC limit, IOC, post-only, cancel; price-time priority keyed by
      `(height, transaction_index, operation_index)`, which is also the order ID (D-113); phases
      inside a block: cancels, then post-only, then takers (D-112).
- [x] Partial fills, self-trade policy (cancel resting, D-114), maker and taker fees replacing the
      no-fee rule of D-17 (D-115), deterministic rejection reasons, collateral and caps (D-118).

### E5.2 Matching engine (done)

Crate: `sagittarius-orderbook` (new, core: no I/O, no clock; D-119). Decisions D-119 to D-122.

- [x] Book data structure with deterministic iteration (no unordered maps on the result path):
      an ordered map per side keyed by `(price rank, order ID)`, an order index, and depth totals
      per price (D-120).
- [x] Matching, balances, and fee accounting: the D-112 phases, price-time priority at the
      resting price, self-trade cancels, IOC and post-only, the match limit and caps, exact locks,
      maker and taker fees to the fee account; mint, transfer and cancel; nonces, state elements,
      a per-block accumulator commit, and the version 2 snapshot with every invariant checked on
      load.
- [x] Property tests: random blocks through the engine and a naive model must agree on every
      result and on the canonical state, with conservation, exact locks, priority, an uncrossed
      book and the accumulator checked after every block (D-121); four injected bugs (fee
      rounding, phase order, bid priority, the match limit) each fail it.
- [x] Golden vectors from the Python generator for the encodings, state elements and a block
      worked by hand (`crates/orderbook/tests/vectors/orderbook.txt`).
- [x] Throughput (D-122): about 360,000 actions per second on one core of the 2-core container
      against a 10,000-order book, accumulator included (target 100,000).

### E5.3 Executor integration (done)

Decisions D-123 to D-126.

- [x] Implement `Executor` for the order book; consensus crates unchanged: `ExchangeExecutor`
      (D-61 admission, the D-112 phases, D-124 receipts, the LtHash16 root, checkpoints), chosen by
      a protocol version 1 genesis application section (D-123) through `AppExecutor` in the node
      and the simulator.
- [x] Replay finalized history to rebuild the same book and balances: executor tests (snapshot
      restore continues exactly like replay), a node restart from a checkpoint, and replay of every
      node's store to the same root and book.
- [x] Agreement across nodes in the simulator and on the devnet: four exchange scenarios in the
      M3 report (healthy, crashes, lagging recovery, Byzantine leader) with equal roots and the
      engine invariants after every block; `scripts/devnet.py` runs the exchange by default.
- [x] Baseline on the exchange (D-125): every target met on the 2-core container (3,953 tx/s;
      inclusion p99 228 ms; finality p99 67 ms; catch-up 1,045 blocks in 8.44 s).

### E5.4 State root decision (D-19 follow-up) (done)

Decisions D-127 to D-130.

- [x] Choose pre-vote execution or a lagged, indexed root before any state-proof API: neither
      changes consensus; validators sign separate state certificates over the root of every tenth
      height (D-127, D-128), commitment version 1 = the `LtHash16` root (D-129). A node whose root
      differs from a certificate stops.
- [x] Protocol and verification evidence: a `StateSignature` domain and message tags 8 to 10 (no
      version bump: blocks and votes are unchanged); golden vectors for the statement, vote,
      certificate and messages; certifier, store and offer-check tests; node tests for identical
      certificates and certified checkpoint sync; the exchange scenarios certify under faults.
- [x] Certified checkpoint sync (D-130): a node far behind restarts from a peer's certified
      checkpoint and range-syncs only the rest.

### E5.5 Query and indexing (done)

Decisions D-131 to D-134.

- [x] Read APIs for books, orders, and balances, outside consensus: `/markets`, `/book`,
      `/order`, `/account` (balances, nonce, orders, trades) and `/trades` on the node's HTTP API,
      answered by the event loop, bounded, stamped with height, state root and certified height.
- [x] Recent fills in memory (10,000 per market, 1,000 per account) with chain-position cursors for
      polling, rebuilt by start-up replay; an owner index in the engine for account orders.

Done when: the M5 exit gate passes.

### E5.6 ZIP-215 signatures and batch verification (done)

Decisions D-137, D-139 to D-141.

- [x] One Ed25519 validity rule, ZIP-215, for transactions and consensus messages; small-order
      public keys rejected by a separate check; golden vectors for the accepted and refused edges:
      72 cases whose verdicts an independent Python verifier computes (`tools/vectors/gen.py`).
- [x] Batch verification of cache misses in mempool batches and block payloads, falling back to
      single checks to name the bad signature; the D-106 cache unchanged. Certificates batch too
      (D-141). A batch costs about 23 µs per signature against 53 µs single (2.25×).
- [x] Throughput re-measured against D-109: the 8,000 tx/s step (the D-109 maximum) now passes on
      the 2-core container (7,827 to 8,014 tx/s, inclusion p99 0.66 to 1.77 s), up from 4,000.
- [x] Finding: with 8,000 passing, the ladder's overload step is now 16,000 tx/s, and the
      4,000 tx/s step after it missed its inclusion target (p99 2.8 to 3.5 s): every pool stayed
      full of transactions waiting behind nonce gaps that never fill. Fixed by D-143 (p99 213 ms);
      the review's two other findings by D-144 and D-145.
- [x] Audit (2026-11-10): the batch equation's soundness argument holds (cofactored sum of the
      single equations; 128-bit coefficients bound to every key, digest and signature; one
      coefficient per key is a regrouping). Ten deliberate defects in the batch, cache and key
      checks are now each caught: three survived before (equal coefficients, coefficients not
      bound to the signatures, a non-canonical `s` accepted by the batch), now caught by new
      tests. Keys with a small-order component added to the independent vectors (66 to 72
      cases). Found and fixed: proposals' transactions were checked before the proposal was
      (D-146), and gossip with bad signatures was not attributed (D-146); the worst-case batch
      cost is stated (D-147). The baseline still meets every target. Also from the audit: `/tx`
      kept the newest copy's receipt for an ID (IDs exclude the signature), so a later stale copy
      replaced `applied`; it now keeps the copy that took effect and ignores bad signatures
      (D-148).

Done when: single and batch checks agree on every vector and a property test, and the baseline
still meets its targets. Both hold (every baseline target met, 2026-11-10).

---

## M6 — Epoch reconfiguration and block timestamps (D-135, D-138)

A validator-set change becomes an on-chain transaction that takes effect at an epoch
boundary: the outgoing set finalizes the boundary block, and the incoming set starts
the next epoch at view 0, justified by that commit (D-135). Blocks carry the
proposer's time (D-138). Owner: protocol and backend.

Required cases carried in from the verification review (2026-11-10), which M6 cannot
close without:

- [x] Cross-epoch replay under each epoch's own set: a vote, timeout, proposal, state vote
      or certificate signed in one epoch does not verify in another epoch with a different
      validator set. (Signatures over another epoch's statements inside a certificate that
      claims this epoch are already refused: `testkit/certs::signatures_over_another_epoch_do_not_certify_this_one`.)
      Done (2026-11-22): `testkit/handoff::nothing_signed_in_one_epoch_verifies_under_another_set`.
- [x] Live membership change rejected: a validator-set change that is not finalized by the
      outgoing set, or that arrives other than as the specified set-change transaction, is
      rejected. Done (2026-11-22): only a quorum-signed set-change entry changes the set
      (D-149, D-162), and nodes check submitted and gossiped entries the same way (D-173).

### E6.1 Specification and TLA+ model of the handoff

- [x] Decide who may submit a set change and how the boundary is chosen: a quorum of the
      outgoing set (D-149), fixed-length epochs (D-150).
- [x] Specify the set-change transaction (encoding, domain, validity: D-142 canonical keys,
      non-empty set, weights, D-15 size limit), the epoch record (number, set, set hash, first
      height), the boundary block, and how the incoming set's view 0 is justified.
- [x] Specify what crosses the boundary: certificates and state certificates by epoch, the
      leader schedule per epoch (D-13 already hashes the set), reputation reset, safety journal
      records, range sync and checkpoint sync proofs that chain epoch changes.
- [x] Extend `spec/tla/` with two epochs and a set change; `Safety` across the boundary; negative
      controls for an incoming set starting without the boundary commit and an outgoing set
      certifying past it.
- [x] ~~Golden vectors for the set-change transaction and the epoch record.~~ Moved to E6.2,
      where their Rust encodings land.

Done when: the handoff passes TLC with its negative controls caught, and the specification
answers every question the later epics need. Done (2026-11-13): the
[epochs section](protocol.md#epochs-and-reconfiguration) of the protocol, D-149 to D-153,
and `spec/tla/Epochs.tla` (593,235 states; both negative controls caught).

### E6.2 Header version 2: block timestamps

- [x] Golden vectors (`tools/vectors/gen.py`, `crates/testkit/tests/vectors/v2.txt`, 24
      entries) for the version 2 genesis and header, the payload entry kinds, the set change
      and its statement, the epoch records and the boundary state claim.
- [x] Protocol version 2 header with the proposer's time in milliseconds: above the parent's,
      and no vote for a block more than `MAX_CLOCK_AHEAD` (500 ms) ahead of the local clock;
      clock readings arrive with the messages and batches that use them, so the reducer
      stays pure (D-138, D-154 to D-156).
- [x] Golden vectors and one-encoding tests for the new header; version 0 and 1 chains keep
      their bytes and still decode (`testkit/tests/versions.rs`).
- [x] Block times in reads: fills, `/trades` and `/tx` carry their block's time (W1 shows it).
- [x] Tagged payload entries (D-157), the boundary state claim (D-159), and version 2 as an
      opt-in genesis option (D-158): `genesis --protocol-version 2`, `devnet.py
      --protocol-version 2`.

Done when: traces show refused future timestamps and accepted ones, and the simulator runs
with skewed clocks inside the bound. Done (2026-11-13): `consensus/tests/timestamps.rs`,
the `clock-skew` scenario (one clock 5 s ahead, two 700 ms apart) and the simulator's own
check that no vote is signed for a block beyond its node's clock bound; D-154 to D-160.

### E6.3 Validator-set changes in execution

- [x] The set-change transaction executes in a system section of state covered by the state
      root, for both applications, and queues the new set for the next boundary (D-161;
      snapshots D-164).
- [x] Refusals: not authorized, invalid set, or a change already pending (the second
      required case above), each with its own receipt (D-162), keys under D-142 (D-163).

Done (2026-11-13): `testkit/tests/epochs.rs` (both applications, weighted quorum, every
refusal, the boundary claim and the takeover at the next epoch, snapshots), and the
independent Python generator agrees on the receipts, the system elements, the state root
and the snapshot after a set change. Submitting set changes to a node (an endpoint, gossip,
the block builder, and a tool to collect signatures) is not in any epic yet; see Next up 31.
Done in E6.5 (D-173).

### E6.4 Consensus, sync and storage across epochs

- [x] Each epoch's certificates, votes, timeouts, proposals and state votes verify only under
      that epoch's set (the first required case above; D-165, D-166).
- [x] The reducer ends an epoch at the boundary commit and starts the next at view 0; the
      pacemaker, reputation and vote buffers reset; the safety journal records the epoch
      (D-165 to D-169).
- [x] Range sync and certified checkpoint sync across one or more epoch changes: range
      sync for validators (part 1), followers pulling committed ranges across boundaries
      (D-172), and checkpoint offers proving every later epoch's set (D-171); transport
      membership for nodes outside the set (D-170).
- [x] Crash points through the handoff: a node killed at each one restarts in the right epoch.

Part 1 done (2026-11-14): `testkit/tests/handoff.rs` (the `EpochStart` codec and pinning,
certificates that do not cross epochs, empty suffix blocks, bridged commit proofs),
`safety/tests/epochs.rs`, `storage/tests/epochs.rs` (begin an epoch only on its boundary,
reopen, and a kill at each crash point of the handoff), `sim/tests/epochs.rs`,
`node/tests/epochs.rs` (four processes cross height 1,000 and one restarts in epoch 1),
the `epoch-handoff`, `epoch-set-change` and `epoch-crashes` scenarios in the M3 report,
and four golden vectors (`EpochStart`, epoch 1's first header and ID, a `NewView`).

Part 2 done (2026-11-22): D-170 to D-172. `network/tests/transport.rs` (a node without an
address is reached by its dial, a follower's key admitted and outside the audience, both
dialing keep one session, a bounded peer table), `consensus/tests/committed.rs`
(a follower's range check, the suffix as bridge), `node/tests/followers.rs` (a follower
keeps pace and signs nothing; a set change swaps a validator and a follower at height
1,000; a node proves a checkpoint at 1,500 from genesis), the checkpoint unit tests
(links checked one by one; a checkpoint at a boundary installs into the next epoch),
`storage/tests/epochs.rs` (proofs kept, a conflicting one refused), and three golden
vectors (a boundary certificate, an epoch link, a version 2 snapshot request). `NodeSpec::set_changes`
stood in for submitting set changes until E6.5 (D-173).

### E6.5 Simulator, devnet and exit gate

- [x] Scenarios: add a validator, remove one, replace a compromised key, and a handoff under
      partition, crashes and a Byzantine outgoing member.
- [x] Devnet: a fifth process joins and one leaves while clients trade; the baseline still
      meets its targets.
- [x] Make protocol version 2 the default for new chains (D-158), and re-record the
      fixtures, vectors and reports that change.
- [x] M6 exit gate: the roadmap's criteria and both required cases, with the full TLC set.

Done when: the M6 exit gate passes. Done (2026-11-22): D-173 to D-175. Set changes are
submitted with `sagittarius-node set-change propose | sign | submit` and `POST
/set-change`, checked by execution's rules and gossiped once (D-173); version 2 is the
default for new chains, the devnet and the baseline (D-174); simulator nodes run D-172
followers for keys outside the genesis set (D-175). The `epoch-add`, `epoch-remove`,
`epoch-replace-key`, `epoch-partition` and `epoch-byzantine-outgoing` scenarios join the
M3 report (the three E6.4 epoch scenarios were re-recorded: nodes now broadcast to the
current set and answer earlier epochs' members); the devnet adds a fifth process and
removes v3 while the client trades; the baseline, rerun at 1,000-block epochs, meets
every target; one golden vector (a gossiped set change). Evidence: the
[M6 exit gate](verification.md#m6-exit-gate). Follow-up (2026-11-23): D-176 to D-178
fix the gate's findings: set-change re-gossip and idempotent re-submission, state
certificates for followers in committed ranges (one more golden vector), the closing
QC broadcast that removed a 1 to 1.7 s stall per boundary under load (baseline rerun),
version 0 and 1 decoders refusing `EpochStart`, and a devnet agreement check that
allows checkpoint-synced nodes.

---

## W1 — Trading web app (frontend track)

A browser client for the devnet exchange: markets, book, trades, balances and orders,
and order entry signed in the browser. It runs beside M6 on the M5 read API (D-131 to
D-134). Owner: frontend. Lives in this repository under `web/` (Next.js, TypeScript).

### W1.1 Decisions

- [x] Workspace layout: `web/sdk` (the TypeScript SDK) and `web/app` (the Next.js app), with
      their own CI job beside the Rust one.
- [x] API access: the app's server proxies the node's API, which stays on localhost (D-88),
      or the node gains a CORS setting.
- [x] Key custody on the devnet: an Ed25519 key generated in the browser, kept in IndexedDB,
      exportable, never sent to a server.
- [x] Funding: a devnet faucet service that holds the genesis faucet key (D-116) and mints to
      new accounts, rate limited.
- [x] Updates: polling the D-134 cursors first, or a push stream from the node (W1.3).

Done (2026-11-23): [D-191](adr/D-191-web-track-is-one-bun-workspace-in-this-repository.md),
one bun workspace in this repository (the `next-app` template moved to `web/app`, Next.js 16
with shadcn/ui; `web/sdk`; `web/bun.lock`; `.github/workflows/web.yml`, a required check);
[D-180](adr/D-180-how-the-web-app-reaches-the-node-its-server-proxies-the.md), the app's server
proxies an allowlist of the node's endpoints, which stay on localhost;
[D-181](adr/D-181-key-custody-and-funding-on-the-devnet-keys-stay-in-the.md), keys made and
kept in the browser, exportable encrypted, and a faucet route in the app's server, rate
limited; [D-182](adr/D-182-polling-or-a-push-stream-for-the-web-app-poll-the-d-134.md),
polling first. D-180 to D-182 stay `proposed` until the pull requests that build them
(W1.3 to W1.5) accept them.

### W1.2 TypeScript SDK (`web/sdk`)

- [x] Canonical encodings: the transaction envelope (D-17), order bodies and actions
      (D-113), receipts and action results (D-124); BLAKE3 domain digests with the context
      strings of `types::domain`; account IDs; Ed25519 signing.
- [x] The SDK reproduces every entry it covers in `crates/testkit/tests/vectors/v0.txt` and
      `crates/orderbook/tests/vectors/orderbook.txt`, checked in CI, so it cannot drift from
      the node.

Done (2026-11-23): [D-192](adr/D-192-the-typescript-sdk-is-noble-and-a-hand-written-codec.md),
`@sagittarius/sdk`: a hand-written codec (exact decoding, bounded lengths, `bigint` amounts)
over `@noble/hashes` and `@noble/curves`; transactions signed, identified and verified; order
book actions, results, receipts, assets and markets. `web/sdk/test/vectors.test.ts` rebuilds
the 28 client entries of `v0.txt`, `v2.txt` and `orderbook.txt` and lists the other 97 with
why a client does not need them, so a new vector fails until decided; 19 mutants caught.

### W1.3 Node API for the browser (backend sub-task)

- [x] The access path chosen in W1.1, with request limits.
- [ ] If chosen: a server-sent events stream of book changes by height, fills by cursor and an
      account's receipts, with a bounded buffer per client (refines D-134). Not chosen for
      now (D-182): the screens poll first.

Done (2026-11-23): [D-180](adr/D-180-how-the-web-app-reaches-the-node-its-server-proxies-the.md)
accepted: `web/app/app/api/node/[...path]` over `web/app/lib/node-proxy.ts`, an allowlist of
methods, anchored paths and checked query parameters; the upstream URL built only from checked
parts and `SAGITTARIUS_NODE_API`; no request header forwarded; token buckets per client and in
total, 256 KiB bodies, 4 MiB answers, 5 s for the node. [D-193](adr/D-193-the-sdk-reads-the-node-api-exactly.md):
`NodeClient` in the SDK, typed and stamped reads over a JSON reader with exact integers,
receipts decoded from their canonical bytes, and `contextOfGenesis`. A devnet smoke test
(`web/app/scripts/devnet-smoke.ts`) signed, submitted, found resting and cancelled an ask
through the proxy, in process and through `next start`. The app's TypeScript target is
ES2022 (`bigint` literals) and it transpiles the SDK.

### W1.4 Market screens

- [x] Markets, depth ladder, trade tape, and a price chart drawn from fills; each view shows
      the height it reflects and the highest certified height (D-131).

Done (2026-11-23): [D-182](adr/D-182-polling-or-a-push-stream-for-the-web-app-poll-the-d-134.md)
accepted and [D-194](adr/D-194-market-screens-stack-and-display.md): `/` (every market's last
price, bid, ask, spread, lot and fees) and `/markets/[id]` (candles from fills with
lightweight-charts, a depth ladder with cumulative bars, the trade tape), each stamped with
its height and certified height; TanStack Query polling every 500 ms, not in a hidden tab;
the tape follows the D-134 cursor; prices and sizes in whole units, exact (`marketUnits` in the
SDK). `web/app/scripts/devnet-activity.ts` trades on a devnet for working on the screens.

### W1.5 Account and order entry

- [x] Create or import a key, fund it, see balances and open orders (paged), place GTC, IOC and
      post-only orders, cancel; each action's result and reason code from its receipt.
- [x] Nonce tracking and resend, following the `/tx` answers (D-145, D-148).

Done (2026-11-23): [D-181](adr/D-181-key-custody-and-funding-on-the-devnet-keys-stay-in-the.md)
accepted: a key made in the browser and kept in IndexedDB, exported and imported as a file
sealed with PBKDF2-SHA256 (600,000 iterations) and AES-256-GCM, the public key bound as
additional data (`web/sdk/src/keyfile.ts`); `POST /api/faucet` mints 1 BTC, 100,000 USDC and
1,000 of every other asset from `SAGITTARIUS_FAUCET_KEY_FILE`, once per account a day, 5 per
address an hour, 30 a minute in all, and CI checks after the build that no faucet code reaches
the browser (`web/app/scripts/check-bundle.ts`).
[D-195](adr/D-195-chain-context-route-and-pipelined-sequencer.md): `/api/chain` serves the
signing context from `SAGITTARIUS_GENESIS`; a pure `Sequencer` in the SDK pipelines
transactions with consecutive nonces and resends only those whose receipt says they did not
run, after a resync, at most three times; a transaction the node forgets is shown `lost`, never
resent. `/account` (key, funds, balances) and an order form and the account's orders on
`/markets/[id]`, with exact price and size parsing and each refusal's reason in words.

### W1.6 Verification

- [x] SDK vector tests, component tests, and end-to-end tests against `scripts/devnet.py`: two
      browsers trade and both see the fill; a validator restarts mid-session.
- [x] Accessibility check of every screen.

Done (2026-11-24): [D-196](adr/D-196-web-end-to-end-accessibility-and-component-tests.md).
`web/e2e` (`@playwright/test`) starts four validators with `scripts/devnet.py --serve` and the
built app, and checks: two browsers trade, both see the fill, and the fill, its fees and both
balances agree to the unit on every node and on the account pages, and an order is cancelled
from the browser; the app's node is killed with an order in flight and restarted, then a loss
is made certain with two validators paused, and the lost order's nonce is filled (D-195,
amended); the W1.3 smoke test on the same devnet. `@axe-core/playwright` holds every screen to
WCAG 2.0 and 2.1 A and AA, light and dark, with and without data and while the node is down,
and a keyboard-only test places an order. Component tests (Testing Library, happy-dom) for the
order form, the account's orders and the account panel. CI runs the suite as a required check.
What it found: a lost transaction wedged the account (fixed by filling its nonce), entries a
resync settled were not redrawn, four colour pairs failed contrast (theme changed), and the
order form's refusals were ungrammatical.

Done when: on the devnet, a user creates a key, gets funds, places and cancels orders, and
sees fills and balances agree with every node, and the SDK matches every golden vector it
covers. Block times wait on E6.2; epoch views on E6.5.

---

## M7 — Architecture decision records and team workflow

Every decision becomes an architecture decision record (ADR) that a team can propose,
review, find by area and check automatically, and the repository gains the review rules and
tooling for more than one contributor. Runs after M6, so M6's decisions are migrated with the
rest. Decided 2026-11-13: MADR plus project front matter; every `D-xx` converted with its
number kept; enforcement by deterministic checks plus an advisory AI review. Owner: process
and tooling.

### E7.1 ADR format and process

- [x] Template `docs/adr/template.md`: the MADR sections (context and problem, options
      considered, decision, consequences good and bad, confirmation) and front matter a script
      can check: `id`, `title`, `status`, `date`, `deciders`, `area`, `refines`, `supersedes`,
      `superseded_by`, and `enforced_by` (test paths, scripts, TLC configurations, or `review`).
- [x] One status vocabulary: `proposed` (pull request open) → `accepted` (merged with the
      area's approvals) or `rejected`; `accepted` → `superseded` (by a new ADR, linked both
      ways) or `deprecated`. An accepted ADR's text never changes; only status and links do.
- [x] Areas, each mapped to crates and docs: protocol, consensus, safety, pacemaker, crypto,
      types and encodings, storage, network, mempool, execution, order book, node and
      operations, simulator, tooling, process, web.
- [x] When an ADR is required: signed or hashed bytes, encodings and protocol versions,
      consensus, safety or commit rules, storage formats, public APIs, new dependencies, crate
      boundaries, performance targets, and anything a reviewer asks to be recorded.
- [x] The "Unresolved choices" table becomes `proposed` ADRs.

Done when: the format and process are themselves an accepted ADR, and one new decision has
gone through the full cycle. In progress (2026-11-23): `docs/adr/template.md`, `docs/adr/README.md`
and [D-179](adr/D-179-adr-format-and-process.md), `proposed`: front matter as a YAML subset read
by a standard-library parser, a `kind` field (`code`, `intent`, `infrastructure`), every
`code` ADR enforced by a test, script or model, and roles as `deciders`. D-179 is accepted
with the commit that merges it; it is then the first record through the full cycle.
D-179 accepted (merged in f67133b). The first new decision under it is
[D-183](adr/D-183-enforced-by-may-name-checked-configuration-files.md), `proposed`
(configuration files that a tool enforces count in `enforced_by`), found by the migration.
Done (2026-11-23): D-183 to D-185 were merged in f102836 and are `accepted`, the first
new decisions through the full cycle.

### E7.2 Migrate every decision

- [x] `scripts/adr/migrate.py`: one file per `D-xx` row, `docs/adr/D-xxx-<slug>.md`, number
      kept; the decision column becomes the decision, the rationale column the context and
      consequences; `refines`, `replaces` and `supersedes` in the text become links, ambiguous
      ones go on a review list; status `accepted` unless a later decision replaced it.
- [x] A round-trip check that every word of every row is in its file.
- [x] `docs/decisions.md` becomes a generated index, by area and by status.
- [x] Area owners review their area's records and fill in options considered and
      consequences where the old row only implied them.

Done when: every `D-xx` exists as an ADR, the index is generated, and every area is reviewed.
Done (2026-11-23) except the owners' confirmation: `scripts/adr/` (`adr.py` reads and writes
the front matter subset; `migrate.py` with `--check`, the round trip, 178 of 178;
`migration_data.py` holds the area review: area, kind, dates and `enforced_by` for each
record, and the links the text states in words; `index.py` with `--check`). The records keep
the log's decision and consequence word for word; options are only what the log's text
states, else "Not recorded when decided". Superseded: D-02 by D-135, D-19 by D-127, D-158 by
D-174. The three unresolved choices are `proposed` D-180 to D-182 (W1.1). Review list for
the area owners: D-02, D-19 and D-158 superseded; D-12 and D-17 refined rather than
superseded (by D-137 and D-139, and by D-115); D-136 `intent` until it is built; D-07 the only
`code` decision enforced by review alone, for E7.3's crate dependency check. Every
`enforced_by` entry resolves (tests as `check_verification.py` resolves them).
Done (2026-11-23): the maintainer, owner of every area, confirmed the review list as it
stands (D-07's check came with E7.3).

### E7.3 Deterministic checks

- [x] `scripts/check_adr.py` with `--self-test`: front matter schema, the status vocabulary,
      unique IDs, links consistent both ways, superseded records name their successor, every
      `D-xx` reference in code, tests and docs resolves to an ADR that is not rejected
      (deprecated or superseded: a warning naming the successor), the index up to date, and
      every `enforced_by` entry exists (tests resolved as `check_verification.py` does).
- [x] Fitness functions: attach the existing checks to their ADRs (`check_core_deps.py`,
      `tools/vectors/gen.py --check`, the TLC configurations, `check_verification.py`) and add
      checks for decisions code can show: dependency direction between crates; no hash maps,
      floats, clocks or randomness in core crates; no `unsafe`.
- [x] An enforcement report: the share of accepted ADRs enforced by tests, scripts or models,
      by area, against a target set in E7.1.

Done when: `check_adr.py` is a required CI check, and the report meets its target.
Done (2026-11-23) except making it required, which is branch protection (E7.5):
`scripts/check_adr.py` runs in CI (job `adr`) with a 12-fault `--self-test`; it checks the
records and their links, every `D-xx` reference in code, tests, scripts and docs (superseded
ones are warnings), `enforced_by` (tests as `check_verification.py` resolves them, scripts,
TLC configurations, configuration files per [D-183](adr/D-183-enforced-by-may-name-checked-configuration-files.md)),
the index, and [`docs/adr/enforcement.md`](adr/enforcement.md): all 159 accepted `code`
records are enforced (target met). New, `proposed`:
[D-184](adr/D-184-workspace-crate-dependencies.md), allowed edges between workspace crates,
each citing its decision (closes D-07); [D-185](adr/D-185-core-crates-stay-deterministic.md),
a `clippy.toml` in each core crate disallowing hashed collections, clocks and sleeps, and float
arithmetic denied outside tests. Two test modules moved from `HashSet` to `BTreeSet`, two speed
tests allow the clock lints locally, and the signature cache (D-106) uses a `BTreeMap` (hit
path about 0.5 to 0.65 µs at 262,144 entries). `unsafe` stays forbidden by the workspace
lints (D-08, `Cargo.toml`).

### E7.4 Advisory AI review

- [x] On each pull request: changed files → areas → the accepted ADRs of those areas; a
      model reviews the diff against each and answers compliant, possible violation, or cannot
      tell from the code, with its reason, as a comment; never a required check.
- [x] Scope, from Su et al., "Evaluating LLMs for Detecting Architectural Decision
      Violations" (arXiv 2602.07609, [local copy](articles/adr.pdf)): models were above
      90 % accurate on decisions visible in code and weakest on infrastructure and
      deployment, intent-level and cross-module decisions, and on telling missing evidence
      from a violation. ADRs of those kinds are
      `review` in `enforced_by` and skipped; the model sees only the touched code and the ADR.
- [ ] Calibrate before enabling: a labelled sample from history (recorded negative controls
      and mutants, real fixes such as D-146 and D-148, clean pull requests), with precision
      and recall reported; flag only when two independent reviews agree, and send
      disagreements to a person.
- [x] No keys or data directories in prompts; a cost limit per pull request.

Done when: the calibration report is published and the review runs on pull requests.
Built (2026-11-23), [D-186](adr/D-186-advisory-ai-review.md) `proposed`; waiting for the
calibration run, which needs an API key: `scripts/adr_review.py` (standard library) selects
the accepted `code` decisions a change touches (a file the record names, then its crates,
then its area), sends the model each decision with the diff of the files it governs twice
(comply, then find the violation, parts in the other order) and flags only when both find a
violation; at most 12 decisions and about 60,000 input tokens per pull request; files that
look like keys, secrets or data never reach the model; the model ID is the repository
variable `ADR_REVIEW_MODEL`, with no default. `.github/workflows/adr-review.yml` posts one
comment, never fails, skips forks, and runs only once `ADR_REVIEW_ENABLED` is `true`. The
labelled sample, `tools/adr_review/cases.py`, is 12 violations (E6.5 and E7.3 mutants, the
D-176 to D-178 fixes reverted, the M5 negative controls on fees and bid order) and 12
compliant changes to the same lines (renames, comments, logging, and rewrites that compute
the same thing); the `--self-test` in CI checks that every case still applies. The D-146 and
D-148 fixes are not in the sample: their pre-fix code is not in the tree to diff against.
To calibrate: `ANTHROPIC_API_KEY=… ADR_REVIEW_MODEL=… scripts/adr_review.py --calibrate`
writes `docs/adr/review-calibration.md` (48 model calls, about 150,000 input tokens).

### E7.5 Team workflow

- [x] `CONTRIBUTING.md`: branches, pull request size, commit messages, the routine
      verification list, and how to write an ADR.
- [x] `CODEOWNERS` by area; changes to consensus, safety, crypto, encodings or storage formats
      need two approvals plus model, vector or crash-test evidence.
- [x] A pull request template: ADRs touched, new or superseded, and the verification run.
- [ ] CI as a required check with branch protection on main (Next up item 1, open since E1.1).
      Built as code; applied when a maintainer runs `scripts/rulesets.py --apply`.
- [x] An architecture overview for onboarding: crates, data flow, and the ADR index by area.

Done when: a contributor new to the codebase opens and merges a pull request with a new ADR
using only these documents.
Built (2026-11-23), [D-187](adr/D-187-team-workflow.md) `proposed`:
[`CONTRIBUTING.md`](../CONTRIBUTING.md) (setup, `<area>/<topic>` branches, one task per pull
request and about 400 lines, squash commits titled `<area>: <summary>` with `Decision: D-xxx`
trailers, the routine verification list, and writing and accepting a record);
[`docs/overview.md`](overview.md) (reading order, the two rules that shape the code, a
transaction's path to a trade, and a generated map: the crate graph, areas with paths, owners
and decisions, and the paths that need two approvals); `.github/CODEOWNERS`, generated by
`scripts/adr/team.py` from `AREA_PATHS` and `OWNERS` (every area `@Crow-Cult/maintainers`
for now); `.github/pull_request_template.md`. The review gate (`scripts/review_gate.py`,
`.github/workflows/review-gate.yml`) checks the title, the trailers, and for `SENSITIVE`
paths evidence that exists, and two approvals of the head commit from people other than the
author. Branch protection is two rulesets in `.github/rulesets/`: *main: checks* (no bypass:
every CI job and the form required, linear history, squash only, no force push) and *main:
reviews* (one code-owner approval of the last push and the two-approvals check; an
administrator may bypass it, which is how a sole maintainer merges). `scripts/rulesets.py`
applies and compares them; `scripts/check_adr.py` fails when a required check names no job,
a pull request job is not required, a sensitive path is gone, or a generated file is stale
(19 faults in its self-test). Waiting for: `scripts/rulesets.py --apply` with the
`@Crow-Cult/maintainers` team created, then the exit gate's newcomer pull request.
Bootstrap (2026-11-23): `feat/m7` merged into `main` (433fc0a, M2 to M7; the committed TLC
jar dropped, `spec/tla/run.sh` downloads it) before the rulesets, since the M2 to M7 change
could not pass the form check; `Claude outputs/` is no longer tracked.
Newcomer dry run (2026-11-23): an agent given only the repository and its documents took an
issue (repeated command-line flags) to a branch, a decision record, tests and a pull request
description (the branch `node/repeated-flags`, the first pull request under the new rules). Its findings, fixed under D-187 (accepted) and D-189: records in `main` tell the
truth (`accepted` in the pull request that implements the decision; `proposed` only for
decisions left open); generated files carry no counts in headings or anchors and
`scripts/adr/regen.py` rewrites them all (a conflict is resolved by regenerating);
`scripts/review_gate.py local` checks the form before a pull request exists; the template's
verification is "ran" and "skipped, and why", with the list only in CONTRIBUTING; the command
line, the HTTP endpoints and the configuration files count as public APIs; one citation form
for tests; a slug rule; `rust-toolchain.toml` pins CI's toolchain (D-189, checked against
`ci.yml`); `cargo-mutants` pinned in Setup; `check_adr.py` prints a count of the 17
superseded-reference warnings (`--warnings` lists them) and now also checks
`docs/verification.md`'s citations, so CI covers them (21 faults in its self-test).

M7 exit gate: every decision is an ADR with valid front matter and links; `check_adr.py` is a
required CI check and passes; every `D-xx` reference resolves; every accepted ADR names what
enforces it, and the target share of code-visible decisions is enforced automatically; the
advisory review's precision and recall are published and it runs on pull requests; a new
contributor completes an ADR and a pull request from the documentation alone.

---

## W2 — Landing page (before M8)

A landing page in the web app that says what Sagittarius is and shows it running. Decided
(2026-11-24): it lives at `/` and the markets overview moves to `/markets`; it is built in its
own route group (`web/app/app/(landing)/`, components in `web/app/components/landing/`) with
its own layout, and reads only through the SDK and `/api/node`, so it can move to its own site
by moving that folder; it keeps the app's theme, enhanced by the brand questionnaire.

- [x] The brand questionnaire's answers (name, voice, audience, colours, type) applied to the
      theme tokens and the landing's copy.
- [x] Hero with the pitch and its calls to action (open the app, read the docs); a live strip
      from the devnet (height, certified height, epoch and validators, last BTC/USDC price);
      "how a trade becomes final" drawn as a flow (submit, mempool, propose, vote, commit,
      execute, certify); the evidence (TLA+ model, adversarial simulator, golden vectors,
      decision records, end-to-end tests in CI); the roadmap (M8, T1); a footer.
- [x] `/markets` for the overview; header and links updated; old links to `/` still reach the
      markets through the landing's calls to action.
- [x] The end-to-end suite covers the landing: axe in light and dark, the live strip with
      data and with the node down, the keyboard path into the app.

Done when: the landing passes the end-to-end and accessibility suite, works with the node
down, and moving `(landing)` and `components/landing` out leaves the app building.

Done (2026-11-24): [D-200](adr/D-200-the-landing-page-lives-at-root-in-its-own-route-group.md),
the landing at `/` in the `(landing)` route group, the trading screens in `(app)` with the
overview at `/markets`; an ESLint rule keeps the landing to the SDK, the UI kit and its own
folder. [D-201](adr/D-201-fathom-on-sagittarius-deep-ocean-and-ice.md): the app is Fathom on
the Sagittarius network; Deep Ocean & Ice is the dark theme and the default, with a derived
light theme, AA in both; the copy claims only what the devnet provides today. Live from the
node: finalized and certified heights, the epoch, the last price and the latest trades; when
the node is down the page says so. New: `landing.spec.ts`, landing scans in `a11y.spec.ts`,
`trade.spec.ts` and `restart.spec.ts`, and component tests for the live strip.

---

## M8 — Verified state in the browser (D-136, D-197 to D-199)

W1 keeps the trader's key in the browser; M8 keeps the trader's trust there too. The browser
verifies its account's balances, nonce and resting orders against a root certified by a
quorum of the current validator set (D-197), learns that set from genesis by D-171's epoch
links (D-198), and shows the node's latest values at once, marked unverified, until a
certificate covers them (D-199). The book, the tape and receipts stay the node's word.
Starts once M7's steps are done and W2 is merged. Owner: protocol (E8.1 to E8.3), node
(E8.4) and frontend (E8.5, E8.6).

### E8.1 Specification, decisions and vectors

- [x] Commitment version 2 (refines D-136): the tree (depth, leaf and node hashing with their
      domains, the empty subtree), the key of each element kind (nonce: account; balance:
      account and asset; supply: asset; order: market and order ID) and its value (the element's
      encoding), proofs of membership and of absence.
- [x] Certifying it: a version 2 `StateStatement` beside version 1 at each certified height
      (D-127, D-129), and how a chain turns it on (a protocol version or a genesis flag).
- [x] Rows in `docs/protocol.md`; golden vectors from the independent Python generator
      (`tools/vectors/`): roots, proofs of each kind and of absence, statements.

Done (2026-11-24): [D-202](adr/D-202-commitment-version-2-is-a-compact-binary-sparse-merkle-tree.md),
a compact binary sparse Merkle tree over the exchange's four element kinds, keyed by each
element's identity prefix, with three new hash domains; the bare tree root is signed under
commitment byte 2; proofs are the siblings from the root down and what ends the path, and
prove presence or absence (`docs/orderbook.md`, "Commitment version 2").
[D-203](adr/D-203-protocol-version-3-certifies-commitment-version-2.md) `proposed`: protocol
version 3 signs both commitments at every certified height, boundary claims stay commitment 1,
and version 3 requires the exchange; E8.3 builds and accepts it.
`crates/orderbook/tests/vectors/commitment_v2.txt`: 35 vectors from the independent reference
in `tools/vectors/gen.py`, which refuses to write proofs that do not verify or tampered proofs
that do; a randomized check of the reference passed 4,619 cases.

### E8.2 The tree in execution

- [x] An incremental tree over the exchange's state elements, updated per block in the core
      crates (deterministic, ordered maps only, D-185), rebuilt from a snapshot on restore and
      checked against the certified root. (The check against a certified root moves to E8.3:
      no version 2 certificate exists before it.)
- [x] Its cost per block measured; the baseline (`scripts/bench.py`) still meets every target
      (in one of two runs; catch-up is unstable on this host with or without the tree).
- [x] Crash tests: a node killed while the tree updates recovers to the same root.

Done (2026-11-24): [D-204](adr/D-204-the-state-tree-is-persistent-in-memory-and-kept-on-every-exchange-chain.md),
a persistent tree in `sagittarius-execution` (`tree::StateTree`): immutable shared nodes, so a
clone keeps a version; updated in `Exchange::commit` with the accumulator, one batch per block;
not stored, rebuilt from the snapshot on restore; kept on every exchange chain, its root in
`/status` as `tree_root`; three new hash domains in `sagittarius-types`. The Rust tree
recomputes all 35 vectors of E8.1. Cost: the engine runs D-122's workload at about half its
former speed (about 175,000 actions a second on one core, target 100,000); per changed
element 2.6 µs at 10,000 elements and 14 µs at a million, about 300 bytes each.
`scripts/bench.py` meets every target with the tree (`docs/m4-baseline.md`); on the same
host and day the 8,000 tx/s step fails with and without it, and at 4,000 tx/s the tree about
doubles p99 latency. A second run with the tree missed the catch-up target (37 s), and a run
without it never caught up: catch-up is unstable on this host, a finding of its own. See [verification](verification.md#the-tree-in-execution-e82).

### E8.3 Version 3 certificates (commitment 2)

- [x] Validators sign version 2 statements at certified heights; nodes assemble, store and
      serve the certificates; a node whose own root differs from a version 2 certificate stops
      (as D-127 for version 1).
- [x] Checkpoint sync checks both roots, and a restored tree is checked against the version 2
      certificate (from E8.2); the simulator covers a version 2 root mismatch and a validator
      that signs a wrong version 2 root.

Done (2026-11-25): [D-203](adr/D-203-protocol-version-3-certifies-commitment-version-2.md)
accepted. Protocol version 3 (exchange only, opt-in until E8.7): every validator signs a
commitment 2 claim, the state tree's root, beside commitment 1's at each certified height;
the certifier keeps a slot per height and commitment; a node stops when its own root differs
under either. A commitment 2 claim is encoded as commitment 1's, the next set's hash
included at a boundary. Nodes keep commitment 2 certificates in a `tree_certs` table, serve
them at `/certificate/{height}?commitment=2` and in committed ranges, and report
`tree_certified`. A version 3 checkpoint offer carries the commitment 2 certificate after the
epoch links; the asker checks the rebuilt tree's root against it and stores both. The
simulator covers a node whose tree root is off and a validator that signs wrong tree roots;
`tools/vectors/` gains `v3.txt`; CI runs the devnet scenario on version 3 as well. See
[verification](verification.md#version-3-certificates-e83).

### E8.4 Proof API

- [x] `GET` endpoints for an account's balances and nonce and for an order by ID, at the
      newest certified height: the elements, their proofs and the version 2 certificate;
      absent elements proven absent.
- [x] The epoch links of D-171 served to clients from a given epoch; both added to the app's
      proxy allowlist (D-180) with their limits.

Done (2026-11-25): [D-205](adr/D-205-nodes-serve-state-proofs-at-the-newest-certified-height-and-epoch-links-in-pages.md).
`GET /proof/account/{id}` (the nonce and every configured asset's balance) and
`GET /proof/order/{market}/{h.t.a}`, each entry `{key, element, proof}` in canonical hex with
its decoded values, and the height, block, epoch, root and commitment 2 certificate they
check against; absent entries proven absent. The node keeps the tree at certified heights
(executed, or replayed at start) until the commitment 2 certificate forms, then the newest
certified one (`crates/node/src/proofs.rs`). `GET /epochs?from=E` serves D-171's links in
pages of 16. The app's proxy allows all three and `/certificate/{height}?commitment=1|2`.
See [verification](verification.md#proof-api-e84).

Follow-up (2026-11-25): [D-206](adr/D-206-a-node-fetches-a-missing-epoch-link-and-serves-the-last-certified-tree-until-the-next-is-held.md),
found by E8.5's light client on the devnet. A node fetches an epoch link it lacks (a validator
that joined at that boundary could miss it for good) as the committed range at the boundary,
whose answer carries the certificate; a boundary's certificate is served from its epoch's
proof after retention drops it; and proofs keep answering from the last certified tree until
the newly certified one is held, instead of 503. See
[verification](verification.md#node-fixes-found-by-the-light-client-d-206).

### E8.5 Light client in the SDK

- [x] Proof and certificate verification in `web/sdk` against the golden vectors: BLAKE3 tree
      hashing, Ed25519 signatures and stake quorums of the epoch's set.
- [x] The validator set from genesis by epoch links (D-198), served with the chain context
      and cached in IndexedDB; a forged link or a superseded set refused.

Done (2026-11-25): [D-198](adr/D-198-the-light-client-follows-epoch-links-from-genesis.md)
accepted. `web/sdk` gains ZIP-215 verdicts (`signature.ts`), validator sets, state claims,
certificates and links (`certificate.ts`), the commitment 2 tree's keys and proofs
(`tree.ts`), the genesis configuration parsed whole (`genesis.ts`), the proof routes in
`NodeClient`, and `LightClient` (`light.ts`): opened from the genesis bytes `/api/chain`
now serves, synced by `/epochs` pages, cached through `SetCache` (IndexedDB in the
browser), and `verifyAccount` / `verifyOrder`. `scripts/devnet.py --light-client` runs it on
every node of the version 3 devnet in CI; it found the two node defects D-206 fixed. See
[verification](verification.md#light-client-e85).

### E8.6 Screens

- [x] Balances, nonce and the account's orders marked unverified, verified at a height, or
      refused (D-199); the book, the tape and receipts labelled as the node's word.
- [x] A refused value marks the node as lying, and the wallet stops signing against its
      answers until the trader confirms.

Done (2026-11-25): [D-199](adr/D-199-screens-show-live-state-then-mark-it-verified.md) and
[D-197](adr/D-197-the-browser-verifies-account-state-only.md) accepted. The trading app's
layout runs the light client (`lib/verifier.tsx`): it proves the account and every listed
order each time the certified height advances, compares each proof with what the node showed
for exactly that height (`lib/verification.ts`), and reports a lie to `TrustProvider`, which
pauses signing until the trader confirms in the banner. Balances, the nonce and orders carry
their marks; the book, the tape and receipts say they are the node's word. The end-to-end
suite's devnet runs version 3, and a liar in front of the app's node shows a lying balance
refused. See [verification](verification.md#screens-e86).

### E8.7 Exit gate

- [x] End to end: a node that lies about a balance, an order or a link is caught and shown;
      the honest path shows values turning verified within ten heights.
- [x] The baseline meets its targets with version 2 on; the M3 report and the simulator's
      scenarios pass with version 2 statements.

Done when: on the devnet, the browser shows its account's balances, nonce and orders verified
against the current set's certified root, learnt from genesis, and the end-to-end suite
catches a lying node in CI.

Done (2026-11-25): [D-207](adr/D-207-version-3-by-default-on-the-exchange.md), superseding
D-174: new exchange chains are protocol version 3 by default (both commitments certified),
key-value chains version 2; the devnet and the baseline follow, and CI runs a version 2
exchange devnet beside the default. "Within ten heights" is tested twice, since the e2e
devnet makes about 100 blocks a second against a half-second poll: a node proves a change at
the first certified height after its block (`node/tests/proofs`), and the browser shows a
funded balance verified within 5 s of first showing it (`web/e2e/tests/verify.spec.ts`).
The end-to-end suite catches a node lying about a balance, an order (signing pauses again),
and an epoch link (every value refused). The simulator gains four version 3 exchange
scenarios and checks that commitment 2 certificates form, for the same blocks as
commitment 1's; the M3 report passes 38 of 38. The baseline, re-measured on version 3,
meets every target. See [verification](verification.md#exit-gate-e87).

---

## W3 — Partial fills on the screens

The engine has always filled orders partly (D-113); W3 shows it. No protocol change: the
screens read the account's fills (D-133) beside its resting orders. Decided (2026-11-26,
[D-208](adr/D-208-orders-show-their-fills-market-orders-are-ioc-within-a-slippage-bound.md)):
an order's original size is its remaining size plus the sum of its fills.

- [x] Fill progress: each open order shows filled of original, a progress bar and its status
      ("open" or "partially filled"); "Cancel rest" once part filled; sizes are lower bounds
      ("≥") when the account's 1,000 fills held may not reach the order's first.
- [x] Fills per order: time, price, size, the fee in the asset received, maker or taker.
- [x] Market orders: an IOC at the best opposite price moved by a slippage bound (1% by
      default, 0.01% to 50%), with the worst price and the most it can cost shown.
- [x] Sizing: 25, 50, 75 and 100% of the available balance, in whole lots.
- [x] Order history: closed orders from this browser's receipts (filled, partly filled then
      cancelled, cancelled, IOC rest cancelled) and from the fills held ("closed").
- [x] The end-to-end suite: a maker rests 3 lots, a taker market-buys 2; progress, the fill
      and its fee, history, and "Cancel rest".

Done when: a partial fill is visible end to end, in the screens and the end-to-end suite.

Done (2026-11-26): `web/app/lib/orders.ts` and its tests; `my-orders` and `order-form`
rewritten for W3; `trade.spec.ts` extended. See [verification](verification.md#partial-fills-w3).

---

## W4 — Wallet connection (done)

Traders connect an existing Ethereum or Solana wallet instead of a key made in the browser.
The wallet owns the account and approves, once per browser, an agent key that trades for it
without prompts (D-209); funds stay devnet funds until deposits and withdrawals (B1, D-210);
wallets are reached through the wallet standards themselves, without a connect kit (D-211,
D-215). A protocol version:
the work runs like M8, specification first. Owner: protocol (W4.2 to W4.4), node (W4.5),
frontend (W4.6, W4.7).

### W4.1 Decisions

- [x] Identity: the wallet owns the account (an ID from its scheme and address) and approves
      Ed25519 agent keys, Hyperliquid-style; not keys derived from a wallet signature, not a
      wallet prompt per transaction (D-209).
- [x] Agent scope: place and cancel only, never transfers; 30 days by block time; revocable
      by the wallet; a bounded number per account, one per browser (D-209).
- [x] Assets: devnet faucet funds in wallet accounts; deposits and withdrawals are B1, after
      M9 (D-210).
- [x] Libraries: viem with EIP-6963 injected wallets, the Solana Wallet Standard
      (`@solana/kit`), pinned, no connect kit or hosted service (D-211). W4.7 kept the
      choice and dropped the two packages for the standards they implement (D-215).

Done (2026-11-26): D-209 to D-211 `proposed`, accepted as W4 implements them.

### W4.2 Specification and vectors

- [x] Protocol version 4 for the exchange: wallet account IDs (a new domain), payload entry
      kinds `0x02` wallet action (approve, revoke) and `0x03` agent transaction.
- [x] What the wallet signs: EIP-712 typed data with no `chainId` in the domain, the chain
      and account nonce in the message and a fixed notice; one canonical Solana text, signed
      in the off-chain message v1 envelope or raw (D-212); low `s`, recovery and address
      checks.
- [x] Agent records as state elements (`0x05`) and commitment version 2 keys; a nonce per
      agent, its signature bound to its approval; 30 days by block time; at most 8 per
      account; names from a safe alphabet (D-212).
- [x] Admission rules, receipts `0x06` (agent refused) and `0x07` (wallet action), lanes.
- [x] Golden vectors from the Python reference for every new encoding and both wallet
      formats, including forgeries that must fail.

Done (2026-11-26): [`orderbook.md`](orderbook.md#wallet-accounts-and-agents-w4-d-209-d-212),
[`protocol.md`](protocol.md#protocol-version-4-w4-d-209-d-212), D-212 `proposed`;
`crates/orderbook/tests/vectors/wallets.txt` (44 entries) from `tools/vectors/gen.py`, whose
own Keccak-256, secp256k1 (RFC 6979) and EIP-712 encoder reproduce EIP-712's published
example signature and EIP-155's example address, and which checks each vector's verdict
(four mutants of those checks, each caught). The Rust and TypeScript checks of the file come
with W4.3 to W4.6.

### W4.3 Crypto

- [x] secp256k1 recovery and Keccak-256 in `sagittarius-crypto` (dependencies reviewed under
      `cargo deny` and the core-dependency check); Ed25519 over a wallet's message bytes.

Done (2026-11-26): [D-213](adr/D-213-wallet-checks-use-k256-and-sha3-behind-a-walletverifier-trait.md):
`k256` 0.14 and `sha3` 0.12 behind a new `WalletVerifier` trait in `sagittarius-types`,
implemented by `sagittarius-crypto::WalletChecks` (recovery with low `s` only, `v` 27 or 28;
Ed25519 over message bytes under ZIP-215); `Verifier` unchanged. `crypto/tests/wallets`
recomputes the Ethereum and Solana parts of `wallets.txt` and EIP-712's published example.
27 crates join the lockfile, five in a second version beside `ed25519-dalek`'s generation.
See [verification](verification.md#crypto-w43).

### W4.4 Execution

- [x] Wallet actions and agent transactions in the exchange: approve, revoke, expiry, the
      agent's scope; agents in the snapshot and both commitments; version gates.

Done (2026-11-26): protocol version 4 accepted by genesis (opt-in; the exchange's default stays
3 until W4 closes); `sagittarius-orderbook::wallet` (entries, the EIP-712 digest, the Solana
text and envelope, records, refusals); the exchange's agent records (element `0x05` in both
commitments, snapshot format `0x05`); admission of kinds `0x02` and `0x03` in block order,
agent signatures checked in one batch (D-137), expiry by the block's time; receipts `0x06`
and `0x07`, named in the node's reads. `orderbook/tests/wallets` recomputes every W4.2 vector
in Rust. D-209 and D-212 accepted. See [verification](verification.md#execution-w44).

### W4.5 Node

- [x] Checks off the loop (D-107) and in-block admission (D-112) for both kinds; mempool
      lanes; reads and proofs of an account's agents.

Done (2026-11-27): [D-214](adr/D-214-the-node-takes-wallet-entries-through-post-entry-entryrules-and-an-entries-message.md):
`POST /entry`; one mempool over `Lane`s with the exchange's `EntryRules` (refusals before
signatures, agents' scope, dead lanes dropped); `ConsensusMsg::Entries` (tag `0x0C`,
version 4) gossip checked off the loop with D-146's fault rule; agent signatures batched
into the cache; `/tx/{id}` for both kinds; agents in `/account/{id}`;
`/proof/agent/{account}/{agent}`; agent fills credited to the wallet account. See
[verification](verification.md#node-w45).

### W4.6 SDK

- [x] Encodings, the typed data and messages to sign, agent transactions, checks against the
      vectors; the light client verifies an account's agents.

Done (2026-11-27): `web/sdk/src/wallet.ts`: wallet account IDs, wallet actions and agent
transactions (encode, decode, IDs), the EIP-712 typed data in viem's shape and its digest,
the Solana text in both envelopes, checks as the node makes them (low `s`, `v` 27 or 28,
usable Ed25519 keys, safe names, place and cancel only), agent records; receipts `0x06` and
`0x07`; `NodeClient.submitEntry`, `agentProof` and agents in `account`;
`LightClient.verifyAgent`. Every W4.2 vector agrees in TypeScript; `devnet.py
--protocol-version 4 --light-client` runs the SDK against five nodes. See
[verification](verification.md#sdk-w46).

### W4.7 App

- [x] Connect an Ethereum or Solana wallet; approve an agent once; trade without prompts;
      see, name and revoke agents (verified marks); the faucet for wallet accounts; browser
      keys kept for the devnet.
- [x] End to end with mocked wallets: an EIP-1193 provider and a Wallet Standard wallet backed
      by test keys.

Done when: a trader connects an Ethereum or a Solana wallet, approves an agent once and
trades with no further prompt; a revoked, expired, replayed or out-of-scope agent transaction
is refused on every node; the vectors agree in Rust, Python and TypeScript; and the
end-to-end suite runs both wallets.

Done (2026-11-27): [D-215](adr/D-215-the-app-reaches-wallets-through-the-standards-directly-and-keeps-agent-keys-non-extractable.md)
and [D-216](adr/D-216-version-4-by-default-on-the-exchange.md); D-210 and D-211 accepted.
`web/app/lib/wallets/` (EIP-6963 and EIP-1193; the Wallet Standard), `lib/agent-key.ts`
(non-extractable WebCrypto keys), `lib/wallet.tsx` (wallet or devnet key; agent
transactions through the sequencer), `components/wallet/connect-panel.tsx` (connect,
approve, agents with marks, revoke); the proxy allows `POST /entry` and `/proof/agent`; the
SDK signs through `AgentSigner`, gives `eth_signTypedData_v4`'s JSON, and serializes light
client syncs (a race the full end-to-end run found). Version 4 is the exchange's default.
The exit gate: `web/e2e/tests/wallets.spec.ts` runs both wallets; revoked, replayed and
out-of-scope agent transactions are refused on every node (`devnet.py`'s wallet check,
`node/tests/wallets`), expired ones by `node::entries`; the vectors agree in Rust, Python
and TypeScript (W4.3, W4.4, W4.6). See [verification](verification.md#app-w47).

---

## T1 — Public testnet (backlog)

In the backlog since 2026-11-26: hosting is decided after the cloud services are compared.

Sagittarius on real machines across regions, open to visitors through the web app. It touches
no protocol code, so it runs beside M8, and it gives M8's light client a real network.
Owner: operations.

### T1.1 Decisions

- [ ] Hosts and regions, the cost cap, and how validator keys are kept.
- [ ] Timing parameters for wide-area latency (the devnet's 50 ms delta was set on one host).
- [ ] What is public: the app and its proxy only, or node APIs too; domains and TLS.

### T1.2 Deployment

- [ ] Four validators in at least three regions and a follower, the app and the faucet,
      deployed reproducibly from the repository (infrastructure as code).
- [ ] Upgrades and a set change (D-173) rehearsed on the testnet.

### T1.3 Observability and operations

- [ ] Metrics from `/metrics` collected, dashboards, and alerts on stalled finality, view
      timeouts and certificate lag.
- [ ] A runbook; a drill that loses a region and recovers.

### T1.4 Exit

- [ ] A week of uptime with a published report: finality latency, throughput and any stall,
      across regions; the end-to-end suite run against the testnet.

Done when: the testnet has run a week with its report published, and the web app trades on it.

---

## M9 — Accountability: evidence, stake and slashing (done)

Today a validator that signs two conflicting votes or proposals is tolerated (safety holds
while Byzantine power stays below a third of each epoch's set) but never caught or punished,
and power is whatever the outgoing set signs into the next one (D-149). M9 makes misbehaviour
provable and costly, before any value rides on the chain. Depends on M6 (epochs, set
changes) and W4. A protocol version, run like W4: decisions, then the specification and
vectors, then the node, execution and the exit gate. Owner: protocol (E9.1, E9.2), node
(E9.3), execution (E9.4), with verification (E9.5).

### E9.1 Decisions

- [x] Stake: bonded collateral beside D-149's signed set changes, which still set power;
      a genesis-named bond asset and minimum bond (the devnet's own asset until M10); an
      operator account named once by the consensus key bonds and unbonds; no delegation
      (D-217).
- [x] Offences: two conflicting votes, proposals or state claims for one slot; not
      timeouts (one view's timeouts sign the same bytes), not set-change signatures (signing
      two candidates is honest), not downtime (D-218).
- [x] Evidence and windows: a payload entry anyone may submit, accepted for 14 days of
      block time; unbonding 15 days; both genesis parameters (D-218).
- [x] Penalties: max(5%, 3 × the share of power caught in the window) of the bond, burnt;
      the offender's key removed at the next boundary and never admitted again (D-219).

Done (2026-11-27): D-217 to D-219 `proposed`, accepted as M9 implements them. Found while
deciding: catching validators that vote against their lock in a later view ("amnesia")
needs evidence beyond two statements for one slot; E9.5 settles it with the model.

### E9.2 Specification and vectors

- [x] Protocol version 5: the evidence entry kind; operator registration (signed by the
      consensus key), bond and unbond; their encodings, IDs, admission order and receipts.
- [x] State elements for registrations, bonds, unbonding funds, frozen offenders,
      permanently removed keys and the bond asset's burnt total, with commitment version 2
      keys.
- [x] The rules as functions: when a pair is evidence, a statement's time, the correlated
      rate and its raising, freezing, the set that takes over at a boundary (signed or
      current, minus offenders and members below the minimum bond), the chain halting
      with no member left.
- [x] Genesis: the bond asset, the minimum bond, both windows, operators and bonds at
      genesis.
- [x] Golden vectors from the Python reference for every new encoding and rule, including
      evidence that must be refused.

Done (2026-11-27): [D-220](adr/D-220-protocol-version-5-specifies-registration-bonds-evidence-and-slashing.md)
(`proposed`): operators bond from key accounts (transaction actions) and wallet accounts
(wallet actions, EIP-712 and Solana text), and never change; frozen for twice the evidence
window; unbonded funds return by themselves. The spec showed three gaps in D-218 as
written, closed by D-220: a statement's time is its epoch's end (executed state cannot
date a block); unbonded funds wait until the validator has left the set; evidence carries
its epoch's set, checked against the recorded hash. [`orderbook.md`](orderbook.md#stake-evidence-and-slashing-m9-d-217-to-d-220),
[`protocol.md`](protocol.md#protocol-version-5-m9-d-217-to-d-220);
`crates/orderbook/tests/vectors/accountability.txt` (74 entries) from `tools/vectors/gen.py`,
whose checks give every vector the receipt its name claims and work each rule through;
eleven mutants of those checks, each caught. The Rust checks of the file come with E9.3
and E9.4.

### E9.3 Evidence caught and slashed

Split on 2026-11-27 (D-221): E9.3 catches and slashes with bonds from genesis; E9.4 manages
stake.

- [x] The verification review's required case (2026-11-10): evidence that one validator
      signed two conflicting votes or proposals in one slot keeps both signed statements,
      verifies both signatures against that epoch's set, refuses identical statements and
      different slots, and is persisted before it is acted on; state claims likewise.
- [x] Nodes detect conflicting statements in what they receive (the current and previous
      epoch, capped), persist the evidence, gossip it and propose it first; anyone may
      submit it; gossiped evidence is checked off the loop (D-107, D-146).
- [x] Execution: version 5 chains with genesis bonds; evidence caught at the correlated
      rate, raised by later evidence, frozen and burnt; caught keys leave the set that
      takes over and are refused for good; with no member left the chain halts; snapshots
      carry the stake (format 6).
- [x] The honest side: the signing journal (D-04) covers proposals and votes; a state-claim
      journal, written before each claim is signed, refuses a second claim for one slot.

Done (2026-11-27): [D-221](adr/D-221-nodes-catch-equivocation-hold-evidence-in-their-own-pool-and-journal-state-claims.md).
`orderbook/tests/accountability` checks E9.2's vectors in Rust and runs the rules on
version 5 chains; `node/tests/accountability` catches a double-voting validator end to end,
through a restart, gossip, submission and commit, to its removal at the boundary, and
shows the claim journal refusing. Found: a leader that sends different blocks to different
validators is caught only where one node receives both proposals; E9.5 decides whether to
relay them.

### E9.4 Stake managed

- [x] Registration (an operator named once by the consensus key), Bond and Unbond from key
      and wallet accounts, release after the delay once the validator has left the set
      (D-220); the minimum bond at a boundary, reachable once Unbond exists.
- [x] Balances and the bond asset's supply conserved under bonding, unbonding, slashing and
      release; the audit covers them.
- [x] Reads and proofs of registrations, bonds and offences; the SDK verifies them.

Done (2026-11-27): [D-222](adr/D-222-registrations-share-the-evidence-pool-stake-is-read-and-proven-per-validator-version-5-runs-opt-in.md);
D-217, D-218 and D-220 accepted (D-219 waits for E9.5's simulator scenarios).
Registrations share D-221's pool; `GET /validator/{id}` and `/proof/validator/{id}`;
`genesis --protocol-version 5`, `register`, `tx --bond`/`--unbond`; `scripts/devnet.py
--protocol-version 5 --light-client` in CI; the SDK builds, signs, reads and verifies stake
against `accountability.txt`. Found: the reference refused a zero-amount wallet bond at
decoding while the spec named outcome `ZeroAmount`; the spec stands, `gen.py` follows (no
vector changed). Proofs cover only the unbonding times asked for: a node can hide one
entry from the read; range proofs would close it.

### E9.5 Verification and exit gate

- [x] Simulator scenarios: an equivocating validator caught and slashed across an epoch
      boundary; a third of the power equivocating together loses everything; honest
      validators never slashed under crashes, restarts and partitions.
- [x] The model: whether a fork is possible under these rules without a same-slot conflict
      ("amnesia"), and if so what evidence would catch it, decided then.
- [x] The devnet: a validator made to equivocate is caught, slashed and removed on every
      node, in CI.

Done when: an equivocating validator is caught in the simulator and on the devnet, its
evidence is committed, it is slashed by rule and leaves the next set, and no honest validator
is slashed in any scenario.

Done (2026-11-27): [D-223](adr/D-223-e9-5-exit-gate-an-accountability-monitor-amnesia-modelled-and-recorded-split-proposals-harmless-alone-a-fault-injection-devnet.md);
D-219 accepted, so D-217 to D-223 all are. Every simulated node runs D-221's detector, and
each of the 39 scenarios checks it against a ground truth kept apart: no false catch, no
pair received in one incarnation left uncaught, no honest key caught, honest state claims
included (`seven-two-faulty` catches all 8 equivocations). Execution: a third of the power
caught together loses its whole bond and the other two thirds run on; that needed
[D-224](adr/D-224-slashing-shares-round-up-so-a-third-of-the-power-loses-everything.md):
shares rounded down had left a third at 999,999,999 ppb, so they now round up (new vector
`rule.third`). `spec/tla/Amnesia.tla`:
beyond the bound, a fork with no same-slot conflict (`amnesia_fork`); every such fork leaves
a third of the power provably culpable by lock violations (`amnesia_accountable`); under the
bound, safe (`amnesia_safe`). Split proposals: harmless alone (`twins-livelessness`). The
node's `faults` feature and `scripts/devnet.py --equivocate`, in CI: v3 double-votes once
and every node slashes it 7,500 of 10,000 and runs epoch 1 without it. Found too: D-221's
counters never reached `/status`; now they do. Equivocations whose halves reach different
nodes stay uncaught (one vote pair of 8 in `competing-forks`).

---

## B1 — Deposits and withdrawals (planned)

Funds from Ethereum and Solana reach wallet accounts (D-209), replacing the faucet (D-116,
D-210). Depends on M9: validators who attest deposits must be slashable for a false one.
Owner: protocol and backend.

### B1.1 Decisions

- [ ] Custody on each chain: a contract on Ethereum and a program on Solana, and who may
      upgrade them.
- [ ] Deposits: which validators attest them, after how many confirmations, and with what
      evidence for slashing a false attestation.
- [ ] Withdrawals: signed by the wallet only (D-209), proven to the other chain with state
      certificates; limits and delays.
- [ ] Which assets, and audits before any value.

Done when: a deposit on a test network is credited to the depositor's wallet account, a
withdrawal signed by the wallet pays out on the other chain, a false attestation is
slashable, and the custody code is audited.

---

## M10 — Token economics (planned)

What the chain's own economy is. Fees are paid today in the asset received (D-115); M10
decides what secures the chain and what validators earn. These are product, economic and
legal decisions before they are protocol ones. Depends on M9. Owner: product, with protocol.

### E10.1 Decisions

- [ ] A native token or none: if one, its supply and issuance; if none, what stake is
      held in.
- [ ] Validator rewards and their sources (fees, issuance), and where the exchange's fees go.
- [ ] Minimum stake, the set's size within the 128-signer bitmap (D-25), and delegation.
- [ ] A legal review in the jurisdictions concerned before any public token.

### E10.2 Execution and screens

- [ ] Rewards and fee distribution in execution, conserved and equal on every node.
- [ ] Staking and rewards in the SDK and the web app, if delegation is decided.

Done when: the economics are documented with their assumptions and reviewed legally, and
rewards and fees are distributed by rule, conserved and equal on every node.

---

## M11 — Aggregate or threshold signatures (planned)

A certificate today carries one Ed25519 signature per signer in bitmap order (D-25), so its
size and verification cost grow with the set; the browser verifies them too (M8). A new
proof tag replaces them with one aggregate. Depends on M4 and M8. Owner: protocol, with
frontend for the light client.

### E11.1 Decisions

- [ ] Aggregate multi-signatures (for example BLS12-381 with proofs of possession, keeping
      the signer bitmap) or threshold signatures (a key generation per epoch).
- [ ] Which certificates change: quorum and timeout certificates, state certificates, epoch
      links; the protocol version that carries them.
- [ ] Libraries, their audits, and verification in the browser (size and speed in WASM).

### E11.2 Implementation

- [ ] The crypto adapter, golden vectors and the new proof tag; mixed versions refused.
- [ ] Certificates in consensus behind the new protocol version; the SDK light client
      verifies them.

Done when: nodes and the browser verify the new certificates, the vectors pass in Rust and
TypeScript, TLC still passes, and the baseline is re-measured with certificate size and
verification cost reported.

---

## M12 — Separate data availability (planned)

A leader batches payloads inline and validators vote only with the full payload (D-03,
D-18), so throughput is bounded by the leader's bandwidth. D-18 leaves a DAG or digest mode
to a later protocol version. Depends on M4 and M11 (availability certificates are cheaper
aggregated). Owner: protocol and backend.

### E12.1 Decisions

- [ ] A DAG of batches with availability certificates, or digests of batches held by
      workers; what a validator must hold before it votes, replacing D-03's rule.
- [ ] Sync, checkpoints and garbage collection of batches; the protocol version.

### E12.2 Implementation and verification

- [ ] The new mode behind its protocol version; the safety model extended to its voting
      rule and checked by TLC.
- [ ] Simulator scenarios where a leader or batch holder withholds data.
- [ ] The baseline re-measured beyond one leader's bandwidth.

Done when: the new voting rule passes TLC, the chain stays safe and live when data is
withheld, and measured throughput exceeds the inline mode's.

---

## Later

Each item needs its own decision and verification evidence before work starts.

| Epic | Depends on | Note |
| --- | --- | --- |
| Leverage and perpetual markets | M5, W4 | Margin, funding, liquidation, oracle. Decided after W4 (2026-11-26). |
| Lock-violation evidence (amnesia) | M9 | Beyond the fault bound a fork needs no same-slot conflict, but leaves a third of the power provably culpable by two votes and their blocks' headers (D-223, `spec/tla/Amnesia.tla`). Needs headers in evidence and forensics over committed certificates; a protocol version. |
| Relaying signed statements | M9 | Catch equivocations whose halves reach different nodes (D-221, D-223); costs a relay on every message. |
