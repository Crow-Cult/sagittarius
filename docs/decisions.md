# Decisions and open questions

Status: proposed, 2026-10-30. User direction establishes consensus first and an
on-chain order-book core later. Other defaults below are recommendations pending
implementation decisions, not claims of user approval.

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

## Unresolved choices

| Placeholder / decision | Recommendation or alternatives | Design impact / deadline |
| --- | --- | --- |
| Protocol | Select and pin a complete published HotStuff-family protocol; HotStuff-2 remains a candidate | Blocks M0 exit: safety, phases, locks, timeout proofs, view entry, commits, and progress analysis. |
| {{LANGUAGE}} | Rust suggested | Workspace, error model, testing tools; select before M1 source scaffolding. |
| {{SIGNATURE_SCHEME}} | Individual Ed25519 signatures suggested for initial proofs; BLS aggregate later | Certificate size, bandwidth, key validation, timeout aggregation; select before wire golden vectors. |
| {{HASH}} | SHA-256 or BLAKE3 | IDs, commitments, test vectors; protocol/version pinned. |
| {{SERIALIZATION}} | One strictly canonical, versioned format with bounded decoding | Hash/signature stability; generic protobuf/bincode selection alone does not define canonical bytes. |
| {{TARGET_TPS}} | Unset; define workload and hardware first | Batch policy and benchmark gate, never correctness evidence. |
| {{TARGET_LATENCY_MS}} | Unset; distinguish finality from applied receipt latency | Timeout/batching tradeoffs and benchmark acceptance. |
| {{MAX_VALIDATORS}} | Unset; fixtures begin with 4 and 7 | Bitmap bounds, proof sizes, fanout, benchmark matrix. Fixtures are not a maximum. |
| {{DA_MODE}} | Leader-batched inline payloads proposed | Future DAG/digest mode needs authenticated availability and retrieval before voting. |
| Leader rotation | Precisely specified stake-weighted rotation proposed | Long runs for large weights, fairness, leader unpredictability, progress bound; choose at M0. |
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
- Treat two-chain finality as a protocol candidate requiring its matching lock and
  view-change rules, not a complete HotStuff-2 specification.
- Bind timeout signatures to their high-QC claims and authenticate all TC constituents.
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
- [HotStuff-2: Optimal Two-Phase Responsive BFT](https://eprint.iacr.org/2023/397):
  intended primary reference for evaluating the candidate protocol. The PDF could
  not be retrieved during this documentation pass (HTTP 403); the complete protocol
  has not been reviewed here. Obtain and review it before closing SPEC-01.

The public Hyperliquid overview and a brief commit predicate do not establish
equivalence to HyperBFT. No Hyperliquid performance figures are adopted as project
requirements, and no production-readiness claim follows from the proposed MVP.
