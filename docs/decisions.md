# Decisions and open questions

Status: updated 2026-10-30. User direction establishes consensus first and an
on-chain order-book core later. Decisions D-08 to D-12 were selected by the user;
the remaining defaults are recommendations, not claims of user approval.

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
| D-09 | Protocol: HotStuff-2 (ePrint 2023/397), pipelined, with a timeout-certificate pacemaker | Specified in [protocol](protocol.md). Pipelining, lock-update timing, and the pacemaker substitution are Sagittarius derivations awaiting review. |
| D-10 | Hash: BLAKE3, domain-separated with `derive_key` mode and a fixed context string per domain | IDs, payload hashes, and signing digests. Context strings are part of the protocol version. |
| D-11 | Serialization: hand-written canonical codec | Big-endian fixed-width integers, `u32` length prefixes checked against limits before allocation, one-byte enum and option tags, strict booleans, no trailing bytes. |
| D-12 | Signatures: individual Ed25519 via `ed25519-dalek`, strict verification | Signs the 32-byte domain-separated BLAKE3 digest of the canonical statement. Weak (small-order) keys rejected at registration. Aggregation remains a future proof variant. |

## Unresolved choices

| Placeholder / decision | Recommendation or alternatives | Design impact / deadline |
| --- | --- | --- |
| Protocol review | Review [protocol](protocol.md) derived rules, complete the liveness bound | Blocks M0 exit. |
| {{TARGET_TPS}} | Unset; define workload and hardware first | Batch policy and benchmark gate, never correctness evidence. |
| {{TARGET_LATENCY_MS}} | Unset; distinguish finality from applied receipt latency | Timeout/batching tradeoffs and benchmark acceptance. |
| {{MAX_VALIDATORS}} | Unset; fixtures begin with 4 and 7 | Bitmap bounds, proof sizes, fanout, benchmark matrix. Fixtures are not a maximum. |
| {{DA_MODE}} | Leader-batched inline payloads proposed | Future DAG/digest mode needs authenticated availability and retrieval before voting. |
| Leader rotation | Round-robin for equal-weight fixtures; precisely specified stake-weighted rotation proposed | Long runs for large weights, fairness, leader unpredictability, progress bound; choose at M0. |
| Transaction envelope | Application auth, nonce, fee semantics need a toy version | Mempool admission versus deterministic execution rejection; choose before EXEC-01. |
| State commitments | No header root in MVP; pre-execution or indexed lagged root later | State proofs, execution bottleneck, speculation/rollback; choose before order-book proof APIs. |
| Epoch reconfiguration | Deferred | Previous-set finalization alone is not the full cross-epoch handoff/recovery protocol. |
| Timeouts | Base, multiplier, cap, reset policy unset | Progress assumes eventual delay fits policy; specify protocol behavior in M0 and operational defaults before devnet. |
| Order-book market model | Spot or derivatives not selected | Balances versus margin/risk/liquidation; decide during M5 specification. |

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
