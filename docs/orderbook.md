# Spot order book: specification (E5.1)

Status: specification for M5, decisions D-111 to D-118 (selected 2026-11-07). The
order book is an `Executor` (architecture, "Future order-book integration"): it
applies finalized blocks only, in height order, and nothing in it reads a clock,
uses floating point, calls out, or iterates an unordered map. Consensus is
unchanged. Golden vectors for every encoding below, and one block worked by hand,
come from the Python generator (`crates/orderbook/tests/vectors/orderbook.txt`).
The engine is the `sagittarius-orderbook` crate (E5.2, D-119 to D-122).

## Units and arithmetic (D-111)

Every amount is an integer. There are no decimals on the result path.

```text
asset      = id u32 ‖ symbol Bytes (1 to 16 bytes) ‖ decimals u8     (decimals: display only)
amount     = u64 in the asset's base units
market     = id u32 ‖ base asset u32 ‖ quote asset u32
             ‖ lot_size u64      base units per lot            (> 0)
             ‖ tick_value u64    quote units per lot per tick  (> 0)
             ‖ min_lots u64      smallest order                (> 0)
             ‖ maker_fee_bps u16 ‖ taker_fee_bps u16           (each <= 1,000)
price      = u64 ticks (>= 1);   size = u64 lots (>= 1)
base(q)    = q · lot_size
quote(p,q) = p · q · tick_value
```

`base` and `quote` are computed in `u128`; an order whose amounts do not fit in
`u64` is rejected (`Overflow`). Notional is exact by construction: a tick is
defined per lot, so no division happens when trading. The only rounding is in
fees.

Example: BTC with 8 decimals, USDC with 6. `lot_size` 10,000 (0.0001 BTC) and
`tick_value` 1 (one micro-USDC per lot) give a price step of 0.01 USDC per BTC. A
bid for 2 lots at 6,500,000 ticks (65,000.00 USDC per BTC) locks
`6,500,000 · 2 · 1` = 13,000,000 micro-USDC, which is 13 USDC for 0.0002 BTC.

## Accounts, assets and deposits (D-116)

An account is `account_id = BLAKE3(AccountId domain, public key)`, as in D-17.
Each account holds, per asset, `available` and `locked` balances. Every asset has
a total `supply`; for every asset at every height:

```text
Σ over accounts (available + locked) = supply          (conservation)
```

Because `supply <= u64::MAX`, no balance can overflow. Funds enter in two ways:

- **Genesis balances**, listed in the application genesis below.
- **Mint**, signed only by the genesis-named faucet key (devnet). A mint that
  would push `supply` past `u64::MAX` is rejected. A bridge replaces the faucet
  later.

`Transfer` moves available funds between accounts; the recipient need not exist
yet.

## Markets (D-117)

Markets are fixed in the application genesis, with the parameters above.
Changing them needs a new genesis until epoch reconfiguration exists.

## Transactions

The envelope is D-17's (sender, nonce, body, signature). The body is a
canonical list of at most 16 actions:

```text
Body   = u32 count ‖ Action × count
Action = 0x00 Place    ‖ market u32 ‖ side u8 ‖ price u64 ‖ size u64 ‖ tif u8
       | 0x01 Cancel   ‖ market u32 ‖ order_id OrderId
       | 0x02 Transfer ‖ asset u32 ‖ to [32] ‖ amount u64
       | 0x03 Mint     ‖ asset u32 ‖ to [32] ‖ amount u64
side   = 0x00 bid | 0x01 ask
tif    = 0x00 good-till-cancel | 0x01 immediate-or-cancel | 0x02 post-only
OrderId = height u64 ‖ tx_index u32 ‖ action_index u16
```

Any other tag, a trailing byte, or more than 16 actions makes the body
`Malformed` (D-61: the nonce still advances). Each action succeeds or fails on
its own; a transaction is not atomic across its actions.

An order's ID is the position of the action that placed it. It is also its time
priority (D-21): lower is older.

## Order types (D-113)

| Type | Behavior |
| --- | --- |
| Good-till-cancel (GTC) | Matches what it crosses; the remainder rests on the book |
| Immediate-or-cancel (IOC) | Matches what it crosses; the remainder is cancelled. A market order is an IOC with a worst acceptable price |
| Post-only | Rejected (`WouldTake`) if it would cross the best opposite order; otherwise rests whole |
| Cancel | Removes a resting order of the sender's; unknown order: `UnknownOrder`, someone else's: `NotOwner` |

## Block execution (D-112)

The leader chooses the order of a block's transactions. To limit what that buys
it, execution runs in phases.

1. **Admission, in block order.** For each payload entry: decode, signature,
   nonce, body (D-61). Failures get their receipt and no actions run. Valid
   transactions advance their nonce and contribute their actions, each tagged
   with its `(tx_index, action_index)`.
2. **Phase A, in block order:** `Mint`, `Transfer` and `Cancel`.
3. **Phase B, in block order:** post-only `Place`.
4. **Phase C, in block order:** GTC and IOC `Place`.

So makers can always withdraw or refresh quotes before a taker in the same block
reaches them. A cancel of an order placed in the same block runs before that
order exists and gets `UnknownOrder`. Front-running is reduced, not removed: the
leader still orders takers among themselves. A per-block batch auction remains
an option for a later protocol version.

## Placing and matching

A `Place` is checked in this order; the first failure is its result and changes
nothing:

1. Market exists (`UnknownMarket`); `price >= 1`, `size >= min_lots`
   (`TooSmall`); amounts fit `u64` (`Overflow`).
2. For GTC and post-only: the account has fewer than 1,000 open orders and the
   side fewer than 100,000 (`TooManyOrders`, `BookFull`; D-118).
3. Post-only only: it would not cross (`WouldTake`).
4. Lock: a bid locks `quote(price, size)`, an ask locks `base(size)`, from
   `available` (`InsufficientBalance`).

Matching then takes resting orders on the other side whose price crosses
(asks at or below a bid's price, bids at or above an ask's), best price first,
then lowest order ID. Each fill trades at the **resting order's price**.

- **Self-trade (D-114):** a resting order of the same account is cancelled (its
  lock released) and matching continues; it is not a fill.
- **Match limit:** an order touches at most 1,000 resting orders, fills and
  self-trade cancels together. Past that its remainder is cancelled
  (`MatchLimit`), even for GTC, so the book never rests crossed.
- **Remainder:** GTC rests at its price; IOC is cancelled; post-only never
  reaches matching.

### Settlement of one fill (D-115)

For `f` lots at the resting price `m`, with `B = base(f)` and `Q = quote(m, f)`,
and `fee(x, bps) = ceil(x · bps / 10,000)`:

| | Taker bids at `p` | Taker asks |
| --- | --- | --- |
| Taker gives | `Q` from locked, and `quote(p, f) − Q` returns to available | `B` from locked |
| Taker gets | `B − fee(B, taker_bps)` base | `Q − fee(Q, taker_bps)` quote |
| Maker gives | `B` from its locked base | `Q` from its locked quote |
| Maker gets | `Q − fee(Q, maker_bps)` quote | `B − fee(B, maker_bps)` base |

Fees are paid in the asset received, rounded up, and credited to the
genesis-named fee account. Locks are exact: a resting order locks
`remaining · lot_size` (ask) or `quote(price, remaining)` (bid), so cancelling
releases exactly that. No per-transaction fee is charged; spam is bounded by the
D-86 sender lanes and the D-118 caps.

## Receipts

Each transaction keeps its D-61 status. An applied transaction also lists one
result per action, in action order:

```text
ActionResult = 0x00 Done                                        (mint, transfer, cancel)
             | 0x01 Placed ‖ order_id ‖ filled u64 ‖ rested u64 ‖ Vec<Fill> ‖ end u8
             | 0x02 Rejected ‖ reason u8
Fill  = maker OrderId ‖ maker [32] ‖ price u64 ‖ size u64 ‖ taker_fee u64 ‖ maker_fee u64
end   = 0x00 rested or filled | 0x01 IOC remainder cancelled | 0x02 MatchLimit
reason = 0 UnknownMarket | 1 UnknownAsset | 2 TooSmall | 3 Overflow | 4 TooManyOrders
       | 5 BookFull | 6 WouldTake | 7 InsufficientBalance | 8 UnknownOrder | 9 NotOwner
       | 10 Unauthorized | 11 ZeroAmount
```

`Transfer` and `Mint` check, in order: the faucet (mint only, `Unauthorized`), a
known asset (`UnknownAsset`), a positive amount (`ZeroAmount`), then funds
(`InsufficientBalance`) or the supply cap (`Overflow`). A transfer to oneself
succeeds and changes nothing. A cancel of an order in another market is
`UnknownOrder`.

Self-trade cancels appear in the fill list with `size` 0 so a client sees why
its order disappeared.

## Wallet accounts and agents (W4, D-209, D-212)

From protocol version 4 an Ethereum or Solana wallet owns an account, and approves Ed25519
**agent keys**, one per browser, that place and cancel orders for it without a wallet prompt.
Agents never move funds. Key accounts (D-17) are unchanged. Version 4 is version 3 with two
more payload entry kinds, one more state element, and two more receipts; it needs the
exchange.

### Accounts

```text
scheme          = 0x01 Ethereum ‖ address [20]           (the last 20 bytes of Keccak-256 of the public key)
                | 0x02 Solana   ‖ address [32]           (an Ed25519 public key, canonical, not small-order, D-142)
wallet_account  = BLAKE3(WalletAccountId domain, scheme u8 ‖ address)
```

A different domain from D-17's `account_id`, so no wallet account is ever a key account.
A wallet account's nonce is the ordinary nonce element (`0x01`) under its ID; its balances
and orders are those of any account. Anyone may `Transfer` or `Mint` (the faucet) to it.

### Payload entries

```text
Payload v4 entry = 0x00 ‖ Transaction | 0x01 ‖ SetChange
                 | 0x02 ‖ WalletAction                      (from version 4)
                 | 0x03 ‖ AgentTransaction                  (from version 4)

WalletAction     = scheme u8 ‖ address ‖ nonce u64 ‖ action ‖ proof
action           = 0x00 Approve ‖ agent [32] ‖ name Bytes
                 | 0x01 Revoke  ‖ agent [32]
proof            = r [32] ‖ s [32] ‖ v u8                   (Ethereum)
                 | format u8 ‖ signature [64]               (Solana; 0x00 off-chain message v1, 0x01 raw text)
wallet_action_id = BLAKE3(WalletAction domain, context ‖ scheme u8 ‖ address ‖ nonce u64 ‖ action)

AgentTransaction = account [32] ‖ agent [32] ‖ approval u64 ‖ nonce u64 ‖ body Bytes ‖ signature [64]
AgentPreimage    = context ‖ account [32] ‖ agent [32] ‖ approval u64 ‖ nonce u64 ‖ body Bytes
agent_tx_id      = BLAKE3(AgentTransaction domain, AgentPreimage)
signature        = Ed25519(BLAKE3(AgentSignature domain, AgentPreimage))
```

- `nonce` in a wallet action is the wallet account's next nonce; in an agent transaction,
  the agent's own next nonce (D-212). `approval` is the wallet nonce of the approval the
  agent acts under.
- `agent` is an Ed25519 public key, canonical and not small-order (D-142).
- `name` is 1 to 32 bytes from `A-Z a-z 0-9`, space, `.`, `_` and `-`, so it cannot add a
  line or a control character to the text a wallet shows (D-212).
- `body` is the exchange's transaction body above; an agent may carry only `Place` and
  `Cancel` actions.
- Anything else (another scheme, a bad key, a bad name, a `v` other than 27 or 28, a
  `format` other than 0 or 1, a trailing byte) does not decode: `Malformed`, and nothing
  advances. Entries of kinds 2 and 3 before version 4 are `Malformed` too.

### What the wallet signs

**Ethereum: EIP-712 typed data** (`eth_signTypedData_v4`), with no `chainId` in the domain
(D-212): the Sagittarius chain is named in the message, and wallets sign on any network.

```text
EIP712Domain(string name,string version)                          name "Sagittarius", version "1"
ApproveAgent(bytes32 chain,uint64 accountNonce,bytes32 agent,string agentName,string notice)
RevokeAgent(bytes32 chain,uint64 accountNonce,bytes32 agent)
notice = "This key can place and cancel orders for 30 days. It cannot move funds."
digest = Keccak-256(0x19 ‖ 0x01 ‖ domainSeparator ‖ hashStruct(message))
```

`chain` is the 32-byte chain ID of the context. The check: `r` and `s` in `[1, n − 1]`,
`s ≤ n / 2` (no malleable twin), recover the public key from `digest` with `v − 27`, and
its address must be the entry's `address`. Contract wallets (ERC-1271) cannot be checked
from this chain and are not supported.

**Solana: one canonical text**, UTF-8, lines joined by `\n`, no trailing newline, hex in
lower case, numbers in decimal:

```text
Approve:  Sagittarius: approve an agent key for this account
          Chain: <chain id, 64 hex>
          Account nonce: <nonce>
          Agent: <agent key, 64 hex>
          Agent name: <name>
          This key can place and cancel orders for 30 days. It cannot move funds.

Revoke:   Sagittarius: revoke an agent key of this account
          Chain: <chain id, 64 hex>
          Account nonce: <nonce>
          Agent: <agent key, 64 hex>
```

The signed bytes are, by `format` (D-212):

```text
0x00  off-chain message v1: "\xffsolana offchain" ‖ 0x01 (version) ‖ 0x01 (one signer) ‖ address [32] ‖ text
0x01  raw text:              text                     (signMessage, for wallets without off-chain messages)
```

The signature is checked as Ed25519 over those bytes, under the same ZIP-215 rules as every
other signature (D-137), with `address` as the key.

### State

```text
0x05 ‖ account [32] ‖ agent [32] ‖ approval u64 ‖ expires_at u64 ‖ nonce u64 ‖ name Bytes      (an agent, from version 4)
```

Its commitment version 2 key is `0x05 ‖ account [32] ‖ agent [32]`, so a browser can prove
which agents an account has, or that a key is not one. Both commitments hold it. A version 4
snapshot is `0x05 ‖ contents ‖ agents ‖ System`: the exchange contents as before, then the
agents, `u32`-counted in key order, each its element without the tag (version 2 and 3 chains
keep `0x04 ‖ contents ‖ System`).

### Admission, in block order (D-112)

Both kinds are admitted in the block's first phase with transactions, in block order, so an
approval or a revocation earlier in a block applies to agent transactions after it. Times are
the block's timestamp `t` (D-138); `AGENT_LIFETIME` = 30 days = 2,592,000,000 ms;
`MAX_AGENTS` = 8.

A wallet action is checked: decode; signature (`BadSignature`); the wallet account's nonce
(stale or gapped, as for a transaction). Then its nonce advances and:

- **Approve.** First every agent of the account with `expires_at ≤ t` is removed. If `agent`
  is already an agent of the account, its record is replaced; otherwise, with `MAX_AGENTS`
  agents left, the outcome is `TooManyAgents` and nothing else changes. The record is
  `approval` = this action's nonce, `expires_at` = `t + AGENT_LIFETIME`, `nonce` = 0, `name`.
- **Revoke.** The agent's record is removed: `Revoked`, or `UnknownAgent` when there is none.

An agent transaction is checked: decode; signature (`BadSignature`); the agent's record for
`account` (`UnknownAgent` when there is none, `OtherApproval` when its `approval` differs,
`Expired` when `expires_at ≤ t`; nothing advances); the agent's nonce (stale or gapped).
Then the agent's nonce advances and the body is decoded (`Malformed`) and scoped: any action
other than `Place` and `Cancel` refuses the whole body (`NotPermitted`). Otherwise its
actions run as a transaction's, for `account`: its orders are the account's, and any agent
of the account may cancel them.

Transactions signed under one approval do not verify under another, so re-approving a
revoked key starts a fresh nonce without reviving its old transactions.

### Receipts

```text
Receipt v4 = … | 0x06 ‖ refusal u8      agent transaction: 0 UnknownAgent | 1 OtherApproval
                                         | 2 Expired | 3 NotPermitted
               | 0x07 ‖ outcome u8      wallet action: 0 Approved | 1 Revoked
                                         | 2 TooManyAgents | 3 UnknownAgent
```

An applied agent transaction's receipt is `0x00` with its action results, as a
transaction's.

### Submission, mempool and gossip (W4.5, D-214)

- **Submission.** `POST /entry` with `{"entry": "<hex>"}`: the whole payload entry, kind
  byte first. The node checks it off its event loop (D-107) and refuses one that does not
  decode or whose signature does not verify before it reaches the mempool. It answers as
  `POST /tx` does (`id`, `admitted` or `known`), and `GET /tx/{id}` finds either kind by
  its ID (`wallet_action_id`, `agent_tx_id`).
- **Lanes.** A wallet action's lane is its wallet account's, an agent transaction's the
  pair (account, agent); each is sequenced by its own nonce, with the mempool's bounds,
  eviction and expiry (D-86, D-110, D-143) applying to them as to transactions. The
  mempool, a core crate, does not decode them: the node gives it the exchange's rules
  through `EntryRules` (`sagittarius-types`), which name an entry's ID, lane and nonce,
  give the lane's committed nonce, and check the signature.
- **Refused before the signature.** An agent transaction whose agent is not approved
  (approval not yet committed, or revoked), was approved again since, or expired by the
  latest executed block's time, and one whose body holds anything but places and cancels.
  A client therefore waits for its approval to commit before its agent trades.
- **Gossip.** Kinds 2 and 3 travel in their own message, `ConsensusMsg::Entries` (tag
  `0x0C`, version 4 only), with their kind byte, admitted by the same rules and never
  forwarded (D-87); one entry that does not decode or verify drops the message and mutes
  its peer for a minute (D-146). Agent signatures are checked as a batch into the
  signature cache before the event loop sees them.
- **Proposals.** Reaped entries keep their kind byte; a block's entries move their lanes
  as transactions move theirs (D-144); a lane whose agent is gone or expired is dropped
  from the mempool after the block that ends it.
- **Reads.** `GET /account/{id}` lists the account's `agents` (key, name, approval,
  `expires_at`, nonce). `GET /proof/agent/{account}/{agent}` proves an agent's record, or
  its absence, against the newest certified tree, as `/proof/account` does (D-205).
- **Fills.** An agent's fills are the wallet account's in `/account/{id}/trades` (D-133).

### Domains

| Domain | Context string |
| --- | --- |
| WalletAccountId | `sagittarius 2026-11-26 v0 wallet-account-id` |
| WalletAction | `sagittarius 2026-11-26 v0 wallet-action` |
| AgentTransaction | `sagittarius 2026-11-26 v0 agent-transaction` |
| AgentSignature | `sagittarius 2026-11-26 v0 agent-signature` |

Golden vectors: `crates/orderbook/tests/vectors/wallets.txt`, written by the independent
reference in `tools/vectors/gen.py` (its own Keccak-256, secp256k1 with RFC 6979 and EIP-712
encoder, checked against EIP-712's published example): account IDs of both schemes, every
encoding above, the typed data hashes and the Solana texts and envelopes, signatures from
fixed keys, an agent record and its key and leaf, and forgeries that must fail (a high `s`,
another address, another chain, a name with a newline, the raw text under the envelope
format).

## Stake, evidence and slashing (M9, D-217 to D-220)

From protocol version 5 every validator's power is backed by a bond. Power still comes from
D-149's signed set changes. A validator caught signing two conflicting statements for one
slot loses part of its bond, which is burnt, and its key leaves the set for good. Version 5
is version 4 with two more payload entry kinds, two more transaction actions, two more
wallet actions, seven more state elements, two more receipts and a bond section in genesis.
It needs the exchange. Specified in E9.2; nodes run it from E9.3 (D-221, evidence) and E9.4
(D-222, registration, bonds and release).

### Genesis

```text
ExchangeGenesis v5 = ExchangeGenesis ‖ BondGenesis
BondGenesis        = bond_asset u32 ‖ min_bond u64 ‖ evidence_window_ms u64 ‖ unbonding_ms u64
                     ‖ Vec<validator [32] ‖ operator [32] ‖ bond u64>   (IDs strictly ascending)
```

- **The bond asset** is any genesis asset. The devnet adds `STAKE` (0 decimals) with no
  market (D-217).
- **Windows.** `evidence_window_ms` is W, `unbonding_ms` is U, and `U > W`. The defaults
  are W = 14 days and U = 15 days; the devnet uses minutes (D-218).
- **Genesis validators.** The list registers each one, with its operator account and its
  bond, which must be at least `min_bond`. It names exactly the genesis validators. Bonds
  count towards the bond asset's supply.
- **Constants.** `FREEZE` = 2 × W (D-220). `FLOOR` = 50,000,000 ppb (5%), `MULTIPLIER` = 3,
  `CAP` = 1,000,000,000 ppb (D-219).

### Payload entries

```text
Payload v5 entry = … | 0x04 ‖ Evidence | 0x05 ‖ Registration          (from version 5)

Registration     = validator_key [32] ‖ operator [32] ‖ signature [64]
RegistrationStmt = context ‖ validator_key [32] ‖ operator [32]
signature        = Ed25519(BLAKE3(OperatorRegistration domain, RegistrationStmt))
registration_id  = BLAKE3(Registration domain, RegistrationStmt)

Evidence         = offender_key [32] ‖ epoch u64 ‖ validators Vec<ValidatorEntry> ‖ offence
offence          = 0x00 Proposals   ‖ round u64 ‖ block_a [32] ‖ sig_a [64] ‖ block_b [32] ‖ sig_b [64]
                 | 0x01 Votes       ‖ view u64  ‖ block_a [32] ‖ sig_a [64] ‖ block_b [32] ‖ sig_b [64]
                 | 0x02 StateClaims ‖ height u64 ‖ commitment u8 ‖ claim_a ‖ sig_a [64] ‖ claim_b ‖ sig_b [64]
claim            = block_id [32] ‖ state_root [32] [‖ next_set_hash [32]   (boundary heights only)]
evidence_id      = BLAKE3(Evidence domain, context ‖ Evidence)
```

- **The signed statements are rebuilt** from the evidence under this chain's context, so
  evidence from another chain never verifies:
  - `ProposalStatement = context ‖ epoch ‖ round ‖ block`;
  - `VoteStatement = context ‖ epoch ‖ view ‖ block`;
  - `StateStatement = context ‖ epoch ‖ height ‖ block_id ‖ commitment ‖ state_root [‖ next_set_hash]`.

  Each is checked under its usual domain (proposal-, vote- and state-signature).
- **One slot per encoding.** The two statements share their slot by construction: one
  round, one view, or one height and commitment. "Different slots" cannot be encoded.
- **Timeouts and set-change signatures have no offence tag.** One view's timeouts sign the
  same bytes, and signing two candidate sets is honest (D-218).
- **Decoding refuses (`Malformed`):**
  - `a ≥ b` as bytes (`block_a ≥ block_b`, or `claim_a ≥ claim_b`): identical statements,
    and the second encoding of one offence;
  - a commitment other than 1 or 2;
  - a state claim's height outside epoch `epoch` (`(height − 1) / L ≠ epoch`), or of 0;
  - a set that is not valid as genesis requires;
  - an offender key that is not canonical (D-142);
  - a trailing byte.
- **Registrations.** `validator_key` is canonical (D-142). `operator` is any account: a key
  account (D-17) or a wallet account (D-209). Anyone may submit a registration; it carries
  no nonce, since a key registers once.

### Transaction actions and wallet actions

```text
Action v5   = … | 0x04 Bond   ‖ validator [32] ‖ amount u64
                | 0x05 Unbond ‖ validator [32] ‖ amount u64
action (wallet, v5) = … | 0x02 Bond ‖ validator [32] ‖ amount u64
                        | 0x03 Unbond ‖ validator [32] ‖ amount u64
```

- **`validator` is a validator ID** (`BLAKE3(ValidatorId domain, key)`). Amounts are in the
  bond asset's smallest units. An amount of 0 decodes and is refused as `ZeroAmount` (D-222).
- **Who sends them.** A key account sends them in a transaction (phase A, beside `Transfer`).
  A wallet account sends them as wallet actions (at admission, beside approvals). An agent
  may not: `NotPermitted`. Before version 5 they do not decode.
- **What the wallet signs.**
  - Ethereum, the same EIP-712 domain as W4's:

    ```text
    BondStake(bytes32 chain,uint64 accountNonce,bytes32 validator,uint64 amount,string notice)
    UnbondStake(bytes32 chain,uint64 accountNonce,bytes32 validator,uint64 amount)
    notice = "Bonded funds back this validator. Some or all are burnt if it signs conflicting statements."
    ```

  - Solana, the same two formats as W4's, over the text:

    ```text
    Bond:    Sagittarius: bond stake to a validator      Unbond: Sagittarius: unbond stake from a validator
             Chain: <chain id, 64 hex>                           Chain: <chain id, 64 hex>
             Account nonce: <nonce>                              Account nonce: <nonce>
             Validator: <validator ID, 64 hex>                   Validator: <validator ID, 64 hex>
             Amount: <smallest units>                            Amount: <smallest units>
             Bonded funds back this validator. Some or all are burnt if it signs conflicting statements.
    ```

### State

```text
0x06 ‖ validator [32] ‖ operator [32]                                   registration
0x07 ‖ validator [32] ‖ bonded u64                                      bond (> 0)
0x08 ‖ validator [32] ‖ requested_at u64 ‖ amount u64                   unbonding funds (> 0)
0x09 ‖ validator [32] ‖ epoch u64 ‖ power u64 ‖ total u64 ‖ offence_time u64
     ‖ base u64 ‖ rate_ppb u32 ‖ slashed u64                            a caught key, for good
0x0A ‖ validator [32] ‖ served_until u64                                end of the last epoch served
0x0B ‖ asset u32 ‖ burnt u64                                            burnt total (> 0)
0x0C ‖ epoch u64 ‖ set_hash [32] ‖ total_power u64 ‖ ended_at u64       an epoch within the window
```

- **Commitment version 2 keys** are each element's tag and the fields before its first
  value:
  - `0x06 ‖ validator`, `0x07 ‖ validator`, `0x08 ‖ validator ‖ requested_at`;
  - `0x09 ‖ validator`, `0x0A ‖ validator`, `0x0B ‖ asset`, `0x0C ‖ epoch`.
- **Zero means not yet.** `offence_time` 0 means the offence's epoch has not ended;
  `ended_at` 0 means the epoch is current.
- **The epoch record** `0x0C` is written when an epoch starts (epoch 0 at genesis). It is
  removed once `t − ended_at > W`.
- **Conservation** for the bond asset becomes:
  Σ (available + locked) + Σ bonded + Σ unbonding = supply. Burning lowers `supply` and
  raises `burnt` by the same amount.
- **The version 5 snapshot** is `0x06 ‖ contents ‖ agents ‖ accountability ‖ System`.
  `accountability` holds the seven kinds in tag order, each `u32`-counted in key order and
  each element without its tag.

### Execution, in block order (D-112)

`t` is the block's timestamp, `e` its epoch, and L the epoch length.

1. **Release, before admission.** Each unbonding entry `(v, requested_at, amount)`, in key
   order, returns to `v`'s operator's available balance when all of these hold:
   - `v` is in neither the current set nor the pending one;
   - `v` is not frozen;
   - `t ≥ max(requested_at, served_until(v)) + U`.

   Expired epoch records are removed.
2. **Registration**, at admission: decode (`Malformed`), then signature (`BadSignature`),
   then:
   - `Removed` if the key was caught;
   - `AlreadyRegistered` if it has a registration;
   - otherwise `Registered`, and the element is written.
3. **Bond and Unbond.** For a transaction, in phase A; for a wallet action, at admission
   after its signature and nonce. Checked in order:
   - **Bond:** `NotOperator` (no registration naming the sender), `KeyRemoved` (the key
     was caught), `ZeroAmount`, `InsufficientBalance`. Then the amount moves from available
     to `bonded`.
   - **Unbond:** `NotOperator`, `ZeroAmount`, `InsufficientBond`. Then the amount moves
     from `bonded` to the unbonding entry `(v, t)`, added to it if one exists.
   - An unbond is allowed while frozen; the funds stay frozen.
4. **Evidence**, at admission, cheapest checks first (D-110):
   - decode (`Malformed`);
   - `UnknownEpoch` if `epoch > e`;
   - `TooOld` if there is no record `0x0C` for `epoch`, or it has ended and
     `t − ended_at > W`;
   - `WrongSet` if `BLAKE3(ValidatorSet domain, epoch ‖ validators)` is not its
     `set_hash`;
   - `NotMember` if no entry has `offender_key`;
   - `AlreadyCaught` if the key was caught;
   - both signatures, checked as one batch (`BadSignature`, D-137).

   Then the offender `o` is caught (`Slashed`):
   - its record is written: `power`, the set's `total`, `offence_time` = `ended_at` (or 0);
   - `base` = its bond plus its unbonding funds;
   - its rate is set (below), and the amount slashed burnt.
5. **The boundary block** (height H_e = (e + 1) · L), after its entries:
   - `ended_at(e)` = `t`;
   - `served_until(v)` = `t` for every member `v` of S_e;
   - every caught key of epoch `e` gets `offence_time` = `t`, and rates are recomputed;
   - the set that takes over is fixed: the pending set, or S_e's members, for e + 1, minus
     caught keys, minus members whose `bonded` is below `min_bond`. It becomes the pending
     set, and the boundary claim's `next_set_hash` names it. With no member left, the
     chain halts at the boundary (D-219). The first block of e + 1 then moves it in as
     before, and writes epoch e + 1's record `0x0C`.
6. **A set change** naming a caught key is refused (`RemovedKey`), checked after
   `InvalidSet`.

### Freezing and the correlated rate (D-219, D-220)

```text
time(o)    = offence_time(o) if set, else t                       (an open epoch counts as now)
share(o)   = ⌈power(o) · 10^9 / total(o)⌉                         ppb, rounded up (D-224)
s(o)       = Σ share(o') over caught keys o' with |time(o') − time(o)| ≤ W
rate(o)    = max(rate(o), min(CAP, max(FLOOR, MULTIPLIER · s(o))))   never lowered
slash(o)   = ⌊base(o) · rate(o) / 10^9⌋ − slashed(o)              taken from bonded, then unbonding oldest first
frozen(o)  = offence_time(o) = 0, or t < offence_time(o) + FREEZE
```

- **Why shares round up (D-224).** Caught keys holding at least a third of their set's
  power together always reach `CAP`, however the third is split and whatever the total;
  rounding down left a third at 999,999,999 ppb. An inexact share costs an offender less
  than 1 ppb more.
- **When rates are recomputed.** For every caught key still frozen, whenever evidence
  commits and at every boundary block, in key order.
- **What moves.** Each slash burns from the bond asset's supply and adds to `burnt`. A
  frozen key's unbonding funds are never released.
- **Every node agrees.** Rates depend only on committed evidence and block times, so every
  node slashes the same amounts.

### Receipts

```text
Receipt v5 = … | 0x08 ‖ outcome u8                registration: 0 Registered | 1 AlreadyRegistered | 2 Removed
               | 0x09 ‖ outcome u8 [‖ slashed u64 ‖ rate_ppb u32]   evidence: 0 Slashed (with the amount and rate)
                                                  | 1 AlreadyCaught | 2 TooOld | 3 UnknownEpoch
                                                  | 4 WrongSet | 5 NotMember
reason v5  = … | 12 NotOperator | 13 InsufficientBond | 14 KeyRemoved        (Bond, Unbond results)
wallet outcome v5 = … | 4 Bonded | 5 Unbonded | 6 NotOperator | 7 InsufficientBalance
                    | 8 InsufficientBond | 9 KeyRemoved | 10 ZeroAmount
set-change outcome v5 = … | 6 removed key
```

Evidence and registrations that do not decode are `Malformed`; a bad signature is
`BadSignature`, as for every entry.

### Domains

| Domain | Context string |
| --- | --- |
| OperatorRegistration | `sagittarius 2026-11-27 v0 operator-registration` |
| Registration | `sagittarius 2026-11-27 v0 registration` |
| Evidence | `sagittarius 2026-11-27 v0 evidence` |

Golden vectors: `crates/orderbook/tests/vectors/accountability.txt`, from the independent
reference in `tools/vectors/gen.py`:

- every encoding above, with registrations and evidence signed by fixed keys;
- the wallet bond and unbond actions of both schemes and both Solana formats;
- state elements with their keys and leaves;
- the rules worked through: a lone offender at the floor, a correlated pair, a rate raised
  by later evidence, slashing across bond and unbonding funds, release times, and the set
  that takes over;
- evidence that must be refused: identical statements, the wrong order, another epoch's
  set, a non-member, a forged signature, another chain, and a state claim outside its
  epoch.

## State, root and snapshot

The executor's state is nonces, balances, supplies and resting orders, all in
ordered maps. The LtHash16 accumulator (D-99) covers one element per item:

```text
0x01 ‖ account [32] ‖ nonce u64                                         (nonce > 0)
0x02 ‖ account [32] ‖ asset u32 ‖ available u64 ‖ locked u64            (non-zero balance)
0x03 ‖ asset u32 ‖ supply u64                                           (supply > 0)
0x04 ‖ market u32 ‖ OrderId ‖ owner [32] ‖ side u8 ‖ price u64 ‖ remaining u64
```

Validators certify the root every ten heights with state certificates
(D-127 to D-129, see `protocol.md`): a quorum of stake signs `height ‖ block_id
‖ commitment ‖ root`, so a whole snapshot can be checked against it. The
multiset root proves the whole state, not one balance; single-entry proofs
need a Merkle commitment (commitment version 2). The snapshot (D-100) gains version 2:
nonces, balances, supplies and orders, each `u32`-counted in key order; markets
and assets come from genesis.

### Commitment version 2 (D-202, D-203, D-204)

A compact binary sparse Merkle tree over the same elements, beside the LtHash16 root,
which stays commitment 1 for snapshot checks (D-136). It proves one element, or that an
element is absent, against a root a quorum of validators signed. Chains at protocol
version 3 certify it (D-203); every exchange chain keeps it (D-204), and earlier versions
do not sign it.

```text
key      = the element's identity prefix:
             0x01 ‖ account [32]                       (nonce)
             0x02 ‖ account [32] ‖ asset u32           (balance)
             0x03 ‖ asset u32                          (supply)
             0x04 ‖ market u32 ‖ OrderId               (order: height u64 ‖ tx_index u32 ‖ action_index u16)
path     = BLAKE3(StateKey, key)                 256 bits, read from the most significant bit
leaf     = BLAKE3(StateLeaf, path ‖ element)     the whole element, as above
node     = BLAKE3(StateNode, left ‖ right)
EMPTY    = 32 zero bytes

subtree(elements, depth) = EMPTY                                  no element
                         = leaf of that element                   exactly one element
                         = node(subtree(bit depth = 0, depth + 1),
                                subtree(bit depth = 1, depth + 1)) otherwise
root     = subtree(all elements, 0)              EMPTY for an empty state
```

| Domain | Context string |
| --- | --- |
| StateKey | `sagittarius 2026-11-24 v0 state-key` |
| StateLeaf | `sagittarius 2026-11-24 v0 state-leaf` |
| StateNode | `sagittarius 2026-11-24 v0 state-node` |

A lone element sits at the shortest prefix of its path that no other element shares, so
a state of `n` elements is about `log2 n` levels deep, and an update rehashes that many
nodes. The tree is a function of the set of elements: the order of insertion does not
matter, and an element removed leaves no trace.

A proof answers "what is under this key" for a root:

```text
StateProof = siblings Vec<[32]> (at most 256, from the root down) ‖ end
end        = 0x00                                 the path ends in an empty subtree
           | 0x01 ‖ element Bytes (at most 128)   the path ends at this element's leaf
```

To check a proof for `key` against `root`: let `p = path(key)` and `d` the number of
siblings. Start from EMPTY, or, for an element `e` at the end, from `leaf(path(key(e)), e)`
after checking that `path(key(e))` agrees with `p` on its first `d` bits. Then for `i`
from `d - 1` down to 0, hash with `siblings[i]` on the side bit `i` of `p` does not take:
`node(h, siblings[i])` when the bit is 0, `node(siblings[i], h)` when it is 1. The proof
holds if the result is `root`. The element is present, with that value, when the end is
an element whose key is `key`; otherwise it is absent, either because its subtree is
empty or because the only element there is another one. Any other outcome refuses the
proof. A proof is not checked against a height on its own: the root comes from a
version 2 state certificate (`protocol.md`), which names the height and the block.

Golden vectors: `crates/orderbook/tests/vectors/commitment_v2.txt`, written by the
independent reference in `tools/vectors/gen.py`: each kind's key, path and leaf; the root
of an eleven-element state, including two balances whose paths share 13 bits; proofs of
presence, of absence at an empty subtree and at another element, three proofs that must
fail; the root a block later; and a signed version 2 statement.
`crates/orderbook/tests/commitment_v2.rs` recomputes every entry with the Rust tree.

#### In the engine (E8.2, D-204)

The tree lives in `sagittarius-execution` (`tree::StateTree`), which knows nothing of
what a key is: it takes `(key, element)` pairs, and its verifier asks for the key of the
element ending a proof (`element::key` here). Its nodes are immutable and shared, so a
clone is a version that later blocks leave as it was; the node keeps the tree as of a
certified height by keeping a clone (E8.4).

- **Per block.** `commit` walks the items changed since the last commit once: the
  accumulator removes and adds each changed element, and the tree takes the batch,
  sorted by path, and rehashes only the paths that changed. An item touched in a block
  but left as it was changes neither.
- **On restore.** The snapshot format is unchanged: the tree is not stored, and
  `decode_contents` builds it from the contents the commitment 1 root has just checked.
  A node that crashes at any point, during a tree update included, loses only memory;
  the newest snapshot and the finalized blocks above it rebuild the same tree (D-100,
  D-85). On protocol version 3 a checkpoint's restored tree must have the root of the
  commitment 2 certificate that comes with it, and every node compares its own root
  with each commitment 2 certificate (D-203).
- **Proven to clients.** The node keeps the tree at each certified height until its
  commitment 2 certificate forms, then the newest certified one, and proves an account's
  nonce and balances and an order by ID from it (D-205): `/proof/account/{id}`,
  `/proof/order/{market}/{h.t.a}`, and from version 4 an agent's record,
  `/proof/agent/{account}/{agent}` (D-214). The element keys are `element::nonce_key`,
  `balance_key`, `order_key` and `agent_key`.
- **Verified in the browser.** The SDK's `LightClient` (E8.5, D-198) starts from the
  genesis configuration that `/api/chain` serves, follows the epoch links to the current
  set, and checks each proof answer: the commitment 2 certificate under the set of the
  epoch its height falls in, every proof against its root, and every value shown against
  the element proven. `verifyAccount` and `verifyOrder` return only values that held.
  The trading screens (E8.6, D-199) mark each balance, the nonce and each order
  unverified, verified at a height, or refused, and pause signing when the node is caught
  showing, for a certified height, something its root does not hold.
- **Reported, and signed on version 3.** The node's `/status` reports `tree_root`, the
  root at the applied height, on the exchange, and `tree_certified`, the highest height
  with a commitment 2 certificate; `/certificate/{height}?commitment=2` serves it. Elements change only through transactions, so nodes
  at different heights report the same root once none is in flight.

## Application genesis (D-123)

A protocol version 1 genesis config ends with an application section, so the
chain ID covers it; version 0 has none and runs the toy key-value executor,
so the existing simulator scenarios and vectors stay valid.

```text
GenesisConfig v1 = (version 0 fields) ‖ application
application      = 0x00 (key-value) | 0x01 ‖ ExchangeGenesis
ExchangeGenesis  = Vec<asset> ‖ Vec<market>                   (IDs strictly ascending)
                 ‖ Vec<account [32] ‖ asset u32 ‖ amount u64>  (strictly ascending, positive)
                 ‖ fee_account [32] ‖ faucet Option<public key [32]>
```

The faucet account is `account_id(faucet key)`; the book limits are the D-118
constants. The devnet preset (`genesis --app exchange`, D-125) lists BTC (8
decimals) and USDC (6) and one market (lot 10,000, tick value 1, minimum 1
lot, maker 10 and taker 20 basis points), funds each `--fund` account with
both assets, and sends fees to a fixed account no key controls.

## Executor (E5.3, D-124)

Each payload entry is admitted in block order exactly as D-61 says (decode,
signature, nonce, body); admitted transactions then run together in the
D-112 phases, with `tx_index` the entry's position in the payload. One
receipt per entry:

```text
Receipt    = 0x00 Applied ‖ Vec<ActionResult>
           | 0x01 StaleNonce ‖ expected u64 ‖ got u64
           | 0x02 GappedNonce ‖ expected u64 ‖ got u64
           | 0x03 BadSignature | 0x04 Malformed
state_root = BLAKE3(StateRoot domain, height u64 ‖ block_id [32] ‖ accumulator)
```

The commit cursor, replay and checkpoints behave as the toy executor's
(D-100); a snapshot is restored only if its root recomputes. `GET /tx/{id}`
decodes the receipt to JSON: the per-action results, order IDs, fills, fees
and rejection reasons.

## Reads (E5.5, D-131 to D-134)

Reads are answered by the node's event loop from the executor's live state,
outside consensus. Every answer carries `height` (executed), `state_root` and
`certified` (the highest certified height), so a client can check what it read
against a state certificate. On a key-value chain they answer 404.

| Endpoint | Answer |
| --- | --- |
| `GET /markets` | Assets (ID, symbol, decimals) and markets (lot size, tick value, minimum, fees) |
| `GET /book/{market}?depth=N` | `[price, lots]` levels per side, best first; default 50, at most 1,000 |
| `GET /order/{height}/{tx}/{action}` | The resting order, or 404 `not resting` |
| `GET /account/{id}` | Balances (available, locked), nonce, open-order count; from version 4 its agents (D-214) |
| `GET /account/{id}/orders?after=H.T.A&limit=N` | Resting orders, oldest first; `next` while more remain |
| `GET /account/{id}/trades?limit=N` | The account's newest fills, as taker or maker |
| `GET /trades/{market}?after=CURSOR&limit=N` | Fills after the cursor in chain order, or the newest; `next` and `truncated` |

Pages default to 100 items, at most 1,000. A fill's cursor is
`height.tx_index.action_index.fill_index`, identical on every node; clients
poll with the last `next` they received. The node keeps the newest 10,000 fills
per market and 1,000 per account in memory, taken from receipts as blocks
execute and during start-up replay; older history is an indexer's job
(D-133). Self-trade cancels are not fills. The engine keeps an index of
resting orders by owner, which is not part of the state root.

## Invariants (E5.2)

`Exchange::audit` checks all of these; snapshot loading runs it too.

- Conservation of every asset at every height.
- No negative balance; `locked` equals the sum of the account's resting locks.
- The book never rests crossed; each side is sorted by price, then order ID.
- Same blocks, same state: replay and restore from a snapshot give the same root.
- No fill between orders of one account.
