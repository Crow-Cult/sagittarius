# Sagittarius

Sagittarius is a blockchain engine intended to support an on-chain order book.
The first milestone is a Byzantine fault tolerant (BFT) consensus MVP: validators
agree on an ordered sequence of blocks, with deterministic execution and replay.
The matching engine will be a separate, later execution module.

Status: **design and planning**. This repository does not yet contain a consensus
implementation. Hyperliquid is a product and architectural inspiration; Sagittarius
does not claim HyperBFT compatibility or equivalent performance.

## Design documents

1. [Scope and architecture](docs/architecture.md) — MVP boundaries, modules, and execution integration.
2. [Domain model](docs/domain-model.md) — entities, invariants, and validation ownership.
3. [Interface sketches](docs/interfaces.md) — language-neutral contracts and illustrative Rust types.
4. [Implementation plan](docs/implementation-plan.md) — milestones, dependencies, and acceptance criteria.
5. [Verification strategy](docs/verification.md) — invariant tests, simulation, and failure scenarios.
6. [Decisions and open questions](docs/decisions.md) — proposed defaults, unresolved choices, and sources.

Start with the architecture and decision register. Protocol-specific voting,
locking, timeout, and commit transitions must be specified together before the
consensus implementation begins. Rust is a recommendation, not a selected language.
