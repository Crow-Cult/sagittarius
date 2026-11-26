#!/usr/bin/env python3
"""Golden vectors for Sagittarius protocol versions 0 and 2, the order book and its
commitment version 2, and (protocol version 4) wallet accounts and agents.

An independent implementation of the encodings in docs/protocol.md and
docs/orderbook.md, written from the specs rather than from the Rust code. It
writes crates/testkit/tests/vectors/v0.txt, crates/testkit/tests/vectors/v2.txt,
crates/orderbook/tests/vectors/orderbook.txt and
crates/orderbook/tests/vectors/commitment_v2.txt (and the files named below) as
`name hex` lines; crates/orderbook/tests/vectors/wallets.txt waits for W4's Rust
and TypeScript checks, and its own checks here (EIP-712's published example, each
vector's verdict) run every time; the Rust
tests crates/testkit/tests/vectors.rs and crates/orderbook/tests/vectors.rs
recompute every entry.

    python3 tools/vectors/gen.py          # regenerate the file
    python3 tools/vectors/gen.py --check  # fail if the file differs
"""

import argparse
import difflib
import hashlib
import struct
import sys
from pathlib import Path

import blake3
from nacl.signing import SigningKey

ROOT = Path(__file__).resolve().parents[2]
OUTPUT = ROOT / "crates/testkit/tests/vectors/v0.txt"
V2_OUTPUT = ROOT / "crates/testkit/tests/vectors/v2.txt"
ORDERBOOK_OUTPUT = ROOT / "crates/orderbook/tests/vectors/orderbook.txt"
ZIP215_OUTPUT = ROOT / "crates/crypto/tests/vectors/zip215.txt"
# M8, E8.1 (D-202): read by the Rust tests from E8.2 and the SDK from E8.5.
COMMITMENT_V2_OUTPUT = ROOT / "crates/orderbook/tests/vectors/commitment_v2.txt"
V3_OUTPUT = ROOT / "crates/testkit/tests/vectors/v3.txt"
WALLETS_OUTPUT = ROOT / "crates/orderbook/tests/vectors/wallets.txt"

CONTEXTS = {
    "validator-id": "sagittarius 2026-10-30 v0 validator-id",
    "validator-set": "sagittarius 2026-10-30 v0 validator-set",
    "protocol-config": "sagittarius 2026-10-30 v0 protocol-config",
    "block-id": "sagittarius 2026-10-30 v0 block-id",
    "payload": "sagittarius 2026-10-30 v0 payload",
    "transaction": "sagittarius 2026-10-30 v0 transaction",
    "proposal-signature": "sagittarius 2026-10-30 v0 proposal-signature",
    "vote-signature": "sagittarius 2026-10-30 v0 vote-signature",
    "timeout-signature": "sagittarius 2026-10-30 v0 timeout-signature",
    "leader-election": "sagittarius 2026-10-30 v0 leader-election",
    "account-id": "sagittarius 2026-10-31 v0 account-id",
    "transaction-signature": "sagittarius 2026-10-31 v0 transaction-signature",
    "state-root": "sagittarius 2026-11-04 v0 state-root",
    "network-identity": "sagittarius 2026-11-04 v0 network-identity",
    "state-element": "sagittarius 2026-11-04 v0 state-element",
    "state-signature": "sagittarius 2026-11-07 v0 state-signature",
    "set-change-signature": "sagittarius 2026-11-13 v0 set-change-signature",
    # Commitment version 2 (D-202).
    "state-key": "sagittarius 2026-11-24 v0 state-key",
    "state-leaf": "sagittarius 2026-11-24 v0 state-leaf",
    "state-node": "sagittarius 2026-11-24 v0 state-node",
    # Wallet accounts and agents (D-209, D-212).
    "wallet-account-id": "sagittarius 2026-11-26 v0 wallet-account-id",
    "wallet-action": "sagittarius 2026-11-26 v0 wallet-action",
    "agent-transaction": "sagittarius 2026-11-26 v0 agent-transaction",
    "agent-signature": "sagittarius 2026-11-26 v0 agent-signature",
}


def h(domain, data):
    return blake3.blake3(data, derive_key_context=CONTEXTS[domain]).digest()


def lthash16(elements):
    """D-99: lane-wise sum mod 2^16 of 1,024 little-endian u16 lanes, each
    element expanded by the state-element XOF to 2,048 bytes."""
    lanes = [0] * 1024
    for element in elements:
        out = blake3.blake3(
            element, derive_key_context=CONTEXTS["state-element"]
        ).digest(length=2048)
        for i in range(1024):
            lanes[i] = (lanes[i] + int.from_bytes(out[2 * i : 2 * i + 2], "little")) % 65536
    return b"".join(lane.to_bytes(2, "little") for lane in lanes)


def u8(v):
    return struct.pack(">B", v)


def u16(v):
    return struct.pack(">H", v)


def u32(v):
    return struct.pack(">I", v)


def u64(v):
    return struct.pack(">Q", v)


def u128(v):
    return v.to_bytes(16, "big")


def byte_string(b):
    return u32(len(b)) + b


def sequence(items):
    return u32(len(items)) + b"".join(items)


def option(encoded):
    return b"\x00" if encoded is None else b"\x01" + encoded


def crc32c(data):
    """CRC-32C (Castagnoli), bitwise; check value 0xE3069283."""
    crc = 0xFFFFFFFF
    for byte in data:
        crc ^= byte
        for _ in range(8):
            crc = (crc >> 1) ^ 0x82F63B78 if crc & 1 else crc >> 1
    return crc ^ 0xFFFFFFFF


assert crc32c(b"123456789") == 0xE3069283


def keypair(seed):
    sk = SigningKey(bytes([seed]) * 32)
    return sk, bytes(sk.verify_key)


def sign(sk, domain, statement):
    return sk.sign(h(domain, statement)).signature


def build():
    out = []

    def emit(name, value):
        out.append((name, value))

    # Genesis: seeds 1..4 with powers 1..4, default timing and limits.
    validators = []
    for seed in range(1, 5):
        sk, pk = keypair(seed)
        validators.append(
            {"id": h("validator-id", pk), "pk": pk, "power": seed, "sk": sk}
        )
    validators.sort(key=lambda v: v["id"])
    entries = [v["id"] + v["pk"] + u64(v["power"]) for v in validators]
    total = sum(v["power"] for v in validators)

    timing = u64(250) + u64(1000) + u64(30000)
    limits = u32(65536) + u32(10000) + u32(4194304) + u32(64)
    config = u16(0) + sequence(entries) + timing + limits
    chain_id = h("protocol-config", config)
    context = chain_id + u16(0)
    set_hash = h("validator-set", u64(0) + sequence(entries))
    emit("genesis_config", config)
    emit("chain_id", chain_id)
    emit("context", context)
    emit("validator_set_hash", set_hash)

    def block_id(header):
        return h("block-id", context + header)

    empty_payload = u32(0)
    empty_payload_hash = h("payload", empty_payload)
    genesis_header = (
        bytes(32) + u64(0) + u64(0) + u64(0) + bytes(32) + empty_payload_hash + b"\x00"
    )
    genesis_id = block_id(genesis_header)
    emit("genesis_header", genesis_header)
    emit("genesis_id", genesis_id)

    def leader_index(view):
        digest = h("leader-election", set_hash + u64(0) + u64(view))
        point = int.from_bytes(digest, "big") % total
        cumulative = 0
        for index, v in enumerate(validators):
            cumulative += v["power"]
            if point < cumulative:
                return index
        raise AssertionError("point below total power")

    def leader_among(view, eligible):
        """D-104: the same digest, reduced modulo the eligible power and
        walked over the eligible validators in set order."""
        digest = h("leader-election", set_hash + u64(0) + u64(view))
        power = sum(v["power"] for v, e in zip(validators, eligible) if e)
        point = int.from_bytes(digest, "big") % power
        for index, (v, e) in enumerate(zip(validators, eligible)):
            if not e:
                continue
            if point < v["power"]:
                return index
            point -= v["power"]
        raise AssertionError("point below eligible power")

    # Toy transaction (decision D-17).
    tx_sk, tx_pk = keypair(9)
    body = b"hello"
    tx_preimage = context + tx_pk + u64(1) + byte_string(body)
    tx_signature = sign(tx_sk, "transaction-signature", tx_preimage)
    tx = tx_pk + u64(1) + byte_string(body) + tx_signature
    emit("tx", tx)
    emit("tx_id", h("transaction", tx_preimage))
    emit("tx_account_id", h("account-id", tx_pk))

    payload = u32(1) + byte_string(tx)
    payload_hash = h("payload", payload)
    emit("payload", payload)
    emit("payload_hash", payload_hash)

    # Block 1: child of genesis in round 1.
    leader1 = validators[leader_index(1)]
    block1_header = (
        genesis_id
        + u64(1)
        + u64(1)
        + u64(0)
        + leader1["id"]
        + payload_hash
        + b"\x00"
    )
    block1_id = block_id(block1_header)
    block1 = block1_header + payload
    emit("block1_header", block1_header)
    emit("block1_id", block1_id)
    emit("block1", block1)

    # Votes and QC_1 for block 1, signed by every validator.
    all_signers = u128((1 << len(validators)) - 1)
    vote_statement = context + u64(0) + u64(1) + block1_id
    vote_signatures = [sign(v["sk"], "vote-signature", vote_statement) for v in validators]
    vote = u64(0) + u64(1) + block1_id + validators[0]["id"] + vote_signatures[0]
    qc1 = u64(0) + u64(1) + block1_id + all_signers + b"\x00" + b"".join(vote_signatures)
    emit("vote_statement", vote_statement)
    emit("vote_digest", h("vote-signature", vote_statement))
    emit("vote_signature", vote_signatures[0])
    emit("vote", vote)
    emit("qc1", qc1)

    # View 2 times out.
    timeout_statement = context + u64(0) + u64(2)
    timeout_signatures = [
        sign(v["sk"], "timeout-signature", timeout_statement) for v in validators
    ]
    timeout = u64(0) + u64(2) + validators[0]["id"] + timeout_signatures[0]
    tc2 = u64(0) + u64(2) + all_signers + b"\x00" + b"".join(timeout_signatures)
    emit("timeout_statement", timeout_statement)
    emit("timeout_digest", h("timeout-signature", timeout_statement))
    emit("timeout", timeout)
    emit("tc2", tc2)

    # Block 2 in round 3, justified by QC_1 and entered with TC_2.
    leader3 = validators[leader_index(3)]
    block2_header = (
        block1_id
        + u64(2)
        + u64(3)
        + u64(0)
        + leader3["id"]
        + empty_payload_hash
        + b"\x01"
        + qc1
    )
    block2_id = block_id(block2_header)
    proposal_statement = context + u64(0) + u64(3) + block2_id
    proposal_signature = sign(leader3["sk"], "proposal-signature", proposal_statement)
    proposal = block2_header + empty_payload + option(tc2) + proposal_signature
    emit("block2_header", block2_header)
    emit("block2_id", block2_id)
    emit("proposal_statement", proposal_statement)
    emit("proposal_digest", h("proposal-signature", proposal_statement))
    emit("proposal_signature", proposal_signature)
    emit("proposal", proposal)

    new_view = u64(3) + b"\x01" + qc1
    sync_committed = u64(7) + b"\x01" + u64(1) + u32(2)
    sync_ancestors = u64(8) + b"\x00" + block2_id + u32(2)
    sync_response = u64(7) + sequence([block1]) + option(qc1)
    emit("new_view", new_view)
    emit("sync_request_committed", sync_committed)
    emit("sync_request_ancestors", sync_ancestors)
    emit("sync_response", sync_response)

    for tag, (name, body) in enumerate(
        [
            ("proposal", proposal),
            ("vote", vote),
            # D-69: a timeout message carries the sender's high_qc, unsigned.
            ("timeout", timeout + b"\x01" + qc1),
            ("timeout_certificate", tc2),
            ("new_view", new_view),
            ("sync_request", sync_committed),
            ("sync_response", sync_response),
            # D-87: transaction gossip reuses the payload encoding.
            ("transactions", payload),
        ]
    ):
        emit(f"msg_{name}", u8(tag) + body)

    emit("leader_indices_v1_v32", bytes(leader_index(v) for v in range(1, 33)))
    # Leader reputation (decision D-104): the sample among a subset, with
    # set index 0 inactive, and with only indices 1 and 3 eligible.
    emit(
        "leader_among_without_0_v1_v32",
        bytes(leader_among(v, [False, True, True, True]) for v in range(1, 33)),
    )
    emit(
        "leader_among_1_3_v1_v32",
        bytes(leader_among(v, [False, True, False, True]) for v in range(1, 33)),
    )

    # Toy executor (decision D-52): a body with Put("a", "xy") and
    # Delete("b"), sent at nonce 0 by the D-17 vector key.
    put = u8(0) + byte_string(b"a") + byte_string(b"xy")
    delete = u8(1) + byte_string(b"b")
    exec_body = sequence([put, delete])
    exec_preimage = context + tx_pk + u64(0) + byte_string(exec_body)
    exec_signature = sign(tx_sk, "transaction-signature", exec_preimage)
    emit("exec_body", exec_body)
    emit("exec_tx", tx_pk + u64(0) + byte_string(exec_body) + exec_signature)
    emit("exec_receipt_applied", u8(0))
    emit("exec_receipt_stale", u8(1) + u64(2) + u64(1))
    emit("exec_receipt_gapped", u8(2) + u64(1) + u64(5))
    emit("exec_receipt_bad_signature", u8(3))
    emit("exec_receipt_malformed", u8(4))

    # State after that transaction, applied at height 1 in block 1: one
    # entry (the delete removed nothing) and the sender's nonce 1. The root
    # (D-99) commits to the LtHash16 of the tagged elements; the snapshot
    # (D-100) holds the contents, versioned, and the root.
    account = h("account-id", tx_pk)
    entries = [account + byte_string(b"a") + byte_string(b"xy")]
    nonces = [account + u64(1)]
    elements = [u8(0) + e for e in entries] + [u8(1) + n for n in nonces]
    root_preimage = u64(1) + block1_id + lthash16(elements)
    state_root = h("state-root", root_preimage)
    emit("exec_state_root_preimage", root_preimage)
    emit("exec_state_root", state_root)
    state = u8(1) + sequence(entries) + sequence(nonces)
    emit("exec_state_snapshot", state)
    emit("exec_snapshot", u64(1) + block1_id + state_root + state)

    # Transport (decision D-75): the Noise prologue, and validator seed 1's
    # binding of the Noise static key [0x42] * 32.
    emit("net_prologue", b"sagittarius v0 noise" + context)
    noise_key = bytes([0x42]) * 32
    identity_statement = context + noise_key
    sk1, pk1 = keypair(1)
    emit("net_identity_statement", identity_statement)
    emit("net_identity", pk1 + sign(sk1, "network-identity", identity_statement))

    # Storage (decisions D-78, D-79): the data directory manifest, and a
    # journal frame for sequence 7 holding the bytes "sagittarius journal".
    emit(
        "store_manifest",
        f"sagittarius data v0\nchain {chain_id.hex()}\nprotocol 0\n".encode(),
    )
    record = b"sagittarius journal"
    header = u32(len(record)) + u64(7)
    header += u32(crc32c(header))
    frame = header + record
    emit("store_journal_frame", frame + u32(crc32c(frame)))

    # State certificates (D-127 to D-129): every validator signs the toy
    # state root above as if height 10 were block 1; commitment 1 (LtHash16).
    claim = u64(10) + block1_id + u8(1) + state_root
    state_statement = context + u64(0) + claim
    state_signatures = [sign(v["sk"], "state-signature", state_statement) for v in validators]
    state_vote = u64(0) + claim + validators[0]["id"] + state_signatures[0]
    state_cert = u64(0) + claim + all_signers + b"\x00" + b"".join(state_signatures)
    emit("state_statement", state_statement)
    emit("state_digest", h("state-signature", state_statement))
    emit("state_vote", state_vote)
    emit("state_certificate", state_cert)
    # D-130: checkpoint sync messages (tags 8 to 10).
    emit("msg_state_vote", u8(8) + state_vote)
    emit("msg_snapshot_request", u8(9) + u64(4) + u64(1000))
    emit("msg_snapshot_response_none", u8(10) + u64(4) + b"\x00")
    return out


def build_v2():
    """Protocol version 2 (D-154 to D-160): the genesis epoch length, block
    timestamps, tagged payload entries, set changes, epoch records, and the
    boundary state claim. Same validators, timing and limits as version 0."""
    out = []

    def emit(name, value):
        out.append((name, value))

    validators = []
    for seed in range(1, 5):
        sk, pk = keypair(seed)
        validators.append(
            {"id": h("validator-id", pk), "pk": pk, "power": seed, "sk": sk}
        )
    validators.sort(key=lambda v: v["id"])
    entries = [v["id"] + v["pk"] + u64(v["power"]) for v in validators]
    total = sum(v["power"] for v in validators)

    timing = u64(250) + u64(1000) + u64(30000)
    limits = u32(65536) + u32(10000) + u32(4194304) + u32(64)
    # Version 1 adds the application (0x00: key-value), version 2 the epoch
    # length (D-150).
    config = u16(2) + sequence(entries) + timing + limits + u8(0) + u64(1000)
    chain_id = h("protocol-config", config)
    context = chain_id + u16(2)
    set_hash = h("validator-set", u64(0) + sequence(entries))
    emit("genesis_config", config)
    emit("chain_id", chain_id)
    emit("context", context)

    def block_id(header):
        return h("block-id", context + header)

    # D-155: the genesis header's timestamp is 0, after the epoch.
    empty_payload = u32(0)
    genesis_header = (
        bytes(32)
        + u64(0)
        + u64(0)
        + u64(0)
        + u64(0)
        + bytes(32)
        + h("payload", empty_payload)
        + b"\x00"
    )
    genesis_id = block_id(genesis_header)
    emit("genesis_header", genesis_header)
    emit("genesis_id", genesis_id)

    def leader_index(view):
        digest = h("leader-election", set_hash + u64(0) + u64(view))
        point = int.from_bytes(digest, "big") % total
        cumulative = 0
        for index, v in enumerate(validators):
            cumulative += v["power"]
            if point < cumulative:
                return index
        raise AssertionError("point below total power")

    # D-157: a transaction's entry is 0x00 followed by the transaction.
    tx_sk, tx_pk = keypair(9)
    tx_preimage = context + tx_pk + u64(1) + byte_string(b"hello")
    tx = tx_pk + u64(1) + byte_string(b"hello")
    tx += sign(tx_sk, "transaction-signature", tx_preimage)
    tx_entry = u8(0) + tx
    emit("tx", tx)
    emit("tx_id", h("transaction", tx_preimage))
    emit("tx_entry", tx_entry)

    # D-149: a set change for epoch 1 keeping the set, signed by set indices
    # 0, 1 and 2 of epoch 0 (powers above two thirds whatever their order).
    next_set_hash = h("validator-set", u64(1) + sequence(entries))
    change_statement = context + u64(0) + u64(1) + next_set_hash
    signers = [0, 1, 2]
    signatures = [sign(validators[i]["sk"], "set-change-signature", change_statement) for i in signers]
    bitmap = u128(sum(1 << i for i in signers))
    set_change = u64(1) + sequence(entries) + bitmap + sequence(signatures)
    change_entry = u8(1) + set_change
    emit("set_change_statement", change_statement)
    emit("set_change_digest", h("set-change-signature", change_statement))
    emit("set_change", set_change)
    emit("set_change_entry", change_entry)
    # E6.5 (D-173): the same change gossiped between nodes, tag 0x0B.
    emit("msg_set_change", u8(11) + set_change)

    payload = sequence([byte_string(tx_entry), byte_string(change_entry)])
    payload_hash = h("payload", payload)
    emit("payload", payload)
    emit("payload_hash", payload_hash)

    # Block 1 at 2027-01-15 08:00:00 UTC.
    leader1 = validators[leader_index(1)]
    block1_header = (
        genesis_id
        + u64(1)
        + u64(1)
        + u64(0)
        + u64(1_800_000_000_000)
        + leader1["id"]
        + payload_hash
        + b"\x00"
    )
    block1_id = block_id(block1_header)
    block1 = block1_header + payload
    proposal_statement = context + u64(0) + u64(1) + block1_id
    proposal_signature = sign(leader1["sk"], "proposal-signature", proposal_statement)
    emit("block1_header", block1_header)
    emit("block1_id", block1_id)
    emit("block1", block1)
    emit("msg_proposal", u8(0) + block1 + option(None) + proposal_signature)

    # Epoch records (D-160): epoch 0 closed by block 1, epoch 1 open.
    emit("epoch0_record", u64(0) + u64(1) + sequence(entries) + option(block1_id))
    emit("epoch1_record", u64(1) + u64(1001) + sequence(entries) + option(None))

    # E6.4 (D-166): epoch 1's first block, at height 1,001 and round 1 with
    # an empty payload, justified by EpochStart(1), the certificate pinned to
    # the epoch's root (block 1's ID stands in for the closing block here);
    # and a NewView carrying it.
    epoch_start = u8(2) + u64(1)
    epoch1_header = (
        block1_id
        + u64(1001)
        + u64(1)
        + u64(1)
        + u64(1_800_000_000_001)
        + leader1["id"]
        + h("payload", sequence([]))
        + epoch_start
    )
    emit("epoch_start_cert", epoch_start)
    emit("epoch1_first_header", epoch1_header)
    emit("epoch1_first_id", block_id(epoch1_header))
    emit("msg_new_view_epoch_start", u8(4) + u64(1) + epoch_start)

    # D-152, D-159: the state claim at boundary height 1,000 names the next
    # set's hash; at 990 it does not.
    state_root = bytes([0x33]) * 32
    for height, extra in ((990, b""), (1000, next_set_hash)):
        claim = u64(height) + block1_id + u8(1) + state_root + extra
        statement = context + u64(0) + claim
        signature = sign(validators[0]["sk"], "state-signature", statement)
        vote = u64(0) + claim + validators[0]["id"] + signature
        emit(f"state_statement_{height}", statement)
        emit(f"msg_state_vote_{height}", u8(8) + vote)

    # E6.4 (D-171): the boundary certificate at 1,000 by every validator,
    # the epoch link it forms with the next set, and a version 2 snapshot
    # request naming the asker's epoch.
    boundary_claim = u64(1000) + block1_id + u8(1) + state_root + next_set_hash
    boundary_statement = context + u64(0) + boundary_claim
    boundary_signatures = [
        sign(v["sk"], "state-signature", boundary_statement) for v in validators
    ]
    every = u128(sum(1 << i for i in range(len(validators))))
    boundary_cert = u64(0) + boundary_claim + every + b"\x00" + b"".join(boundary_signatures)
    emit("boundary_certificate_1000", boundary_cert)
    emit("epoch_link_0", boundary_cert + sequence(entries))
    emit("msg_snapshot_request_v2", u8(9) + u64(4) + u64(1000) + u64(0))
    # E6.5 (D-177): a committed range carrying a state certificate after
    # its tip QC (here none); absent when there are none.
    emit(
        "msg_sync_response_certified",
        u8(6) + u64(5) + sequence([block1]) + option(None) + sequence([boundary_cert]),
    )

    # E6.3 (D-161 to D-164): block 1 executed by the toy executor. The
    # transaction's nonce 1 is ahead of 0 (gapped, no effect); the set change
    # is valid and becomes pending (receipt 0x05 ‖ outcome 0). The state
    # holds only the system elements: the current set of epoch 0 and the
    # pending set for epoch 1.
    current_element = u8(0x10) + u64(0) + sequence(entries)
    pending_element = u8(0x11) + u64(1) + sequence(entries)
    emit("exec_receipt_block1_tx", u8(2) + u64(0) + u64(1))
    emit("exec_receipt_block1_set_change", u8(5) + u8(0))
    emit("system_current_element", current_element)
    emit("system_pending_element", pending_element)
    root_preimage = u64(1) + block1_id + lthash16([current_element, pending_element])
    emit("exec_state_root_block1", h("state-root", root_preimage))
    # The version 3 snapshot: no entries, no nonces, then the system section.
    emit(
        "exec_snapshot_block1",
        u8(3) + u32(0) + u32(0) + u64(0) + sequence(entries) + b"\x01" + sequence(entries),
    )
    return out


def scenario_exchange_genesis():
    """The order-book scenario's exchange as a genesis section (D-123): BTC
    and USDC, the BTC/USDC market, A holding 1,000,000 BTC units and B
    100,000,000 USDC units, fees to F, no faucet."""
    a, b, fees = bytes([0x0A]) * 32, bytes([0x0B]) * 32, bytes([0x0F]) * 32
    btc, usdc = 0, 1
    return (
        sequence([u32(btc) + byte_string(b"BTC") + u8(8), u32(usdc) + byte_string(b"USDC") + u8(6)])
        + sequence(
            [u32(0) + u32(btc) + u32(usdc) + u64(10_000) + u64(1) + u64(1) + u16(10) + u16(20)]
        )
        + sequence([a + u32(btc) + u64(1_000_000), b + u32(usdc) + u64(100_000_000)])
        + fees
        + option(None)
    )


def build_orderbook():
    """docs/orderbook.md (D-111 to D-118): encodings, state elements, and one
    block worked by hand: two asks, one of them post-only, swept by a bid
    whose remainder rests."""
    out = []

    def emit(name, value):
        out.append((name, value))

    def order_id(height, tx_index, action_index):
        return u64(height) + u32(tx_index) + u16(action_index)

    a, b, fees = bytes([0x0A]) * 32, bytes([0x0B]) * 32, bytes([0x0F]) * 32
    btc, usdc = 0, 1
    # Assets and the BTC/USDC market: 0.0001 BTC lots, tick value 1 (0.01
    # USDC per BTC), minimum 1 lot, maker 10 bps, taker 20 bps.
    emit("ob_asset_btc", u32(btc) + byte_string(b"BTC") + u8(8))
    emit("ob_asset_usdc", u32(usdc) + byte_string(b"USDC") + u8(6))
    emit(
        "ob_market",
        u32(0) + u32(btc) + u32(usdc) + u64(10_000) + u64(1) + u64(1) + u16(10) + u16(20),
    )

    def place(side, price, size, tif):
        return u8(0) + u32(0) + u8(side) + u64(price) + u64(size) + u8(tif)

    body = sequence(
        [
            place(1, 6_500_000, 2, 2),
            u8(1) + u32(0) + order_id(7, 3, 1),
            u8(2) + u32(usdc) + b + u64(5),
            u8(3) + u32(btc) + a + u64(6),
        ]
    )
    emit("ob_body", body)

    emit("ob_result_done", u8(0))
    emit("ob_result_reasons", b"".join(u8(2) + u8(code) for code in range(12)))

    emit("ob_element_nonce", u8(1) + a + u64(1))
    emit("ob_element_balance", u8(2) + a + u32(btc) + u64(970_000) + u64(0))
    emit("ob_element_supply", u8(3) + u32(btc) + u64(1_000_000))
    emit(
        "ob_element_order",
        u8(4) + u32(0) + order_id(1, 2, 0) + b + u8(0) + u64(6_520_000) + u64(1),
    )

    # Genesis: A holds 1,000,000 BTC units, B 100,000,000 USDC units. Block 1
    # (each sender's nonce advanced once): tx 0 from A: a post-only ask, 2
    # lots at 6,500,000, and a GTC ask, 1 lot at 6,510,000; tx 2 from B: a
    # GTC bid, 4 lots at 6,520,000. Post-only runs first, then the GTC
    # orders in block order: A's second ask rests (no bids yet), B's bid
    # takes 2 lots at 6,500,000 and 1 at 6,510,000, and 1 lot rests.
    emit(
        "ob_scenario_body_a",
        sequence([place(1, 6_500_000, 2, 2), place(1, 6_510_000, 1, 0)]),
    )
    emit("ob_scenario_body_b", sequence([place(0, 6_520_000, 4, 0)]))

    def fill(maker_order, maker, price, size, taker_fee, maker_fee):
        return maker_order + maker + u64(price) + u64(size) + u64(taker_fee) + u64(maker_fee)

    def fee(amount, bps):
        return -(-amount * bps // 10_000)

    # Fill 1: base 20,000, quote 13,000,000; fill 2: base 10,000, quote 6,510,000.
    f1 = fill(order_id(1, 0, 0), a, 6_500_000, 2, fee(20_000, 20), fee(13_000_000, 10))
    f2 = fill(order_id(1, 0, 1), a, 6_510_000, 1, fee(10_000, 20), fee(6_510_000, 10))
    assert (fee(20_000, 20), fee(13_000_000, 10), fee(10_000, 20), fee(6_510_000, 10)) == (
        40,
        13_000,
        20,
        6_510,
    )

    def placed(oid, filled, rested, fills, end):
        return u8(1) + oid + u64(filled) + u64(rested) + sequence(fills) + u8(end)

    results_a = sequence(
        [placed(order_id(1, 0, 0), 0, 2, [], 0), placed(order_id(1, 0, 1), 0, 1, [], 0)]
    )
    results_b = sequence([placed(order_id(1, 2, 0), 3, 1, [f1, f2], 0)])
    emit("ob_scenario_results", results_a + results_b)

    nonces = [a + u64(1), b + u64(1)]
    balances = [
        a + u32(btc) + u64(970_000) + u64(0),
        a + u32(usdc) + u64(19_490_490) + u64(0),
        b + u32(btc) + u64(29_940) + u64(0),
        b + u32(usdc) + u64(73_970_000) + u64(6_520_000),
        fees + u32(btc) + u64(60) + u64(0),
        fees + u32(usdc) + u64(19_510) + u64(0),
    ]
    supplies = [u32(btc) + u64(1_000_000), u32(usdc) + u64(100_000_000)]
    orders = [u32(0) + order_id(1, 2, 0) + b + u8(0) + u64(6_520_000) + u64(1)]
    # Conservation, checked here rather than trusted.
    assert 970_000 + 29_940 + 60 == 1_000_000
    assert 19_490_490 + 73_970_000 + 6_520_000 + 19_510 == 100_000_000
    emit(
        "ob_scenario_state",
        u8(2) + sequence(nonces) + sequence(balances) + sequence(supplies) + sequence(orders),
    )
    elements = (
        [u8(1) + n for n in nonces]
        + [u8(2) + x for x in balances]
        + [u8(3) + x for x in supplies]
        + [u8(4) + x for x in orders]
    )
    emit("ob_scenario_accumulator", lthash16(elements))

    # D-123: the same exchange as a protocol version 1 genesis (no faucet),
    # over the version 0 vectors' validators (seeds 1..4, powers 1..4).
    exchange = scenario_exchange_genesis()
    emit("ob_exchange_genesis", exchange)
    validators = []
    for seed in range(1, 5):
        _, pk = keypair(seed)
        validators.append(h("validator-id", pk) + pk + u64(seed))
    validators.sort(key=lambda v: v[:32])
    config = (
        u16(1)
        + sequence(validators)
        + u64(250) + u64(1000) + u64(30000)
        + u32(65536) + u32(10000) + u32(4194304) + u32(64)
        + u8(1)
        + exchange
    )
    emit("ob_genesis_config_v1", config)
    emit("ob_chain_id_v1", h("protocol-config", config))
    # D-124: B's transaction receipt in the scenario block.
    emit("ob_receipt_applied", u8(0) + results_b)
    return out


# --- ZIP-215 (D-137) --------------------------------------------------------
#
# An independent, deliberately plain Ed25519 verifier in the arithmetic of
# RFC 8032 section 5.1, with the validity rules of ZIP-215 and D-137:
#
# - A and R: any encoding of a curve point, canonical or not (y is read mod p);
# - s: canonical (below L);
# - [8][s]B = [8]R + [8][k]A, with k = SHA-512(R bytes ‖ A bytes ‖ M) mod L;
# - and, beyond ZIP-215, A of small order is refused (verdict 1).
#
# Verdicts: 0 valid, 1 invalid key, 2 invalid signature.

P = 2**255 - 19
L = 2**252 + 27742317777372353535851937790883648493
D = -121665 * pow(121666, P - 2, P) % P
SQRT_M1 = pow(2, (P - 1) // 4, P)
IDENTITY = (0, 1, 1, 0)


def point_add(a, b):
    x1, y1, z1, t1 = a
    x2, y2, z2, t2 = b
    aa = (y1 - x1) * (y2 - x2) % P
    bb = (y1 + x1) * (y2 + x2) % P
    cc = 2 * t1 * t2 * D % P
    dd = 2 * z1 * z2 % P
    e, f, g, h_ = bb - aa, dd - cc, dd + cc, bb + aa
    return (e * f % P, g * h_ % P, f * g % P, e * h_ % P)


def point_mul(n, point):
    out = IDENTITY
    while n > 0:
        if n & 1:
            out = point_add(out, point)
        point = point_add(point, point)
        n >>= 1
    return out


def point_neg(point):
    x, y, z, t = point
    return (-x % P, y, z, -t % P)


def point_equal(a, b):
    return (a[0] * b[2] - b[0] * a[2]) % P == 0 and (a[1] * b[2] - b[1] * a[2]) % P == 0


def point_compress(point):
    x, y, z, _ = point
    zinv = pow(z, P - 2, P)
    x, y = x * zinv % P, y * zinv % P
    return (y | ((x & 1) << 255)).to_bytes(32, "little")


def point_decompress(encoding):
    """Any encoding: y is taken mod p and x = 0 with the sign bit is kept."""
    value = int.from_bytes(encoding, "little")
    sign = value >> 255
    y = (value & ((1 << 255) - 1)) % P
    x2 = (y * y - 1) * pow(D * y * y + 1, P - 2, P) % P
    x = pow(x2, (P + 3) // 8, P)
    if (x * x - x2) % P != 0:
        x = x * SQRT_M1 % P
    if (x * x - x2) % P != 0:
        return None
    if (x & 1) != sign:
        x = -x % P
    return (x, y, 1, x * y % P)


BASE = point_decompress(
    (4 * pow(5, P - 2, P) % P).to_bytes(32, "little")
)


def small_order(point):
    return point_equal(point_mul(8, point), IDENTITY)


def challenge(r_bytes, a_bytes, message):
    return int.from_bytes(hashlib.sha512(r_bytes + a_bytes + message).digest(), "little") % L


def zip215_verdict(a_bytes, signature, message):
    a = point_decompress(a_bytes)
    if a is None or small_order(a):
        return 1
    r = point_decompress(signature[:32])
    s = int.from_bytes(signature[32:], "little")
    if r is None or s >= L:
        return 2
    k = challenge(signature[:32], a_bytes, message)
    lhs = point_mul(8, point_mul(s, BASE))
    rhs = point_mul(8, point_add(r, point_mul(k, a)))
    return 0 if point_equal(lhs, rhs) else 2


def secret_scalar(seed):
    digest = bytearray(hashlib.sha512(seed).digest()[:32])
    digest[0] &= 248
    digest[31] &= 127
    digest[31] |= 64
    return int.from_bytes(digest, "little")


def build_zip215():
    out = []
    torsion = [IDENTITY]
    # A point of order 8: the canonical encoding of y = sqrt(...) is easiest
    # found by clearing the prime-order part of a non-torsion point.
    probe = 2
    while len(torsion) < 8:
        candidate = point_decompress(probe.to_bytes(32, "little"))
        probe += 1
        if candidate is None:
            continue
        t = point_mul(L, candidate)
        if point_equal(point_mul(4, t), IDENTITY):
            continue
        torsion = [point_mul(i, t) for i in range(8)]
    canonical = [point_compress(t) for t in torsion]
    non_canonical = []
    for y in range(19):
        for sign_bit in (0, 1):
            encoding = ((y + P) | (sign_bit << 255)).to_bytes(32, "little")
            point = point_decompress(encoding)
            if point is not None:
                non_canonical.append((encoding, point))
    for sign_only in (b"\x01" + b"\x00" * 30 + b"\x80", b"\xec" + b"\xff" * 31):
        non_canonical.append((sign_only, point_decompress(sign_only)))
    small_r = canonical + [e for e, p in non_canonical if small_order(p)]
    large_non_canonical = [e for e, p in non_canonical if not small_order(p)]

    cases = []

    def case(key, signature, statement):
        cases.append((key, signature, statement))

    for seed in (1, 2, 3):
        sk, pk = keypair(seed)
        statement = b"zip215 honest " + bytes([seed])
        honest = sign(sk, "transaction-signature", statement)
        message = h("transaction-signature", statement)
        a = secret_scalar(bytes([seed]) * 32)
        case(pk, honest, statement)
        # Tampered statement, and a signature from the wrong key.
        case(pk, honest, statement + b"!")
        case(keypair(seed + 10)[1], honest, statement)
        # s + L: the same scalar, encoded non-canonically.
        s = int.from_bytes(honest[32:], "little")
        case(pk, honest[:32] + (s + L).to_bytes(32, "little"), statement)
        # R plus a torsion point: valid only under the cofactored equation.
        r = point_decompress(honest[:32])
        shifted = point_compress(point_add(r, torsion[seed]))
        k = challenge(shifted, pk, message)
        case(pk, shifted + ((k * a) % L).to_bytes(32, "little"), statement)
        # A plus a torsion point (E5.6 audit, 2026-11-10): a key with a
        # small-order component is valid under the cofactored equation, with
        # k over its own bytes; the plain key's signature is refused under it.
        mixed = point_compress(point_add(point_decompress(pk), torsion[seed + 3]))
        nonce = (s - challenge(honest[:32], pk, message) * a) % L
        k_mixed = challenge(honest[:32], mixed, message)
        case(mixed, honest[:32] + ((nonce + k_mixed * a) % L).to_bytes(32, "little"), statement)
        case(mixed, honest, statement)
        # R of small order, canonical or not, with s = k·a.
        for r_bytes in small_r[seed - 1 :: 3]:
            k = challenge(r_bytes, pk, message)
            case(pk, r_bytes + ((k * a) % L).to_bytes(32, "little"), statement)
        # R not on the curve.
        case(pk, (2).to_bytes(32, "little") + honest[32:], statement)
    # Small-order keys, which ZIP-215 alone would accept with s = 0.
    for a_bytes in small_r:
        case(a_bytes, a_bytes + bytes(32), b"zip215 small key")
    # Non-canonical encodings of points that are not small: valid keys, but
    # no signature here verifies.
    for a_bytes in large_non_canonical:
        case(a_bytes, small_r[1] + bytes(32), b"zip215 non-canonical key")

    for n, (key, signature, statement) in enumerate(cases):
        verdict = zip215_verdict(key, signature, h("transaction-signature", statement))
        out.append((f"zip215_{n:02}_key", key))
        out.append((f"zip215_{n:02}_signature", signature))
        out.append((f"zip215_{n:02}_statement", statement))
        out.append((f"zip215_{n:02}_verdict", u8(verdict)))
    # Every verdict occurs.
    verdicts = {v[0] for name, v in out if name.endswith("_verdict")}
    assert verdicts == {0, 1, 2}, verdicts
    return out


# --- Commitment version 2 (D-202) -------------------------------------------
#
# A compact binary sparse Merkle tree over the exchange's state elements
# (docs/orderbook.md). Each element's key is its identity prefix; its path is
# BLAKE3(state-key, key), read from the most significant bit. A subtree with
# no element is EMPTY (32 zero bytes); a subtree with one element is that
# element's leaf, BLAKE3(state-leaf, path || element), wherever it sits; any
# other subtree is BLAKE3(state-node, left || right), split on the next bit.

SMT_EMPTY = bytes(32)
SMT_MAX_SIBLINGS = 256
SMT_MAX_ELEMENT = 128


def smt_key(element):
    """The identity prefix of an element: what names it, not what it holds."""
    tag = element[0]
    length = {1: 1 + 32, 2: 1 + 32 + 4, 3: 1 + 4, 4: 1 + 4 + 14}.get(tag)
    if length is None or len(element) <= length:
        raise ValueError(f"not a state element: {element.hex()}")
    return element[:length]


def smt_path(key):
    return h("state-key", key)


def smt_bit(path, i):
    return (path[i // 8] >> (7 - i % 8)) & 1


def smt_leaf(path, element):
    return h("state-leaf", path + element)


def smt_node(left, right):
    return h("state-node", left + right)


def smt_subtree(items, depth):
    """`items` are (path, element) pairs that agree on their first `depth` bits."""
    if not items:
        return SMT_EMPTY
    if len(items) == 1:
        return smt_leaf(*items[0])
    left = [x for x in items if smt_bit(x[0], depth) == 0]
    right = [x for x in items if smt_bit(x[0], depth) == 1]
    return smt_node(smt_subtree(left, depth + 1), smt_subtree(right, depth + 1))


def smt_items(elements):
    items = [(smt_path(smt_key(e)), e) for e in elements]
    if len({path for path, _ in items}) != len(items):
        raise ValueError("two elements with one key")
    return sorted(items)


def smt_root(elements):
    return smt_subtree(smt_items(elements), 0)


def smt_prove(elements, key):
    """Siblings from the root down, then what ends the path: the empty
    subtree, or the one leaf of its subtree (the element, or another one)."""
    path = smt_path(key)
    current = smt_items(elements)
    siblings = []
    while len(current) > 1:
        depth = len(siblings)
        bit = smt_bit(path, depth)
        siblings.append(smt_subtree([x for x in current if smt_bit(x[0], depth) != bit], depth + 1))
        current = [x for x in current if smt_bit(x[0], depth) == bit]
    terminal = current[0][1] if current else None
    return siblings, terminal


def smt_encode_proof(siblings, terminal):
    end = u8(0) if terminal is None else u8(1) + byte_string(terminal)
    return sequence(siblings) + end


def smt_verify(root, key, siblings, terminal):
    """The element under `key` if the proof holds and it is present, None if
    the proof holds and it is absent; ValueError if the proof does not hold."""
    path = smt_path(key)
    depth = len(siblings)
    if depth > SMT_MAX_SIBLINGS:
        raise ValueError("too many siblings")
    if terminal is None:
        node = SMT_EMPTY
    else:
        if len(terminal) > SMT_MAX_ELEMENT:
            raise ValueError("element too long")
        other = smt_path(smt_key(terminal))
        # The leaf ending the path must lie under it: same first `depth` bits.
        if any(smt_bit(other, i) != smt_bit(path, i) for i in range(depth)):
            raise ValueError("the leaf is not on the path")
        node = smt_leaf(other, terminal)
    for i in reversed(range(depth)):
        sibling = siblings[i]
        node = smt_node(node, sibling) if smt_bit(path, i) == 0 else smt_node(sibling, node)
    if node != root:
        raise ValueError("the proof does not reach the root")
    if terminal is not None and smt_key(terminal) == key:
        return terminal
    return None


def build_v3():
    """Protocol version 3 (D-203): the genesis (the exchange, epoch length
    1,000), state votes under commitment 2 below and at a boundary (the
    claim is encoded as commitment 1's, the next set's hash included at the
    boundary), the commitment 2 certificate, and a snapshot response whose
    offer carries it after the epoch links."""
    out = []

    def emit(name, value):
        out.append((name, value))

    validators = []
    for seed in range(1, 5):
        sk, pk = keypair(seed)
        validators.append({"id": h("validator-id", pk), "pk": pk, "power": seed, "sk": sk})
    validators.sort(key=lambda v: v["id"])
    entries = [v["id"] + v["pk"] + u64(v["power"]) for v in validators]
    timing = u64(250) + u64(1000) + u64(30000)
    limits = u32(65536) + u32(10000) + u32(4194304) + u32(64)
    config = (
        u16(3) + sequence(entries) + timing + limits + u8(1) + scenario_exchange_genesis()
        + u64(1000)
    )
    chain_id = h("protocol-config", config)
    context = chain_id + u16(3)
    emit("genesis_config", config)
    emit("chain_id", chain_id)
    emit("context", context)

    block = bytes([0x44]) * 32
    lthash_root = bytes([0x33]) * 32
    tree_root = bytes([0x55]) * 32
    next_set_hash = h("validator-set", u64(1) + sequence(entries))

    def claim(height, commitment, root):
        extra = next_set_hash if height % 1000 == 0 else b""
        return u64(height) + block + u8(commitment) + root + extra

    for height in (990, 1000):
        c = claim(height, 2, tree_root)
        statement = context + u64(0) + c
        signature = sign(validators[0]["sk"], "state-signature", statement)
        emit(f"tree_statement_{height}", statement)
        emit(f"msg_tree_vote_{height}", u8(8) + u64(0) + c + validators[0]["id"] + signature)

    every = u128((1 << len(validators)) - 1)

    def certificate(c):
        statement = context + u64(0) + c
        signatures = [sign(v["sk"], "state-signature", statement) for v in validators]
        return u64(0) + c + every + b"\x00" + b"".join(signatures)

    lthash_cert = certificate(claim(1000, 1, lthash_root))
    tree_cert = certificate(claim(1000, 2, tree_root))
    emit("tree_certificate_1000", tree_cert)
    # The offer: commitment 1's certificate, a snapshot, no blocks, a tip QC
    # for view 1, no epoch links, then commitment 2's certificate.
    vote_statement = context + u64(0) + u64(1) + block
    qc = u64(0) + u64(1) + block + every + b"\x00" + b"".join(
        sign(v["sk"], "vote-signature", vote_statement) for v in validators
    )
    offer = lthash_cert + byte_string(b"snapshot") + sequence([]) + qc + sequence([]) + tree_cert
    emit("msg_snapshot_response_v3", u8(10) + u64(6) + b"\x01" + offer)
    return out


def build_commitment_v2():
    """docs/orderbook.md, "Commitment version 2" (D-202): keys, paths and
    leaves of each element kind, the root of a small state, proofs of
    presence and of absence, proofs that must fail, the root after a block,
    and the version 2 statement a validator signs (protocol version 3)."""
    out = []

    def emit(name, value):
        out.append((name, value))

    def nonce(account, n):
        return u8(1) + account + u64(n)

    def balance(account, asset, available, locked):
        return u8(2) + account + u32(asset) + u64(available) + u64(locked)

    def supply(asset, amount):
        return u8(3) + u32(asset) + u64(amount)

    def order(market, height, tx, action, owner, side, price, remaining):
        return (
            u8(4) + u32(market) + u64(height) + u32(tx) + u16(action)
            + owner + u8(side) + u64(price) + u64(remaining)
        )

    a, b = bytes([0x0A]) * 32, bytes([0x0B]) * 32
    btc, usdc = 0, 1
    examples = {
        "nonce": nonce(a, 1),
        "balance": balance(a, btc, 970_000, 0),
        "supply": supply(btc, 1_000_000),
        "order": order(0, 1, 2, 0, b, 0, 6_520_000, 1),
    }
    emit("cv2_empty_root", SMT_EMPTY)
    for kind, element in examples.items():
        key = smt_key(element)
        emit(f"cv2_key_{kind}", key)
        emit(f"cv2_path_{kind}", smt_path(key))
        emit(f"cv2_leaf_{kind}", smt_leaf(smt_path(key), element))
    emit("cv2_root_single", smt_root([examples["nonce"]]))
    assert smt_root([examples["nonce"]]) == smt_leaf(smt_path(smt_key(examples["nonce"])), examples["nonce"])

    # Two accounts whose balance paths share a long prefix: the first pair,
    # in account order, of the first 300 accounts with the longest prefix.
    def account(i):
        return i.to_bytes(32, "big")

    def shared(x, y):
        n = 0
        while n < 256 and smt_bit(x, n) == smt_bit(y, n):
            n += 1
        return n

    paths = [smt_path(smt_key(balance(account(i), usdc, 1, 0))) for i in range(300)]
    best = max(
        ((shared(paths[i], paths[j]), i, j) for i in range(300) for j in range(i + 1, 300)),
        key=lambda t: (t[0], -t[1], -t[2]),
    )
    prefix, deep_i, deep_j = best
    deep_a = balance(account(deep_i), usdc, 250_000_000, 0)
    deep_b = balance(account(deep_j), usdc, 125_000_000, 5_000_000)
    emit("cv2_deep_prefix", u16(prefix))

    state = [
        nonce(a, 1),
        nonce(b, 1),
        balance(a, btc, 970_000, 0),
        balance(a, usdc, 19_520_000, 0),
        balance(b, btc, 30_000, 0),
        balance(b, usdc, 80_440_000, 6_520_000),
        supply(btc, 1_000_000),
        supply(usdc, 100_000_000),
        order(0, 1, 2, 0, b, 0, 6_520_000, 1),
        deep_a,
        deep_b,
    ]
    root = smt_root(state)
    emit("cv2_state", sequence([byte_string(e) for _, e in smt_items(state)]))
    emit("cv2_root", root)
    # The root depends on the set, not the order the elements came in.
    assert smt_root(list(reversed(state))) == root

    def proof_vectors(name, key, expect):
        siblings, terminal = smt_prove(state, key)
        assert smt_verify(root, key, siblings, terminal) == expect
        emit(f"cv2_{name}_key", key)
        emit(f"cv2_{name}_proof", smt_encode_proof(siblings, terminal))
        return siblings, terminal

    proof_vectors("member_order", smt_key(examples["order"]), examples["order"])
    deep_siblings, _ = proof_vectors("member_deep", smt_key(deep_a), deep_a)
    assert len(deep_siblings) > prefix

    # Absent keys: the first account (from 0x100) whose balance key ends on
    # an empty subtree, and the first that ends on another element's leaf.
    def absent_ending(want_empty):
        for i in range(0x100, 0x10000):
            key = smt_key(balance(account(i), btc, 1, 0))
            siblings, terminal = smt_prove(state, key)
            if (terminal is None) == want_empty:
                return key
        raise RuntimeError("no such key")

    proof_vectors("absent_empty", absent_ending(True), None)
    _, other = proof_vectors("absent_leaf", absent_ending(False), None)
    assert other is not None

    # Proofs that must fail: a flipped sibling bit; a present element with a
    # changed value; another element's leaf off the path asked about.
    siblings, terminal = smt_prove(state, smt_key(examples["order"]))
    flipped = [bytes([siblings[0][0] ^ 1]) + siblings[0][1:]] + siblings[1:]
    changed = order(0, 1, 2, 0, b, 0, 6_520_000, 2)
    bad = [
        ("invalid_sibling", smt_key(examples["order"]), flipped, terminal),
        ("invalid_value", smt_key(examples["order"]), siblings, changed),
    ]
    off_key = absent_ending(True)
    off_siblings, _ = smt_prove(state, off_key)
    bad.append(("invalid_off_path", off_key, off_siblings, deep_a))
    for name, key, sibs, term in bad:
        try:
            smt_verify(root, key, sibs, term)
        except ValueError:
            pass
        else:
            raise AssertionError(f"{name} verified")
        emit(f"cv2_{name}_key", key)
        emit(f"cv2_{name}_proof", smt_encode_proof(sibs, term))

    # The bounds: more than 256 siblings, or an element over 128 bytes, is
    # refused before any hashing.
    for sibs, term in ([SMT_EMPTY] * 257, None), ([], u8(1) + a + bytes(100)):
        try:
            smt_verify(root, smt_key(examples["nonce"]), sibs, term)
        except ValueError as error:
            assert "too many" in str(error) or "too long" in str(error), error
        else:
            raise AssertionError("an oversized proof verified")

    # One block later: A's balance changes, B's nonce element is unchanged,
    # the order fills and leaves, a new order rests.
    after = [e for e in state if e not in (balance(a, btc, 970_000, 0), examples["order"])]
    after += [balance(a, btc, 960_000, 10_000), order(0, 2, 0, 0, a, 1, 6_530_000, 1)]
    emit("cv2_root_after", smt_root(after))

    # The version 2 statement (protocol version 3, D-203): the bare tree root
    # under commitment 2, signed like version 1's (D-127).
    context = bytes([0x33]) * 32 + u16(3)
    claim = u64(10) + bytes([0x44]) * 32 + u8(2) + root
    statement = context + u64(0) + claim
    sk, pk = keypair(1)
    emit("cv2_statement", statement)
    emit("cv2_statement_digest", h("state-signature", statement))
    emit("cv2_statement_signature", pk + sign(sk, "state-signature", statement))
    return out


# --- W4: wallet accounts and agents (D-209, D-212) ---------------------------
#
# An independent Keccak-256, secp256k1 (RFC 6979 signing, recovery) and
# EIP-712 encoder, written from FIPS 202 / SEC 2 / RFC 6979 / EIP-712 and
# checked against EIP-712's published example before any vector is written.

KECCAK_RC = [
    0x0000000000000001, 0x0000000000008082, 0x800000000000808A, 0x8000000080008000,
    0x000000000000808B, 0x0000000080000001, 0x8000000080008081, 0x8000000000008009,
    0x000000000000008A, 0x0000000000000088, 0x0000000080008009, 0x000000008000000A,
    0x000000008000808B, 0x800000000000008B, 0x8000000000008089, 0x8000000000008003,
    0x8000000000008002, 0x8000000000000080, 0x000000000000800A, 0x800000008000000A,
    0x8000000080008081, 0x8000000000008080, 0x0000000080000001, 0x8000000080008008,
]
# Rotation offsets r[x][y].
KECCAK_ROT = [
    [0, 36, 3, 41, 18],
    [1, 44, 10, 45, 2],
    [62, 6, 43, 15, 61],
    [28, 55, 25, 21, 56],
    [27, 20, 39, 8, 14],
]
MASK64 = (1 << 64) - 1


def _rol(v, n):
    return ((v << n) | (v >> (64 - n))) & MASK64 if n else v


def _keccak_f(a):
    for rc in KECCAK_RC:
        c = [a[x][0] ^ a[x][1] ^ a[x][2] ^ a[x][3] ^ a[x][4] for x in range(5)]
        d = [c[(x - 1) % 5] ^ _rol(c[(x + 1) % 5], 1) for x in range(5)]
        a = [[a[x][y] ^ d[x] for y in range(5)] for x in range(5)]
        b = [[0] * 5 for _ in range(5)]
        for x in range(5):
            for y in range(5):
                b[y][(2 * x + 3 * y) % 5] = _rol(a[x][y], KECCAK_ROT[x][y])
        a = [[b[x][y] ^ ((~b[(x + 1) % 5][y]) & b[(x + 2) % 5][y]) for y in range(5)]
             for x in range(5)]
        a[0][0] ^= rc
    return a


def keccak256(data):
    """Keccak-256 as Ethereum uses it: rate 136 bytes, padding 0x01 ... 0x80
    (not SHA3-256's 0x06)."""
    rate = 136
    padded = bytearray(data) + b"\x01"
    while len(padded) % rate:
        padded.append(0)
    padded[-1] |= 0x80
    a = [[0] * 5 for _ in range(5)]
    for off in range(0, len(padded), rate):
        block = padded[off:off + rate]
        for i in range(rate // 8):
            x, y = i % 5, i // 5
            a[x][y] ^= int.from_bytes(block[8 * i:8 * i + 8], "little")
        a = _keccak_f(a)
    out = b""
    for i in range(4):
        x, y = i % 5, i // 5
        out += a[x][y].to_bytes(8, "little")
    return out


SECP_P = 2**256 - 2**32 - 977
SECP_N = 0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEBAAEDCE6AF48A03BBFD25E8CD0364141
SECP_G = (
    0x79BE667EF9DCBBAC55A06295CE870B07029BFCDB2DCE28D959F2815B16F81798,
    0x483ADA7726A3C4655DA4FBFC0E1108A8FD17B448A68554199C47D08FFB10D4B8,
)


def secp_add(a, b):
    if a is None:
        return b
    if b is None:
        return a
    if a[0] == b[0] and (a[1] + b[1]) % SECP_P == 0:
        return None
    if a == b:
        lam = 3 * a[0] * a[0] * pow(2 * a[1], -1, SECP_P)
    else:
        lam = (b[1] - a[1]) * pow(b[0] - a[0], -1, SECP_P)
    lam %= SECP_P
    x = (lam * lam - a[0] - b[0]) % SECP_P
    return (x, (lam * (a[0] - x) - a[1]) % SECP_P)


def secp_mul(k, point):
    out = None
    while k:
        if k & 1:
            out = secp_add(out, point)
        point = secp_add(point, point)
        k >>= 1
    return out


def eth_address(point):
    return keccak256(point[0].to_bytes(32, "big") + point[1].to_bytes(32, "big"))[12:]


def _hmac(key, data):
    import hmac

    return hmac.new(key, data, hashlib.sha256).digest()


def rfc6979_k(secret, digest):
    x = secret.to_bytes(32, "big")
    h1 = (int.from_bytes(digest, "big") % SECP_N).to_bytes(32, "big")
    v, k = b"\x01" * 32, b"\x00" * 32
    k = _hmac(k, v + b"\x00" + x + h1)
    v = _hmac(k, v)
    k = _hmac(k, v + b"\x01" + x + h1)
    v = _hmac(k, v)
    while True:
        v = _hmac(k, v)
        candidate = int.from_bytes(v, "big")
        if 1 <= candidate < SECP_N:
            return candidate
        k = _hmac(k, v + b"\x00")
        v = _hmac(k, v)


def secp_sign(secret, digest):
    """(r, s, v) with low s and v in {27, 28}."""
    z = int.from_bytes(digest, "big")
    k = rfc6979_k(secret, digest)
    point = secp_mul(k, SECP_G)
    assert point[0] < SECP_N
    r = point[0] % SECP_N
    s = pow(k, -1, SECP_N) * (z + r * secret) % SECP_N
    recid = point[1] & 1
    if s > SECP_N // 2:
        s, recid = SECP_N - s, recid ^ 1
    return r, s, 27 + recid


def secp_recover(digest, r, s, v):
    """The address D-212's check accepts, or None: r, s in [1, n-1], low s,
    v in {27, 28}."""
    if not (1 <= r < SECP_N and 1 <= s < SECP_N) or s > SECP_N // 2 or v not in (27, 28):
        return None
    rhs = (pow(r, 3, SECP_P) + 7) % SECP_P
    y = pow(rhs, (SECP_P + 1) // 4, SECP_P)
    if y * y % SECP_P != rhs:
        return None
    if y & 1 != v - 27:
        y = SECP_P - y
    z = int.from_bytes(digest, "big")
    r_inv = pow(r, -1, SECP_N)
    q = secp_add(secp_mul(s * r_inv % SECP_N, (r, y)),
                 secp_mul((-z * r_inv) % SECP_N, SECP_G))
    return None if q is None else eth_address(q)


def eip712_encode_type(name, types):
    deps = set()

    def walk(t):
        for _, ftype in types[t]:
            base = ftype
            if base in types and base not in deps:
                deps.add(base)
                walk(base)

    walk(name)
    deps.discard(name)
    out = ""
    for t in [name] + sorted(deps):
        out += t + "(" + ",".join(f"{ftype} {fname}" for fname, ftype in types[t]) + ")"
    return out.encode()


def eip712_hash_struct(name, types, value):
    enc = keccak256(eip712_encode_type(name, types))
    for fname, ftype in types[name]:
        field = value[fname]
        if ftype in types:
            enc += eip712_hash_struct(ftype, types, field)
        elif ftype == "string":
            enc += keccak256(field.encode())
        elif ftype == "bytes32":
            assert len(field) == 32
            enc += field
        elif ftype == "address":
            enc += bytes(12) + field
        elif ftype.startswith("uint"):
            enc += field.to_bytes(32, "big")
        else:
            raise ValueError(ftype)
    return keccak256(enc)


def eip712_digest(types, domain, primary, message):
    separator = eip712_hash_struct("EIP712Domain", types, domain)
    return keccak256(b"\x19\x01" + separator + eip712_hash_struct(primary, types, message))


def check_wallet_primitives():
    """FIPS 202's empty Keccak, EIP-155's example key and EIP-712's Mail
    example (domain separator, struct hash, digest, signature)."""
    assert keccak256(b"").hex() == (
        "c5d2460186f7233c927e7db2dcc703c0e500b653ca82273b7bfad8045d85a470")
    assert eth_address(secp_mul(int("46" * 32, 16), SECP_G)).hex() == (
        "9d8a62f656a8d1615c1294fd71e9cfb3e4855a4f")
    types = {
        "EIP712Domain": [("name", "string"), ("version", "string"), ("chainId", "uint256"),
                         ("verifyingContract", "address")],
        "Person": [("name", "string"), ("wallet", "address")],
        "Mail": [("from", "Person"), ("to", "Person"), ("contents", "string")],
    }
    domain = {"name": "Ether Mail", "version": "1", "chainId": 1,
              "verifyingContract": bytes.fromhex("cc" * 20)}
    mail = {
        "from": {"name": "Cow", "wallet": bytes.fromhex("cd2a3d9f938e13cd947ec05abc7fe734df8dd826")},
        "to": {"name": "Bob", "wallet": bytes.fromhex("bb" * 20)},
        "contents": "Hello, Bob!",
    }
    assert eip712_hash_struct("EIP712Domain", types, domain).hex() == (
        "f2cee375fa42b42143804025fc449deafd50cc031ca257e0b194a650a912090f")
    assert eip712_hash_struct("Mail", types, mail).hex() == (
        "c52c0ee5d84264471806290a3f2c4cecfc5490626bf912d01f240d7a274b371e")
    digest = eip712_digest(types, domain, "Mail", mail)
    assert digest.hex() == "be609aee343fb3c4b28e1df9e632fca64fcfaede20f02e86244efddf30957bd2"
    cow = int.from_bytes(keccak256(b"cow"), "big")
    assert eth_address(secp_mul(cow, SECP_G)) == mail["from"]["wallet"]
    r, s, v = secp_sign(cow, digest)
    assert (v, r, s) == (
        28,
        0x4355C47D63924E8A72E509B65029052EB6C299D53A04E167C5775FD466751C9D,
        0x07299936D304C153F6443DFA05F40FF007D72911B6F72307F996231605B91562,
    )
    assert secp_recover(digest, r, s, v) == mail["from"]["wallet"]
    # The malleable twin recovers the same key, and the check refuses it.
    assert secp_recover(digest, r, SECP_N - s, 55 - v) is None


W4_TYPES = {
    "EIP712Domain": [("name", "string"), ("version", "string")],
    "ApproveAgent": [("chain", "bytes32"), ("accountNonce", "uint64"), ("agent", "bytes32"),
                     ("agentName", "string"), ("notice", "string")],
    "RevokeAgent": [("chain", "bytes32"), ("accountNonce", "uint64"), ("agent", "bytes32")],
}
W4_DOMAIN = {"name": "Sagittarius", "version": "1"}
W4_NOTICE = "This key can place and cancel orders for 30 days. It cannot move funds."
OCMS_DOMAIN = b"\xffsolana offchain"
AGENT_LIFETIME = 2_592_000_000
SAFE_NAME = set(b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789 ._-")


def solana_text(kind, chain, nonce, agent, name=None):
    lines = [
        "Sagittarius: approve an agent key for this account" if kind == "approve"
        else "Sagittarius: revoke an agent key of this account",
        f"Chain: {chain.hex()}",
        f"Account nonce: {nonce}",
        f"Agent: {agent.hex()}",
    ]
    if kind == "approve":
        lines += [f"Agent name: {name}", W4_NOTICE]
    return "\n".join(lines).encode()


def ocms_v1(signer, text):
    return OCMS_DOMAIN + u8(1) + u8(1) + signer + text


def check_wallet_action(entry, context):
    """The spec's verdict on a wallet action entry (kind 2): "ok",
    "Malformed" or "BadSignature" (nonces aside)."""
    from nacl.exceptions import BadSignatureError
    from nacl.signing import VerifyKey

    if entry[0] != 2:
        return "Malformed"
    b = entry[1:]
    scheme = b[0]
    width = {1: 20, 2: 32}.get(scheme)
    if width is None:
        return "Malformed"
    address, b = b[1:1 + width], b[1 + width:]
    nonce, b = int.from_bytes(b[:8], "big"), b[8:]
    tag, agent, b = b[0], b[1:33], b[33:]
    name = None
    if tag == 0:
        n = int.from_bytes(b[:4], "big")
        name, b = b[4:4 + n], b[4 + n:]
        if not (1 <= len(name) <= 32 and set(name) <= SAFE_NAME):
            return "Malformed"
        name = name.decode()
    elif tag != 1:
        return "Malformed"
    chain = context[:32]
    if scheme == 1:
        if len(b) != 65:
            return "Malformed"
        if tag == 0:
            message = {"chain": chain, "accountNonce": nonce, "agent": agent,
                       "agentName": name, "notice": W4_NOTICE}
            digest = eip712_digest(W4_TYPES, W4_DOMAIN, "ApproveAgent", message)
        else:
            digest = eip712_digest(W4_TYPES, W4_DOMAIN, "RevokeAgent",
                                   {"chain": chain, "accountNonce": nonce, "agent": agent})
        r, s_, v = int.from_bytes(b[:32], "big"), int.from_bytes(b[32:64], "big"), b[64]
        if v not in (27, 28):
            return "Malformed"
        return "ok" if secp_recover(digest, r, s_, v) == address else "BadSignature"
    if len(b) != 65 or b[0] not in (0, 1):
        return "Malformed"
    text = solana_text("approve" if tag == 0 else "revoke", chain, nonce, agent, name)
    signed = ocms_v1(address, text) if b[0] == 0 else text
    try:
        VerifyKey(address).verify(signed, b[1:])
    except BadSignatureError:
        return "BadSignature"
    return "ok"


def check_agent_signature(entry, context):
    from nacl.exceptions import BadSignatureError
    from nacl.signing import VerifyKey

    b = entry[1:]
    account, agent, rest = b[:32], b[32:64], b[64:]
    n = int.from_bytes(rest[16:20], "big")
    body, signature = rest[20:20 + n], rest[20 + n:]
    preimage = context + account + agent + rest[:16] + byte_string(body)
    try:
        VerifyKey(agent).verify(h("agent-signature", preimage), signature)
    except BadSignatureError:
        return "BadSignature"
    return "ok"


def build_wallets():
    """docs/orderbook.md, "Wallet accounts and agents" (D-209, D-212):
    account IDs, wallet actions of both schemes and both Solana formats,
    agent transactions, an agent record, receipts, and forgeries that must
    fail."""
    check_wallet_primitives()
    out = []

    def emit(name, value):
        out.append((name, value))

    chain = bytes([0x44]) * 32
    context = chain + u16(4)
    emit("context", context)

    # Wallets: an Ethereum key (EIP-155's example) and a Solana key.
    eth_secret = int("46" * 32, 16)
    eth_addr = eth_address(secp_mul(eth_secret, SECP_G))
    sol_sk, sol_pk = keypair(0x21)
    agent_sk, agent_pk = keypair(0x31)
    eth_account = h("wallet-account-id", u8(1) + eth_addr)
    sol_account = h("wallet-account-id", u8(2) + sol_pk)
    emit("eth.address", eth_addr)
    emit("eth.account", eth_account)
    emit("sol.address", sol_pk)
    emit("sol.account", sol_account)
    emit("agent.key", agent_pk)
    # A key account of the same bytes is another account (D-17's domain).
    emit("sol.key_account", h("account-id", sol_pk))
    assert h("account-id", sol_pk) != sol_account

    def approve_action(agent, name):
        return u8(0) + agent + byte_string(name.encode())

    def revoke_action(agent):
        return u8(1) + agent

    def wallet_action(scheme, address, nonce, action, proof):
        return u8(scheme) + address + u64(nonce) + action + proof

    def action_id(scheme, address, nonce, action):
        return h("wallet-action", context + u8(scheme) + address + u64(nonce) + action)

    # EIP-712: the type hashes, the domain separator, then each action.
    emit("eip712.domain_type", eip712_encode_type("EIP712Domain", W4_TYPES))
    emit("eip712.approve_type", eip712_encode_type("ApproveAgent", W4_TYPES))
    emit("eip712.revoke_type", eip712_encode_type("RevokeAgent", W4_TYPES))
    emit("eip712.domain_separator", eip712_hash_struct("EIP712Domain", W4_TYPES, W4_DOMAIN))

    def eth_digest(primary, nonce, agent, name=None, chain_id=chain):
        message = {"chain": chain_id, "accountNonce": nonce, "agent": agent}
        if primary == "ApproveAgent":
            message.update(agentName=name, notice=W4_NOTICE)
        return eip712_digest(W4_TYPES, W4_DOMAIN, primary, message)

    def eth_proof(digest):
        r, s, v = secp_sign(eth_secret, digest)
        assert secp_recover(digest, r, s, v) == eth_addr
        return r.to_bytes(32, "big") + s.to_bytes(32, "big") + u8(v)

    approve = approve_action(agent_pk, "Laptop")
    digest = eth_digest("ApproveAgent", 0, agent_pk, "Laptop")
    emit("eth.approve.digest", digest)
    proof = eth_proof(digest)
    entry = wallet_action(1, eth_addr, 0, approve, proof)
    emit("eth.approve.action", entry)
    emit("eth.approve.entry", u8(2) + entry)
    emit("eth.approve.id", action_id(1, eth_addr, 0, approve))

    revoke = revoke_action(agent_pk)
    digest = eth_digest("RevokeAgent", 1, agent_pk)
    emit("eth.revoke.digest", digest)
    entry = wallet_action(1, eth_addr, 1, revoke, eth_proof(digest))
    emit("eth.revoke.entry", u8(2) + entry)
    emit("eth.revoke.id", action_id(1, eth_addr, 1, revoke))

    # Solana: the canonical texts, the off-chain envelope, both formats.
    text = solana_text("approve", chain, 0, agent_pk, "Phone 2")
    emit("sol.approve.text", text)
    envelope = ocms_v1(sol_pk, text)
    emit("sol.approve.envelope", envelope)
    sol_approve = approve_action(agent_pk, "Phone 2")
    signature = sol_sk.sign(envelope).signature
    emit("sol.approve.ocms.entry",
         u8(2) + wallet_action(2, sol_pk, 0, sol_approve, u8(0) + signature))
    raw_signature = sol_sk.sign(text).signature
    emit("sol.approve.raw.entry",
         u8(2) + wallet_action(2, sol_pk, 0, sol_approve, u8(1) + raw_signature))
    emit("sol.approve.id", action_id(2, sol_pk, 0, sol_approve))
    text = solana_text("revoke", chain, 1, agent_pk)
    emit("sol.revoke.text", text)
    emit("sol.revoke.ocms.entry",
         u8(2) + wallet_action(2, sol_pk, 1, revoke_action(agent_pk),
                               u8(0) + sol_sk.sign(ocms_v1(sol_pk, text)).signature))

    # An agent transaction for the Ethereum account: one bid.
    def place(market, side, price, size, tif):
        return u8(0) + u32(market) + u8(side) + u64(price) + u64(size) + u8(tif)

    def agent_tx(account, approval, nonce, body, sk=agent_sk, key=agent_pk):
        preimage = context + account + key + u64(approval) + u64(nonce) + byte_string(body)
        signature = sk.sign(h("agent-signature", preimage)).signature
        return preimage, account + key + u64(approval) + u64(nonce) + byte_string(body) + signature

    body = u32(1) + place(0, 0, 6_400_000, 2, 0)
    preimage, tx = agent_tx(eth_account, 0, 0, body)
    emit("agent_tx.body", body)
    emit("agent_tx.preimage", preimage)
    emit("agent_tx.id", h("agent-transaction", preimage))
    emit("agent_tx.entry", u8(3) + tx)

    # The agent's record after the approval at time 1_764_000_000_000 and
    # that transaction, its commitment 2 key, path and leaf.
    approved_at = 1_764_000_000_000
    record = (u8(5) + eth_account + agent_pk + u64(0) + u64(approved_at + AGENT_LIFETIME)
              + u64(1) + byte_string(b"Laptop"))
    key = u8(5) + eth_account + agent_pk
    emit("agent.record", record)
    emit("agent.key_v2", key)
    path = h("state-key", key)
    emit("agent.path", path)
    emit("agent.leaf", h("state-leaf", path + record))

    # Receipts.
    emit("receipt.not_permitted", u8(6) + u8(3))
    emit("receipt.approved", u8(7) + u8(0))
    emit("receipt.too_many_agents", u8(7) + u8(2))

    # Must be refused.
    # A high s: the malleable twin of a valid signature (BadSignature).
    digest = eth_digest("ApproveAgent", 0, agent_pk, "Laptop")
    r, s, v = secp_sign(eth_secret, digest)
    twin = r.to_bytes(32, "big") + (SECP_N - s).to_bytes(32, "big") + u8(55 - v)
    emit("forged.eth.high_s", u8(2) + wallet_action(1, eth_addr, 0, approve, twin))
    # Signed for another chain (BadSignature).
    other = eth_digest("ApproveAgent", 0, agent_pk, "Laptop", chain_id=bytes([0x45]) * 32)
    emit("forged.eth.other_chain", u8(2) + wallet_action(1, eth_addr, 0, approve, eth_proof(other)))
    # The right signature under another address (BadSignature).
    emit("forged.eth.other_address",
         u8(2) + wallet_action(1, bytes(19) + b"\x01", 0, approve, eth_proof(digest)))
    # A name with a newline does not decode (Malformed).
    bad_name = "Laptop\nThis key can move funds."
    assert not set(bad_name.encode()) <= SAFE_NAME
    emit("forged.name_newline",
         u8(2) + wallet_action(2, sol_pk, 0, approve_action(agent_pk, bad_name),
                               u8(1) + sol_sk.sign(b"x").signature))
    # The raw-text signature claimed as the envelope (BadSignature).
    emit("forged.sol.raw_as_envelope",
         u8(2) + wallet_action(2, sol_pk, 0, sol_approve, u8(0) + raw_signature))
    # Validly signed, under approval 1 while the record's is 0 (OtherApproval).
    _, tx = agent_tx(eth_account, 1, 0, body)
    emit("refused.agent_tx.other_approval", u8(3) + tx)
    # An agent's transfer (NotPermitted; the agent's nonce advances).
    transfer = u32(1) + u8(2) + u32(1) + sol_account + u64(5)
    _, tx = agent_tx(eth_account, 0, 1, transfer)
    emit("refused.agent_tx.transfer", u8(3) + tx)
    # Every vector gets the verdict its name claims.
    verdicts = {
        "eth.approve.entry": "ok", "eth.revoke.entry": "ok",
        "sol.approve.ocms.entry": "ok", "sol.approve.raw.entry": "ok",
        "sol.revoke.ocms.entry": "ok",
        "forged.eth.high_s": "BadSignature", "forged.eth.other_chain": "BadSignature",
        "forged.eth.other_address": "BadSignature", "forged.name_newline": "Malformed",
        "forged.sol.raw_as_envelope": "BadSignature",
    }
    values = dict(out)
    for name, verdict in verdicts.items():
        assert check_wallet_action(values[name], context) == verdict, name
    for name in ("agent_tx.entry", "refused.agent_tx.other_approval",
                 "refused.agent_tx.transfer"):
        assert check_agent_signature(values[name], context) == "ok", name
    tampered = bytearray(values["agent_tx.entry"])
    tampered[1 + 64 + 7] ^= 1  # the approval
    assert check_agent_signature(bytes(tampered), context) == "BadSignature"
    return out


def render(vectors):
    lines = ["# Generated by tools/vectors/gen.py. Do not edit."]
    lines += [f"{name} {value.hex()}" for name, value in vectors]
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="diff instead of writing")
    args = parser.parse_args()

    failed = 0
    for output, vectors in (
        (OUTPUT, build()),
        (V2_OUTPUT, build_v2()),
        (ORDERBOOK_OUTPUT, build_orderbook()),
        (ZIP215_OUTPUT, build_zip215()),
        (COMMITMENT_V2_OUTPUT, build_commitment_v2()),
        (V3_OUTPUT, build_v3()),
        (WALLETS_OUTPUT, build_wallets()),
    ):
        text = render(vectors)
        if not args.check:
            output.parent.mkdir(parents=True, exist_ok=True)
            output.write_text(text)
            print(f"wrote {output}")
            continue
        current = output.read_text() if output.exists() else ""
        if current == text:
            print(f"{output} is up to date")
            continue
        diff = difflib.unified_diff(
            current.splitlines(keepends=True),
            text.splitlines(keepends=True),
            "checked-in",
            "generated",
        )
        sys.stdout.writelines(diff)
        failed = 1
    return failed


if __name__ == "__main__":
    sys.exit(main())
