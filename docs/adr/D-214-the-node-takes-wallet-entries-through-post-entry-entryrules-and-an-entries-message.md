---
id: D-214
title: The node takes wallet entries through POST /entry, holds them in the one mempool through EntryRules, gossips them in an Entries message, and serves agents in /account and /proof/agent
status: accepted
date: 2026-11-27
deciders: [maintainer]
area: node
kind: code
refines: [D-86, D-87, D-89, D-107, D-146, D-205, D-212]
supersedes: []
superseded_by: []
enforced_by:
  - node/tests/wallets::a_wallet_approves_an_agent_that_trades_through_any_node
  - node/tests/wallets::wallet_entry_gossip_is_checked_off_the_loop_and_a_forgery_mutes_its_peer
  - mempool/tests/entries::entries_are_admitted_in_their_own_lanes_by_the_same_rules
  - mempool/tests/entries::reaping_keeps_kind_bytes_counts_ancestry_and_commit_drops_dead_lanes
  - mempool/tests/entries::entries_share_the_pools_bounds
  - network::frame::tests::entries_gossip_is_a_version_4_message
  - scripts/devnet.py
  - web/sdk/scripts/wallet-check.ts
  - .github/workflows/ci.yml
---

# D-214: The node takes wallet entries through POST /entry, holds them in the one mempool through EntryRules, gossips them in an Entries message, and serves agents in /account and /proof/agent

## Context and problem

Protocol version 4 adds wallet actions (kind `0x02`) and agent transactions
(kind `0x03`) (D-212). The node, though, knew only transactions and set
changes:

- **The mempool can't decode them.** It is a core crate that may depend on
  `sagittarius-types` alone (D-89), and its lanes are keyed by account.
- **Gossip can't carry them.** Gossip and mempools carry bare transactions
  without a kind byte (D-157), and a bare transaction's first byte can be
  0x02 or 0x03.
- **Clients can't submit them.** `POST /tx` takes bare transactions.
- **Reads don't show them.** No read showed an account's agents.

## Options considered

1. **The mempool.**
   - a. One pool, lanes keyed by a `Lane` (an account, or an account and
     an agent), and an `EntryRules` trait in `sagittarius-types` that the
     node implements over the exchange.
   - b. A second pool in the node for wallet entries.
2. **Gossip.**
   - a. A new message, `Entries`, tag `0x0C`, version 4 only, carrying
     entries with their kind byte.
   - b. On version 4, every gossiped entry carries its kind byte.
3. **Submission.**
   - a. `POST /entry`, for a whole entry, kind byte first.
   - b. One route per kind.
4. **Reads.**
   - a. Agents in `GET /account/{id}`, and a proof route.
   - b. A separate agents route.

## Decision

1a, 2a, 3a and 4a, decided 2026-11-27 (W4.5).

- **`EntryRules`** has three methods:
  - `identify`: an entry's ID, lane and nonce, from its bytes alone;
  - `next_nonce`: the lane's committed nonce, or why the entry can't be
    admitted now (an agent unknown, approved again, or expired by the
    latest executed block's time);
  - `verify`: its signature.
- **One mempool.** Every refusal that needs no signature comes before the
  signature check (D-110). Bounds, eviction, expiry and reaping (D-86,
  D-110, D-143, D-144) apply to every lane alike.
  - The node's rules also refuse an agent transaction whose body holds
    anything but places and cancels.
  - A lane whose agent is gone or expired is dropped after the block that
    ends it.
  - A committed approval or revocation also ends the agent's lane, since
    nothing held under the old approval can apply.
- **Off the event loop (D-107).** `POST /entry` and `Entries` gossip are
  checked first: agent signatures as one batch into the signature cache,
  and wallet signatures one by one.
  - A submission that doesn't verify never reaches the runtime.
  - A gossiped message with such an entry is dropped and mutes its peer
    for a minute (D-146).
- **The transport** caps an `Entries` frame as it caps `Transactions`.
- **Reads.**
  - `GET /account/{id}` lists the account's agents.
  - `GET /proof/agent/{account}/{agent}` proves an agent's record, or its
    absence, against the newest certified tree (D-205).
  - `GET /tx/{id}` finds both kinds.
  - An agent's fills are the wallet account's (D-133).

## Consequences

- **Good.** One set of mempool rules and limits for every kind.
- **Good.** The mempool stays free of the exchange.
- **Good.** Agent signatures cost the event loop a cache hit, as
  transactions do.
- **Bad.** An agent cannot trade until its approval commits: the mempool
  refuses it before then. The app waits for the approval's receipt.
- **Bad.** A wallet action's signature is checked twice, off the loop and
  again at admission, because wallet signatures are not cached. Wallet
  actions are rare.

## Confirmation

- **`node/tests/wallets`, end to end on a four-node version 4 chain:**
  - an agent transaction is refused before its approval;
  - a wallet approves at one node and every node commits it and lists the
    agent;
  - the agent trades through another node, and the fill is the wallet
    account's;
  - another approval, a forged signature and a transfer are refused;
  - the agent's record is proven under a certificate checked against the
    genesis set;
  - after a revocation at a third node, every node refuses the agent and
    the record is proven absent;
  - gossip: a valid `Entries` message is admitted everywhere, and one with
    a forged wallet action mutes its peer, whose next gossip is dropped.
- **`mempool/tests/entries`:**
  - lanes, and the refusal order (no signature for a duplicate, a stale or
    taken nonce, or the application's refusal);
  - reaping keeps kind bytes and counts the ancestry's entries;
  - in-flight marks;
  - a dead lane dropped;
  - shared bounds.
- **`network::frame::tests::entries_gossip_is_a_version_4_message`**:
  the frame cap, and the message refused before version 4.
- **`scripts/devnet.py --protocol-version 4`, in CI.** Version 4 nodes
  run every devnet check: a set change, a validator killed and restored
  from its checkpoint, both commitments certified across the epoch
  boundary.
