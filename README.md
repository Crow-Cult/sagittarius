# Sagittarius

Sagittarius is a blockchain engine intended to support an on-chain order book.
The first milestone is a Byzantine fault tolerant (BFT) consensus MVP: validators
agree on an ordered sequence of blocks, with deterministic execution and replay.
The matching engine will be a separate, later execution module.

Status: **M0 complete; M1 domain types in progress**. The stack is Rust. The
consensus protocol is pipelined HotStuff-2; its safety rules are model-checked
with TLA+ and TLC (`spec/tla/`). This repository does not yet contain a consensus
implementation. Hyperliquid is a
product and architectural inspiration; Sagittarius does not claim HyperBFT
compatibility or equivalent performance.

## Design documents

1. [Scope and architecture](docs/architecture.md) — MVP boundaries, modules, and execution integration.
2. [Consensus protocol](docs/protocol.md) — pipelined HotStuff-2 transition table and safety argument.
3. [Domain model](docs/domain-model.md) — entities, invariants, and validation ownership.
4. [Interface sketches](docs/interfaces.md) — language-neutral contracts and illustrative Rust types.
5. [Implementation plan](docs/implementation-plan.md) — milestones, dependencies, and acceptance criteria.
6. [Verification strategy](docs/verification.md) — invariant tests, simulation, and failure scenarios.
7. [Decisions and open questions](docs/decisions.md) — selected stack, unresolved choices, and sources.
8. [Roadmap and task breakdown](docs/planning.md) — epics, tasks, and subtasks per milestone.

## Workspace

| Crate | Contents |
| --- | --- |
| `sagittarius-types` | Domain newtypes, quorum arithmetic, validator sets, canonical codec |
| `sagittarius-crypto` | BLAKE3 domain-separated hashing, Ed25519 signing and strict verification |

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
spec/tla/run.sh        # TLC safety model check; needs Java 11+, about an hour for all configurations
```

Further crates (`config`, `safety`, `pacemaker`, `consensus`, `sim`, ...) are added
as their milestones start; see the [implementation plan](docs/implementation-plan.md).
