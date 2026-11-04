# Decisions and open questions

Status: updated 2026-11-04. User direction establishes consensus first and an
on-chain order-book core later. Decisions D-08 to D-64 were selected by the user
(D-32 to D-35, the pacemaker choices from E2.1, on 2026-11-02; D-36 to D-39, the
safety-journal choices from E2.2, D-40 to D-43, the block-tree choices from
E2.3, D-44 to D-47, the reducer choices from E2.4, and D-48 to D-55, the M3
simulator choices, on 2026-11-03; D-56 to D-64, the RNG, the E3.2 mock
choices, lagging catch-up, and the E3.3 and E3.4 choices, on 2026-11-04); D-01 to D-07 are working scope directions.

## Working scope decisions

| ID | Direction | Reason / consequence |
| --- | --- | --- |
| D-01 | Pure deterministic consensus reducer | Reproducible simulation; effects handled by runtime. |
| D-02 | Fixed genesis membership for MVP | Exercise stake-weighted BFT without staking economics or epoch handoff. |
| D-03 | Full inline payload availability before voting | Avoid introducing a second availability protocol in the first release. |
| D-04 | Durable exact signing intent before signature production | Prevent conflicting votes across crashes and concurrent events. |
| D-05 | Committed-only toy execution, no header state root initially | Clear integration contract; certified application state deferred. |
| D-06 | Simulation MVP before real devnet | Separate protocol correctness from transport/disk engineering. |
| D-07 | No matching rules in consensus | Later order-book implementation uses the execution interface. |

## Selected

| ID | Decision | Consequence |
| --- | --- | --- |
| D-08 | Language: Rust, edition 2024, minimum version 1.89 (`rust-version` in the workspace manifest) | Cargo workspace with `sagittarius-<module>` crates; `unsafe` forbidden by workspace lints. Pin an exact toolchain when CI is added. |
| D-09 | Protocol: HotStuff-2 (ePrint 2023/397), pipelined, with a timeout-certificate pacemaker | Specified in [protocol](protocol.md). Pipelining, lock-update timing, and the pacemaker substitution are Sagittarius derivations; their safety rules are model-checked (D-26), and liveness is argued on paper. |
| D-10 | Hash: BLAKE3, domain-separated with `derive_key` mode and a fixed context string per domain | IDs, payload hashes, and signing digests. Context strings are part of the protocol version. |
| D-11 | Serialization: hand-written canonical codec | Big-endian fixed-width integers, `u32` length prefixes checked against limits before allocation, one-byte enum and option tags, strict booleans, no trailing bytes. |
| D-12 | Signatures: individual Ed25519 via `ed25519-dalek`, strict verification | Signs the 32-byte domain-separated BLAKE3 digest of the canonical statement. Weak (small-order) keys rejected at registration. Aggregation remains a future proof variant. |
| D-13 | Leader election: stake-weighted sampling from a hash of `(validator set hash, epoch, view)` | Stateless and `O(log n)` per lookup; see [protocol](protocol.md#leader-election). The honest-leader bound becomes probabilistic, and leaders are predictable in advance. |
| D-14 | View timeout: `min(base · 1.5^k, cap)` with base 1 s and cap 30 s, `k` = consecutive views since the last observed QC | Integer arithmetic only; observing a QC resets `k`. Values are devnet defaults bound in protocol config; the simulator uses virtual time. |
| D-15 | At most 128 validators per epoch | Protocol constant `MAX_VALIDATORS`. Individual-signature QCs stay under about 5.5 KB of signatures. |
| D-16 | Protocol verification: TLA+ model of the transition table, model-checked for safety, plus Twins-style simulator scenarios | The TLC safety check closes M0 (D-26); simulator scenarios are M3 exit evidence. The TLA+ model lives in `spec/tla/`. |
| D-17 | Toy transaction envelope: Ed25519-signed, account ID = domain-separated hash of the public key, strictly sequential `u64` nonce, no fees | Execution rejects stale or gapped nonces deterministically. Fees are added with the order-book specification. |
| D-18 | Data availability: leader-batched inline payloads; vote only with the full payload | Confirms D-03. A DAG or digest mode is a later protocol version. |
| D-19 | No state root in MVP block headers | Confirms D-05. Choose pre-execution or lagged root before the order book exposes state proofs. |
| D-20 | Performance targets are set at M4 once workload and hardware are defined | No TPS or latency number is a requirement before then. |
| D-21 | Order book: spot markets first; perpetuals later | First order-book version needs no margin, funding, liquidation, or price oracle. |
| D-22 | `Δ` = 250 ms default; genesis requires `base >= 4Δ`; leader wait `max(2Δ, timer/3)`, recomputed as the leader's `high_qc` rises | Progress is guaranteed when real delay is at most `Δ`, and recovers from benign delays up to `cap / 6` (5 s). See [protocol](protocol.md#liveness-argument). |
| D-23 | Conflicting QCs in one view, or a conflicting commit: record evidence, persist a `halted` flag, stop voting and proposing | Keeps committed history and sync serving; restart requires operator action. |
| D-24 | Protocol context = `chain_id` (BLAKE3 of the canonical genesis config, 32 bytes) and `protocol_version` (`u16`, currently 0) | One value serves as both chain ID and config hash. |
| D-25 | Certificates: epoch, view, (block ID), fixed 16-byte signer bitmap, proof tag, signatures in bitmap order; no validator set hash | Encodings in [protocol](protocol.md#encodings-and-signed-bytes). |
| D-26 | M0 closes when TLC verifies the safety invariant: 4 validators with 1 Byzantine, views up to 6, plus an unequal-weight configuration | Passed 2026-10-31: equal weights at 6 views, a 3-validator unequal-weight set at 6 views, and a 4-validator unequal-weight set at 5 views (6 views is out of exhaustive reach); results in [protocol](protocol.md#safety-model-check). Liveness is argued on paper and tested in the simulator, not model-checked. |
| D-27 | `sagittarius-types` defines the `Hasher`, `Verifier`, and `Signer` traits, the hash `Domain` list, and generic certificate, block, and proposal verification; `sagittarius-crypto` implements the traits | Trusted wrappers (`VerifiedQc`, `VerifiedTc`, `ValidatedBlock`, `ValidatedProposal`) are constructed only by that verification code. `types` keeps zero dependencies. |
| D-28 | Genesis is a canonical binary value built in Rust; no human-readable format in M1 | The chain ID hashes exactly the bytes nodes validate. A text format is M4 tooling and must convert to the same bytes. |
| D-29 | Sync has two requests: ancestors of a block ID, and committed blocks by height range; responses are bounded and carry a certificate for the last block | Covers missing parents (M2) and catch-up (M4) with one message pair. Encodings in [protocol](protocol.md#sync-and-the-message-envelope). |
| D-30 | CI runs on GitHub Actions with the toolchain pinned to 1.89.0 | fmt, clippy with warnings denied, tests, `cargo-deny`, the core-crate I/O dependency check, the golden-vector cross-check, and TLC. Requiring CI on `main` is a branch-protection setting. |
| D-31 | Default limits: 64 KiB per transaction; 10,000 transactions and 4 MiB of payload per block; 64 blocks per sync response | Genesis-bound and overridable per chain up to protocol maxima (64 MiB payload, 1,048,576 transactions, 1,024 sync blocks). |
| D-32 | The pacemaker is its own crate depending only on `types`. It takes `Verified*` evidence, returns `Action`s, gets `leader(view)` through an injected `LeaderSchedule`, and allocates every `TimerId`; each armed timer gets a fresh ID, which is the timer generation. Exhausting `u64` IDs stops the pacemaker rather than reusing one | The architecture's dependency rule holds (crypto stays out). Consensus must route all timer expiries to the pacemaker. |
| D-33 | The leader wait (P1a "if that time has passed") is tracked without a clock: at entry by TC the leader arms one timer per distinct value of `wait(j)` for `j <= k`; the largest that has fired is its elapsed time | Exact deadlines with no time input to the reducer. At most 9 timers with default timing, about 110 for the widest valid range. |
| D-34 | After signing its own timeout, a node rebroadcasts the same signed timeout every `d_k` of the current view until it leaves the view | Bounded traffic that grows with backoff; recovers timeouts lost before GST. No new signature per retransmission. |
| D-35 | The timeout buffer keeps every current-view timeout plus each sender's single highest future-view timeout. The node's own signed timeout is looped back as input. A TC is assembled from verified timeouts by `CertVerifier::assemble_tc` without re-verifying signatures | Memory is at most two entries per validator. Honest views only rise, so no honest timeout that still matters is dropped. |
| D-36 | Each safety journal record is a full snapshot (`last_voted_view`, `last_proposed_view`, `locked_qc`, halt evidence) plus the exact statement it authorizes, in a versioned canonical encoding. Recovery takes the last record, verifies every certificate again, and rejects decreasing sequences, regressions, foreign statements, and statements not covered by their own record | Recovery does not depend on which appends survived; a lost or rewritten acknowledged record is detected, not trusted. Records carry a full QC (up to about 8 KB with 128 validators). |
| D-37 | Authorization checks a *reserved* state that includes every intent in flight, so non-conflicting intents (proposal, vote, timeout) stack while conflicting ones are refused at once; at most 8 are in flight, and a halt is always accepted. Acknowledgments must arrive in issue order with increasing sequences; anything else, or any write failure, stops signing until restart | Concurrent events cannot authorize two votes, and the reducer need not serialize its requests. A slow journal surfaces as `Busy`. |
| D-38 | On recovery the last durable statement is offered again for signing (`resume`); intent IDs continue from the last durable sequence | A crash between persisting and sending loses no vote, and the retry signs the same bytes. Earlier stacked statements are not re-offered: losing them costs liveness only. |
| D-39 | A signature is released only if it verifies under the node's key for the durable statement. A halt withholds every signature still in flight. `HaltEvidence` can be built only from a real conflict (two QCs of one view for different blocks, or a commit at a height already finalized with another block), and a vote whose justify conflicts with the lock in the same view returns that evidence | A faulty or misrouted signer cannot get a wrong signature sent. Evidence is never a duplicate delivery. |
| D-40 | A block enters the tree only as a proposal signed by `leader(round)` (checked first, before the parent is needed, through `SignedProposal`) or as a fetched block whose ID is wanted. An ID is wanted only when a verified QC, or a buffered child's verified `justify` for that exact parent, vouches for it. At most one unrequested block per round is kept | Unsigned data can neither fill memory nor trigger fetches; an equivocating leader costs one slot per round, and the certified block still arrives as a wanted fetch. |
| D-41 | Orphans: at most `2 × max_sync_blocks` blocks (128 by default) and 64 MiB. Fetches: at most 8 in flight, queued in the order blocks became wanted; a failed fetch goes to the back with a new `FetchId`. Fetched responses are processed newest first, so an ancestor response connects in one pass | Memory and outstanding requests are bounded; one ancestor response of `max_sync_blocks` always fits. Limits are local (`TreeLimits`), not consensus data. |
| D-42 | A block is refused unless it descends from the committed tip (so a parent at or below the committed height must be the tip itself), and a certified block at or below the committed round is never fetched. Two QCs for one view keep the first and report H1 evidence; the conflicting block is not fetched | Forks of finalized history cost nothing to ignore. Whether a certified conflicting commit halts is decided by C1 in E2.4. |
| D-43 | `prune(retain_from, keep)` keeps the committed chain from `min(retain_from, committed height, height of any kept committed block)` up to the tip, plus every descendant of the tip; everything else, and orphans and wants at or below the committed tip, is dropped. The oldest kept committed block becomes the root; `high_qc` is kept as a certificate | The locked and `high_qc` blocks survive when passed in `keep`; forks of committed history are freed. Serving older committed blocks is the block store's job (M4). |
| D-44 | Messages enter as `Input::Message { from, msg }` with the decoded `ConsensusMsg`, and every signature and certificate is verified inside the reducer. `Broadcast` excludes the sender: the reducer applies its own proposal, vote (when it is the next leader), timeout, and TC directly. A fetch's `SyncRequest` uses the fetch ID as its request ID, so the response finds its fetch | The runtime stays thin (decode, route, persist, sign); verification is deterministic and replayed in traces. Sender authentication remains a transport job (M4). |
| D-45 | The next leader collects votes only for views from the current one to `current + 2`, counts one vote per voter per view, and forms the QC once per view with `CertVerifier::assemble_qc` (no second verification) | Vote memory is bounded by three views of the validator set; a slightly lagging leader still forms the QC. |
| D-46 | C1 runs on every block that becomes both stored and certified, so a commit waits for missing ancestors and fires when they arrive. Finality batches are persisted strictly in order (a later acknowledgment waits), `ApplyCommitted` follows only the batch's `FinalityPersisted`, and the tree is pruned after each batch, keeping `max_sync_blocks` committed blocks plus the locked and `high_qc` blocks. `FinalityRecord` holds the blocks and both certificates of the two-chain rule | Finality is never applied out of order or twice; a node keeps enough history to answer sync requests for one window. |
| D-47 | On restart the state is rebuilt from the recovered safety journal and the finality tip (the tree is rooted at the committed tip); the locked QC seeds `high_qc` and its block is fetched; a resumed vote or timeout signature is released; a resumed proposal is dropped because its block is not retained | A crash at any signing boundary loses at most one proposal (liveness); votes and timeouts are not lost. |
| D-48 | Simulator layout: `sagittarius-sim`'s scheduler, network, faults, trace, and assertions are generic over a small `SimNode` trait that depends only on `types` (honoring "M1 only"); a `scenarios` module, behind a dependency on `consensus` and `execution`, implements it for the real reducer | The generic core is reusable for M4 nodes and the M5 executor; only the adapter knows the reducer's API. |
| D-49 | Byzantine validators: equivocation by Twins (two honest reducers sharing one key); withholding, delay, late QC reveal, replay, and malformed data by programmable filters on a real reducer's outgoing effects. A Byzantine node signs only with its own key | Faults are real protocol code plus targeted deviations, as in the Twins method, rather than bespoke scripts; forgery of honest signatures is impossible by construction. |
| D-50 | Network and liveness: before GST, arbitrary loss, delay, duplication, reordering, and partitions; after GST, delay uniform in `[1, δ]` with `δ ≤ Δ` and no loss. Every honest node must commit a new block within a bound derived from the protocol's liveness argument: timer convergence plus `K` view durations, with `K` sized so that the chance of no three consecutive honest leaders in `K` views is below 10⁻⁹ for the scenario's stake | The liveness test checks the protocol's argument rather than an arbitrary deadline; each scenario reports its bound and the measured time. |
| D-51 | Traces: a fixture is a scenario spec plus a seed. Every event extends a BLAKE3 digest chain over (time, node, input, effects), and replay compares chains to find the first divergent event. Minimized failing cases are kept as small text fixtures in `crates/sim/regressions/` | Fixtures are tiny and need no serialization framework; a behavior change after a code edit is pinpointed to one event. Fixtures depend on the scenario generator staying stable. |
| D-52 | Toy executor: a transaction body is a canonical list of `Put(key, value)` and `Delete(key)` operations on keys scoped to the sender's account. State is an ordered map; the state root is BLAKE3 over the canonical encoding of the applied height, block ID, sorted entries, and nonces. Receipts: applied, stale nonce, gapped nonce, bad signature, malformed | Deterministic and easy to cross-check; O(state) hashing per block is fine for the MVP and is replaced with the M5 state-root decision. |
| D-53 | Workload: seeded clients sign toy transactions (mostly valid, plus a share of stale, gapped, and invalid ones) and submit them to random nodes' FIFO queues, which `RequestBatch` reaps up to the limits. Cross-node duplicates are allowed and rejected by execution | Exercises the D-17 receipts and duplicate handling without pulling the M4 mempool forward. |
| D-54 | Test speed: third-party crates are built optimized in the dev profile (`[profile.dev.package."*"] opt-level = 3`); workspace crates stay unoptimized with debug assertions | Real Ed25519 stays in every test and scenario at a fraction of the cost; dependency builds take longer once and are cached. |
| D-55 | Demonstration: a `sagittarius-sim` binary runs one or all scenarios (`--seed`), and writes `docs/m3-acceptance.md` with each scenario's configuration, seed, liveness bound, measured progress, commits, and result. Saved fault traces are the regression fixtures. Argument parsing uses `std` only | The demo is one repeatable command and the report is generated, so it cannot drift from the code. |
| D-56 | Simulator randomness comes from an in-house seeded generator (SplitMix64 seeding xoshiro256\*\*), not an external RNG crate | A seed replays the same schedule on every platform and toolchain, and the sim adds no dependency whose stream could change on upgrade. |
| D-57 | Crash model: fail-stop at durable boundaries. Acknowledged journal and store writes survive a crash; in-flight ones are lost. One-shot faults strike before or after a durable write. The block store keeps the finalized chain atomically; a restart re-roots the tree at the store's finalized tip and syncs the rest. Torn and corrupt records are M4 storage work (E4.2) | Matches the persist-then-sign assumption; crashes land between any two runtime steps without modelling disks that lie. |
| D-58 | Bounded queues: each receiver keeps a bounded in-flight lane per sender; overflow drops the newest message and counts it. Transaction queues reject a submit when full; rejections are counted per client and reported. A liveness check after GST requires no honest drops | A flooder fills only its own lane, so honest traffic is never starved; overflow is explicit and reported. |
| D-59 | Fault programs: a declarative timeline of network phases (`from..to` with partition groups, loss, duplication, and delay range), stored as fixture lines; GST is the start of the final, loss-free phase with delay in `[1, δ]` | Fault programs replay from fixtures, read clearly in reports, and E3.5 can shrink them by dropping or shortening phases. |
| D-60 | Lagging catch-up in M3: when a node sees certificates beyond its committed tip and the missing blocks lie outside the peers' sync window, it requests committed ranges. Peers serve them from the block store with the C1 commit proof (the tip's QC and its child's QC in the next view). The reducer verifies the proof, checks that the chain extends its finalized tip, and re-roots the tree. This pulls the core of E4.3 into M3; transport and retries stay in M4 | A node any distance behind can rejoin, and the simulator proves the sync path deterministically before networking exists. |
| D-61 | Executor rules (refines D-52): each payload entry is checked in order: decode, then signature, then nonce, then body. A correctly signed transaction at the right nonce whose body does not decode still advances the nonce and gets `Malformed`. Body limits are 16 operations, 64-byte keys, and 1 KiB values; an empty body only advances the nonce. The root is hashed under a new domain, `sagittarius 2026-11-04 v0 state-root`, over `height ‖ block_id ‖ entries ‖ nonces` (sorted, `u32`-counted). Golden vectors for the body, receipts, and root come from the independent Python generator. `sagittarius-execution` is a core crate (no I/O; checked in CI) | A signed bad body cannot be replayed forever, the encodings are cross-checked like the M1 formats, and execution stays deterministic. |
| D-62 | Clients (refines D-53): each client sends to a home node, so its transactions queue in order, and moves to another node when its home is down. It reads its applied nonce from its home node; if that nonce has not moved for `resync_ms` (2 s by default) while the client is ahead, it rewinds and resends. Shares add malformed bodies and cross-node duplicates of the last transaction | Lost queues and gapped nonces no longer strand a client forever, and duplicates reach execution as stale receipts. |
| D-63 | Byzantine accounting (refines D-49): invariants are checked over honest nodes only; a Byzantine validator's conflicting signatures are reported as evidence, not failures. Two honest-side checks are added: no honest node halts, and every honest signature in a committed QC is one that validator produced, re-verified with Ed25519 independently of the reducer. With Twins, a message addressed to a validator goes to every node holding its key | Faulty nodes can do anything without false alarms, and a forged attribution is caught even if the reducer's verification regresses. |
| D-64 | Byzantine programs are a small spec language: `silent`, `withhold=kinds`, `delay=kinds:ms`, `split=nodes` (proposals reach only these), `replay=‰`, `corrupt=‰` (flip one bit of the encoding; undecodable results are dropped, as a transport would), and `impersonate`, applied left to right. Fixtures declare `twins = v,...`, `byzantine.N = program`, and `timing = Δ,base,cap` | Byzantine runs replay from fixtures and read clearly in reports; E3.5 can shrink programs word by word. |

## Unresolved choices

| Decision | Current position | Deadline |
| --- | --- | --- |
| State root semantics | Deferred by D-19 | Before order-book proof APIs. |
| Performance targets | Deferred by D-20 | M4. |
| Epoch reconfiguration | Deferred | Previous-set finalization alone is not the full cross-epoch handoff/recovery protocol; after M4. |

Crypto traits allow different implementations in testing and future versions.
They do not permit validators to choose incompatible schemes or encodings within
one running network. All consensus-relevant choices are genesis/version bound.

## Changes from the supplied brief

- Treat `n >= 3f+1` as the equal-weight case; use the strict Byzantine power bound
  for weighted security.
- Distinguish individual, aggregate, and threshold certificate proofs.
- Define height on uncommitted branches as well as the committed cursor.
- Keep clock and signing I/O outside the pure reducer, including durable acknowledgment events.
- Treat two-chain finality as part of HotStuff-2 together with its matching lock
  and view-change rules (see [protocol](protocol.md)).
- Timeouts sign only `(context, epoch, view)`; highest certificates travel in
  `NewView` messages to the leader, which waits for them as HotStuff-2 requires.
- Explicitly defer state-root commitments, timestamps, live membership changes,
  and speculative rollback rather than leaving their semantics ambiguous.
- Interpret requested unit tests and simulator skeleton as implementation backlog
  and design sketches for this documentation/planning stage.

## Sources and limits

- User-supplied domain-model brief, received 2026-10-30: source of requested entities,
  module names, placeholders, and staged mocks. Its protocol assertions are design
  inputs requiring validation, not an independent safety proof.
- [Hyperliquid official HyperCore overview](https://hyperliquid.gitbook.io/hyperliquid-docs/hypercore/overview),
  checked 2026-10-30: describes HyperBFT as a HotStuff variant and separates consensus
  ordering from HyperCore execution. This supports the architectural inspiration;
  it does not specify Sagittarius's consensus rules or performance targets.
- [HotStuff: BFT Consensus in the Lens of Blockchain](https://arxiv.org/abs/1803.05069),
  Yin et al.: primary reference for the partially synchronous HotStuff family.
- [HotStuff-2: Optimal Two-Phase Responsive BFT](https://eprint.iacr.org/2023/397)
  (extended abstract, local copy [`2023-397.pdf`](2023-397.pdf)): primary protocol
  reference. Reviewed 2026-10-30; it specifies a single-shot protocol and a
  RareSync/Lewis-Pye pacemaker, not a pipelined variant.
- [The Espresso Sequencing Network](https://eprint.iacr.org/2024/1189), §5.2:
  pipelined HotStuff-2-based protocol (HotShot) used to cross-check derived rules.
- [BeeGees: Stayin' Alive in Chained BFT](https://doi.org/10.1145/3583668.3594572):
  consecutive-honest-leader liveness cost of pipelined protocols.
- [Liveness Checking of the HotStuff Protocol Family](https://arxiv.org/abs/2310.09006):
  Twins-based detection of the two-phase HotStuff liveness failure that the
  HotStuff-2 leader wait prevents; a model for simulator scenarios.

The public Hyperliquid overview and a brief commit predicate do not establish
equivalence to HyperBFT. No Hyperliquid performance figures are adopted as project
requirements, and no production-readiness claim follows from the proposed MVP.
