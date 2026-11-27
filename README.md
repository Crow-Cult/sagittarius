# Sagittarius

Sagittarius is a blockchain engine intended to support an on-chain order book.
The first milestone is a Byzantine fault tolerant (BFT) consensus MVP: validators
agree on an ordered sequence of blocks, with deterministic execution and replay.
The matching engine will be a separate, later execution module.

Status: **M0 to M3 complete: the consensus MVP passes its adversarial simulator ([M3 acceptance report](docs/m3-acceptance.md)); M4 complete: a durable multi-process devnet with transport, storage, sync and recovery, mempool, the node binary, leader reputation, and a performance baseline that meets every target set beforehand; M5 complete: the [spot order book](docs/orderbook.md) is specified, built, and running on the devnet and in the simulator, with validator-certified state roots, certified checkpoint sync, and read endpoints for books, accounts and trades; M6 complete: epochs with live validator-set changes and block timestamps (protocol version 2, the default for new chains)**. The stack is Rust.
The consensus protocol is pipelined HotStuff-2; its safety rules are model-checked
with TLA+ and TLC (`spec/tla/`). The domain types, certificate and block
validation, genesis, wire messages, the logical pacemaker, the crash-safe
safety rules, the block tree, and the pure consensus reducer are implemented; a
deterministic multi-node harness shows healthy commits and crash safety, and
the TLC `nolock.cfg` counterexample is replayed through real reducers and
refused by the lock. The deterministic adversarial simulator (M3) runs that
reducer on every node with a safety journal, block store, toy key-value
executor, seeded clients, network faults, crashes, and Byzantine validators,
and checks the safety invariants after every event. It is the consensus MVP,
not a deployable blockchain: the M4 node runtime runs validators over real sockets and disks, catches up lagging nodes, recovers from crashes, and fills blocks from a gossiped mempool fed over HTTP; the `sagittarius-node` binary and `scripts/devnet.py` run four validator processes locally. It is a devnet, not a production network: fixed membership, a spot exchange without a bridge or per-balance proofs, and a [performance baseline](docs/m4-baseline.md) measured on one host over loopback. Hyperliquid is a
product and architectural inspiration; Sagittarius does not claim HyperBFT
compatibility or equivalent performance.

## Design documents

New here? Start with the [overview for contributors](docs/overview.md) and
[CONTRIBUTING](CONTRIBUTING.md): the crates, how a transaction becomes a trade,
who owns what, and how to land a change with its decision record.

1. [Scope and architecture](docs/architecture.md) — MVP boundaries, modules, and execution integration.
2. [Consensus protocol](docs/protocol.md) — pipelined HotStuff-2 transition table and safety argument.
3. [Domain model](docs/domain-model.md) — entities, invariants, and validation ownership.
4. [Interface sketches](docs/interfaces.md) — language-neutral contracts and illustrative Rust types.
5. [Implementation plan](docs/implementation-plan.md) — milestones, dependencies, and acceptance criteria.
6. [Verification strategy](docs/verification.md) — invariant tests, simulation, and failure scenarios.
7. [Decisions and open questions](docs/decisions.md) — selected stack, unresolved choices, and sources.
8. [Roadmap and task breakdown](docs/planning.md) — epics, tasks, and subtasks per milestone.
9. [Spot order book](docs/orderbook.md) — M5 specification: units, orders, matching, fees, and state.

## Workspace

| Crate | Contents |
| --- | --- |
| `sagittarius-types` | Canonical codec, identifiers, validator sets and quorums, certificates, blocks, wire messages, and their verification behind the `Hasher`/`Verifier`/`Signer` traits; runtime contracts (`Executor`, `SafetyJournal`, `BlockStore`). No dependencies. |
| `sagittarius-crypto` | BLAKE3 domain-separated hashing, Ed25519 signing and ZIP-215 verification (single and batch), leader election |
| `sagittarius-config` | Canonical genesis config, chain ID, genesis validation, local node settings |
| `sagittarius-pacemaker` | Logical pacemaker: view entry on certificate evidence, view timer with backoff, HotStuff-2 leader wait, timeouts and timeout certificates. Depends on `types` only; no clock |
| `sagittarius-consensus` | Block tree: validated blocks above a pruning root, ancestry and committed-tip conflict checks, certificate index and `high_qc`, H1 evidence for conflicting QCs, bounded orphan buffering and fetch requests, pruning. The pure reducer `Engine::transition(state, input) -> (state, effects)` wiring pacemaker, safety rules, and tree to the transition table: V1, V2, Q1, N1, P2, C1, H1, finality, sync serving, restart. Depends on `types`, `safety`, and `pacemaker` Leader reputation (D-102 to D-104): the on-track leader follows from the chain's activity, with a backup proposer after timeouts. |
| `sagittarius-safety` | Safety rules (vote, lock, proposal, timeout), durable signing intents (persist, then sign, then release), journal record format, recovery, and halting. Depends on `types` only |
| `sagittarius-sim` | Test infrastructure: deterministic simulator. Virtual-time scheduler, seeded `xoshiro256**` randomness, crashable `SimNode` clusters, fault timelines (partitions, loss, duplication, reordering, GST), bounded per-sender lanes, external event sources, BLAKE3 trace chains with divergence reports, and replayable fixtures. Scenario nodes keep a safety journal, block store, executor, and transaction queue fed by seeded clients; Byzantine validators run as Twins or with behavior programs (withhold, delay, split, replay, corrupt, impersonate, flood). Every event is checked against the safety invariants; a catalog covers the M3 scenario matrix with a derived liveness bound after GST, and failing fixtures shrink automatically. The core depends on `types` only; the `scenarios` feature runs the real reducer |
| `sagittarius-execution` | Toy key-value executor (D-52): `Put`/`Delete` bodies on sender-scoped keys under the D-17 envelope, one receipt per entry (applied, stale, gapped, bad signature, malformed), a local state root over an incremental LtHash16 multiset hash (D-99), versioned snapshots for checkpoints (D-100), and a commit cursor with idempotent replay. Depends on `types` only; no I/O |
| `sagittarius-mempool` | Deterministic, bounded mempool: per-sender nonce lanes with signature and window checks, first-seen-wins deduplication, round-robin reaping of contiguous runs, in-flight holds for reaped and proposed transactions (expiry counted in views), eviction only of transactions waiting behind a nonce gap (D-110), refusals that need no signature before the signature check, and cleanup on commit. Depends on `types` only; no I/O |
| `sagittarius-network` | Validator transport (M4): length-framed messages with per-kind caps from genesis limits, Noise XX sessions bound to validator identities by a consensus-key signature, ordered per-peer sessions (the lower ID dials), bounded outbound queues that outlive reconnects, per-peer inbound lanes, and dial backoff with jitter. Tokio; not a core crate |
| `sagittarius-storage` | Durable storage (M4): a locked data directory bound to its chain; the safety journal (CRC-32C frames, synced before acknowledgment, torn tails cut, corruption refused, fail-closed on any I/O error, compaction); the `BlockStore` on `redb` with one durable transaction per finality batch and blocks read back only by anchored validation to a commit proof. A test-only `faults` feature adds crash points and disks that lose, tear, and corrupt writes. Not a core crate |
| `sagittarius-node` | The validator runtime (M4): recovery from the data directory (journal, block store, the newest executor checkpoint and replay above it), then one reducer on a Tokio task executing its effects over the transport, journal, store, toy executor, and timers; committed ranges served by the shared server; fetches routed to connected peers, accepting only the asked peer's answer; the mempool fed by gossip and an HTTP endpoint (`POST /tx`, `GET /tx/{id}`, `GET /status`). Also the `sagittarius-node` binary (`keygen`, `genesis`, `tx`, `run`), TOML configuration, 0600 key files, `tracing` logs, and Prometheus metrics at `GET /metrics` |
| `sagittarius-orderbook` | The spot order-book engine (M5, core): markets and assets from genesis, balances and supply, books in price-time priority, the in-block phases, matching with fees and self-trade prevention, mint and transfer, state elements with a per-block `LtHash16` commit, and the version 2 snapshot; specified in [`docs/orderbook.md`](docs/orderbook.md) |
| `sagittarius-testkit` | Test-only: deterministic keys, weighted networks, fixtures, in-memory mocks, golden-vector tests |

The web track (W1, D-191) is a bun workspace under `web/`: `web/app`, the trading app
(Next.js, shadcn/ui), and `web/sdk`, `@sagittarius/sdk`, the TypeScript encodings, digests and
signing, held to the golden vectors (D-192).

To start a devnet and Fathom, the web app, step by step, and to run every check CI runs, see
[docs/running.md](docs/running.md).

```sh
cargo test --workspace --locked                  # the toolchain is pinned in rust-toolchain.toml (D-189)
cargo clippy --workspace --all-targets --locked -- -D warnings
python3 scripts/check_core_deps.py               # core crates free of I/O dependencies
python3 scripts/check_adr.py                     # decision records, references, crate graph, core determinism, team files (D-179, D-187)
python3 scripts/review_gate.py local --title "..." --body-file pr.md   # the pull request form, before you open one (D-187)
python3 scripts/adr/regen.py                     # every file generated from the decision records, then every check
python3 scripts/rulesets.py --check              # branch protection on GitHub matches .github/rulesets/ (needs gh)
python3 tools/vectors/gen.py --check             # independent golden vectors; pip install -r tools/vectors/requirements.txt
cargo test -p sagittarius-orderbook --release --test throughput -- --ignored --nocapture   # order-book engine speed (D-122)
spec/tla/run.sh        # TLC safety model check; needs Java 11+, about an hour for all configurations
cargo run -p sagittarius-sim --release -- all      # the M3 demo: every scenario and saved fault trace
cargo run -p sagittarius-sim --release -- list     # scenarios; also: run NAME [--seed N] [--save PATH],
                                                   # replay PATH, sweep NAME --seeds N, minimize PATH
python3 scripts/devnet.py                          # four validator processes on the exchange; kill, restart, and check (--app key-value for the toy);
                                                   # from version 2 a fifth process joins and v3 leaves at the boundary;
                                                   # version 4 (both state commitments certified, wallet accounts) is the exchange's default
python3 scripts/devnet.py --keep                   # the same, left running (endpoints are printed)
python3 scripts/bench.py                           # performance baseline into docs/m4-baseline.md
(cd web && bun install && bun run --cwd sdk test)  # the web track (D-191): the TypeScript SDK against the golden vectors
(cd web && bun run --cwd app dev)                  # Fathom, the trading web app (W1, W2): the landing at localhost:3000,
                                                   # the markets at /markets; it reaches the node
                                                   # at SAGITTARIUS_NODE_API (default http://127.0.0.1:26700) through /api/node (D-180);
                                                   # SAGITTARIUS_GENESIS (genesis.hex) lets it sign orders and
                                                   # SAGITTARIUS_FAUCET_KEY_FILE (the devnet's client/consensus.key) funds keys (D-181)
(cd web/app && bun scripts/devnet-smoke.ts --node HOST:PORT --dir DEVNET_DIR)   # sign, submit, cancel through the proxy
(cd web/app && bun scripts/devnet-activity.ts --node HOST:PORT --dir DEVNET_DIR) # two accounts trading, for the screens
(cd web && bun run --cwd app build && bun run --cwd e2e e2e)  # end to end and axe against its own devnet (D-196);
                                                   # needs cargo build --release -p sagittarius-node
```

Running a validator by hand:

```sh
sagittarius-node keygen --out v0/keys              # prints the validator ID and public keys
sagittarius-node genesis --out genesis.hex --validator <consensus public key>:1 ... --app exchange --fund-key <client public key>
sagittarius-node run --config v0/node.toml         # see crates/node/src/config.rs for the fields
sagittarius-node tx --genesis genesis.hex --key client/consensus.key --nonce 0 --place 0:bid:6500000:1:gtc
curl -s localhost:26700/status; curl -s localhost:26700/metrics
sagittarius-node set-change propose --genesis genesis.hex --api 127.0.0.1:26700 --validator <key>:1 ... --out change.json   # D-173
sagittarius-node set-change sign --genesis genesis.hex --change change.json --key v0/keys/consensus.key --out v0.sig   # each current validator
sagittarius-node set-change submit --genesis genesis.hex --change change.json --signature v0.sig ... --api 127.0.0.1:26700
curl -s localhost:26700/book/0; curl -s localhost:26700/trades/0      # order-book reads (D-132)
```

CI (`.github/workflows/`) runs all of the above plus `cargo deny`; the full TLC
set runs nightly, and CI regenerates `docs/m3-acceptance.md` and fails if the
checked-in copy differs. CI also runs the four-validator devnet with a killed
and restarted node.
