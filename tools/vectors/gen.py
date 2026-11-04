#!/usr/bin/env python3
"""Golden vectors for Sagittarius protocol version 0.

An independent implementation of the encodings in docs/protocol.md, written
from the spec rather than from the Rust code. It writes
crates/testkit/tests/vectors/v0.txt as `name hex` lines; the Rust test
crates/testkit/tests/vectors.rs recomputes every entry.

    python3 tools/vectors/gen.py          # regenerate the file
    python3 tools/vectors/gen.py --check  # fail if the file differs
"""

import argparse
import difflib
import struct
import sys
from pathlib import Path

import blake3
from nacl.signing import SigningKey

OUTPUT = Path(__file__).resolve().parents[2] / "crates/testkit/tests/vectors/v0.txt"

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
    return out


def render(vectors):
    lines = ["# Generated by tools/vectors/gen.py. Do not edit."]
    lines += [f"{name} {value.hex()}" for name, value in vectors]
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="diff instead of writing")
    args = parser.parse_args()

    text = render(build())
    if not args.check:
        OUTPUT.parent.mkdir(parents=True, exist_ok=True)
        OUTPUT.write_text(text)
        print(f"wrote {OUTPUT}")
        return 0

    current = OUTPUT.read_text() if OUTPUT.exists() else ""
    if current == text:
        print(f"{OUTPUT} is up to date")
        return 0
    diff = difflib.unified_diff(
        current.splitlines(keepends=True),
        text.splitlines(keepends=True),
        "checked-in",
        "generated",
    )
    sys.stdout.writelines(diff)
    return 1


if __name__ == "__main__":
    sys.exit(main())
