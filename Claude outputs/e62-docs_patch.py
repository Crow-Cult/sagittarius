#!/usr/bin/env python3
"""E6.2 doc edits (2026-11-13): decisions D-154 to D-160, protocol.md version 2,
planning.md E6.2 done, verification.md vector counts. Run from the repo root."""
import sys
from pathlib import Path


def edit(path, pairs):
    p = Path(path)
    s = p.read_text()
    for old, new in pairs:
        if s.count(old) != 1:
            sys.exit(f"{path}: expected one match for {old[:70]!r}, found {s.count(old)}")
        s = s.replace(old, new)
    p.write_text(s)
    print("edited", path)


ROWS = """| D-154 | Protocol version 2 and decoding by version (E6.2): decoders take the genesis `Wire` (protocol version, limits, and from version 2 the epoch length) instead of the limits alone; version 2 adds the block timestamp after `epoch` in the header and `epoch_length` after the application in genesis; version 0 and 1 bytes are unchanged; the version is fixed at genesis, with no in-place upgrade | One encoding per version without a tag byte, and existing chains, data directories, golden vectors and reports stay valid byte for byte. |
| D-155 | Timestamp rules (E6.2; refines D-138): `timestamp` is Unix milliseconds, 0 for genesis; above the parent's is block validity, checked by every node including sync (the first block of an anchored range is vouched for by the quorum behind the anchor); at most `MAX_CLOCK_AHEAD` (500 ms) ahead of the node's clock is a vote rule only: such a block stays in the tree, is not voted for, and is counted; the proposer stamps the later of its clock and the parent's time plus 1 ms | Validity must not depend on a local clock, or nodes would disagree about which blocks exist; refusing only the vote bounds one proposer's push forward while a quorum of other clocks can still certify the block. |
| D-156 | Clock readings (E6.2): the runtime attaches its wall-clock reading to the two inputs that use one, `Message` (the vote rule) and `BatchReady` (the proposal's timestamp); the reducer keeps the highest reading; the simulator gives each node a signed clock skew | The reducer stays pure and replayable with no extra events, readings are fresh when used, and a clock stepped back does not move the reducer's clock back. |
| D-157 | Payload entry kinds (E6.2; refines D-149): from version 2 every entry is `kind ‖ body`, with the payload codec unchanged and entries opaque to consensus; mempools and gossip hold bare transactions and the block builder tags them `0x00`, so the kind byte counts towards `max_tx_bytes` (a submitted transaction may be one byte shorter); both executors give any entry that is not a transaction the `Malformed` receipt until set changes execute (E6.3) | Set changes stay out of both applications' transaction formats without a second payload codec, and an unknown kind is handled like any entry that does not decode. |
| D-158 | Version 2 is opt-in until E6.5 (E6.2): the genesis builder keeps version 0 for the key-value application and 1 for the exchange; `sagittarius-node genesis --protocol-version 2 [--epoch-length N]`, `scripts/devnet.py --protocol-version 2`, the simulator's `version` key and the version 2 tests select it; the default moves to 2 in E6.5, when epochs run end to end | Existing golden vectors, the M3 report's scenarios and the pinned fixture traces keep proving that version 0 and 1 chains work, and the default changes once instead of at every M6 epic. |
| D-159 | Boundary state claims (E6.2; refines D-152): a claim at a boundary height (a positive multiple of the epoch length, version 2) ends with `next_set_hash`, and nowhere else, so a decoder knows from the height and `Wire`; state votes and certificates decode with `Wire`; until set changes execute (E6.3) the hash is that of the genesis validators as the next epoch's set (the epoch number is part of the set hash) | No tag byte, one encoding per claim; nodes certify boundary heights from version 2 on with the value the handoff will use. |
| D-160 | Epoch records and set changes on the wire (E6.2): `EpochRecord = epoch u64 ‖ first_height u64 ‖ validators ‖ closing Option<block_id>`, its set hash derived from the set and never stored; `SetChange = next_epoch u64 ‖ validators ‖ signers SignerBitmap ‖ signatures Vec<[64]>`, the signature count equal to the signers; validators encoded as in genesis, at most 128; the statement's `set_hash` is the leader schedule's hash of the next set with its epoch number | A record cannot disagree with itself, and the set change's hash is the one D-13 already uses. |
"""

edit("docs/decisions.md", [
    ("D-149 to D-153, the E6.1 epoch choices, on 2026-11-13);",
     "D-149 to D-153, the E6.1 epoch choices, and D-154 to D-160, the E6.2 version 2 choices, on 2026-11-13);"),
    ("\n\n## Unresolved choices", "\n" + ROWS.rstrip("\n") + "\n\n## Unresolved choices"),
])

V2 = """
### Protocol version 2 (D-154 to D-160)

Version 2 is the first step of M6. A chain's version is fixed by its genesis; every
decoder takes the genesis version, limits and (from version 2) epoch length, so each
version has one encoding and version 0 and 1 bytes are unchanged (D-154). Version 2
is opt-in until E6.5 (D-158).

```text
GenesisConfig v2 = GenesisConfig v1 ‖ epoch_length u64     (D-150: a positive multiple of 1,000)
BlockHeader v2   = parent_id [32] ‖ height u64 ‖ round u64 ‖ epoch u64 ‖ timestamp u64
                   ‖ proposer [32] ‖ payload_hash [32] ‖ justify ParentCertificate
GenesisHeader v2 = as before, timestamp 0
Payload v2       = as before; each entry is kind u8 ‖ body:
                   0x00 ‖ Transaction                     (D-157)
                   0x01 ‖ SetChange                        (D-149, executed from E6.3)
SetChange        = next_epoch u64 ‖ validators Vec<ValidatorEntry> ‖ signers SignerBitmap
                   ‖ signatures Vec<[64]>                 (count = popcount(signers), D-160)
SetChangeStatement = context ‖ epoch u64 ‖ next_epoch u64 ‖ set_hash [32]
set_hash         = BLAKE3(ValidatorSet domain, next_epoch u64 ‖ validators)
EpochRecord      = epoch u64 ‖ first_height u64 ‖ validators Vec<ValidatorEntry>
                   ‖ closing Option<block_id>             (set hash derived, D-160)
StateClaim v2    = StateClaim ‖ next_set_hash [32]         (at heights k · epoch_length, k > 0, D-159)
```

`SetChangeStatement` is signed in the `set-change-signature` domain
(`sagittarius 2026-11-13 v0 set-change-signature`).

Timestamps (D-138, D-155) are milliseconds since the Unix epoch. A version 2 block
is valid only with a timestamp above its parent's; a header without one (version 2)
or with one (versions 0 and 1) is refused. A validator does not vote for a block whose
timestamp is more than `MAX_CLOCK_AHEAD` = 500 ms ahead of its own clock; the block
stays in its tree, so the other validators may still certify it. A proposer stamps the
later of its clock and its parent's timestamp plus 1 ms. The runtime hands the reducer
its clock reading with each message and each batch (D-156).

A transaction's payload entry is `0x00 ‖ Transaction`, so a submitted transaction may
be at most `max_tx_bytes − 1` bytes; mempools and gossip carry bare transactions and
the block builder adds the kind. Until E6.3 every entry that is not a transaction gets
the `Malformed` receipt (D-157). Fills in `/trades` and `/account/{id}/trades` and
committed transactions in `/tx/{id}` carry their block's `time` (`null` before
version 2).
"""

edit("docs/protocol.md", [
    ("protocol_version  = 0\n", "protocol_version  = 0, 1 or 2, fixed by genesis (D-123, D-154)\n"),
    ("""              ‖ application                         (protocol version 1 only, D-123:
                                                     0x00 key-value | 0x01 ‖ ExchangeGenesis,
                                                     see orderbook.md)""",
     """              ‖ application                         (from protocol version 1, D-123:
                                                     0x00 key-value | 0x01 ‖ ExchangeGenesis,
                                                     see orderbook.md)
              ‖ epoch_length u64                    (from protocol version 2, D-150, D-154)"""),
    ("Genesis validation requires\n`protocol_version = 0`,",
     "Genesis validation requires\n`protocol_version` at most 2 (an exchange needs at least 1; an epoch length exactly\nfrom 2, a positive multiple of 1,000),"),
    ("\n### Toy transactions (decision D-17)", V2 + "\n### Toy transactions (decision D-17)"),
    ("StateClaim       = height u64 ‖ block_id [32] ‖ commitment u8 ‖ state_root [32]\n",
     "StateClaim       = height u64 ‖ block_id [32] ‖ commitment u8 ‖ state_root [32]\n                   ‖ next_set_hash [32]   (version 2, boundary heights only: D-152, D-159)\n"),
])

edit("docs/planning.md", [
    ("""- [ ] Golden vectors (`tools/vectors/gen.py`) for the version 2 header, the payload entry
      kinds, the set change and its statement, the epoch record and the boundary state claim.
- [ ] Protocol version 2 header with the proposer's time in milliseconds: above the parent's,
      and no vote for a block more than `MAX_CLOCK_AHEAD` (500 ms) ahead of the local clock;
      clock readings enter the reducer as inputs, so it stays pure (D-138).
- [ ] Golden vectors and one-encoding tests for the new header; version 1 chains still decode.
- [ ] Block times in reads: fills, `/trades` and `/tx` carry their block's time (W1 shows it).

Done when: traces show refused future timestamps and accepted ones, and the simulator runs
with skewed clocks inside the bound.""",
     """- [x] Golden vectors (`tools/vectors/gen.py`, `crates/testkit/tests/vectors/v2.txt`, 24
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
check that no vote is signed for a block beyond its node's clock bound; D-154 to D-160."""),
    ("""- [ ] M6 exit gate: the roadmap's criteria and both required cases, with the full TLC set.""",
     """- [ ] Make protocol version 2 the default for new chains (D-158), and re-record the
      fixtures, vectors and reports that change.
- [ ] M6 exit gate: the roadmap's criteria and both required cases, with the full TLC set."""),
    ("""31. E6.2 header version 2 with block timestamps, then E6.3 and E6.4, then E6.5 and the M6
    exit gate.""",
     """31. ~~E6.2 header version 2 with block timestamps.~~ Done (2026-11-13): D-154 to D-160.
    Next E6.3 and E6.4, then E6.5 and the M6 exit gate."""),
])

edit("docs/verification.md", [
    ("`testkit/vectors::rust_matches_independent_python_vectors` (67 entries from the independent Python generator),",
     "`testkit/vectors::rust_matches_independent_python_vectors` (67 entries from the independent Python generator), `testkit/vectors::rust_matches_independent_python_v2_vectors` (24 protocol version 2 entries since E6.2),"),
    ("`crypto::hash::same_bytes_hash_differently_per_domain` (all 16 domains)",
     "`crypto::hash::same_bytes_hash_differently_per_domain` (all 17 domains since E6.2)"),
    ("(bodies, receipt, exchange genesis, genesis v1): every single-byte change",
     "(bodies, receipt, exchange genesis, genesis v1), and since E6.2 `testkit/vectors::every_v2_golden_encoding_is_the_only_encoding_of_its_value` (a version 2 proposal, boundary and ordinary state votes, the version 2 genesis, a set change, epoch records): every single-byte change"),
])
