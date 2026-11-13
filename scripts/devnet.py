#!/usr/bin/env python3
"""Runs a local four-validator devnet and checks it survives a killed node (D-93).

Builds `sagittarius-node`, generates keys and a genesis, starts four validator
processes on localhost, submits transactions over HTTP, kills one validator
with SIGKILL, keeps submitting, restarts it, and checks that:

- every transaction commits with an `applied` receipt, the same on every node;
  on the exchange (the default, D-125) the client is funded at genesis and is
  the faucet, rests asks and mints, and no action is rejected;
- the restarted validator recovers and catches up;
- every node reports the same finalized block at common heights;
- every node holds the same state certificate at a common certified height (D-127);
- the survivors stop cleanly on SIGTERM.

    scripts/devnet.py                 build, run the checks, stop (CI smoke test)
    scripts/devnet.py --keep          leave the devnet running until Ctrl-C
    scripts/devnet.py --binary PATH   use an existing binary
    scripts/devnet.py --dir PATH      keep keys, configs, data, and logs there
    scripts/devnet.py --app key-value the toy key-value application instead
    scripts/devnet.py --protocol-version 2
                                      a version 2 chain (D-154): every committed
                                      transaction also reports its block time

Standard library only.
"""

import argparse
import json
import os
import random
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NODES = 4
TIMEOUT = 90.0


def log(message):
    print(f"[devnet] {message}", flush=True)


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def run(binary, *args):
    out = subprocess.run(
        [str(binary), *map(str, args)], capture_output=True, text=True, check=False
    )
    if out.returncode != 0:
        raise RuntimeError(f"{' '.join(map(str, args))}: {out.stderr.strip()}")
    return json.loads(out.stdout)


def http(api, method, path, body=None, timeout=5.0):
    data = json.dumps(body).encode() if body is not None else None
    request = urllib.request.Request(
        f"http://{api}{path}",
        data=data,
        method=method,
        headers={"Content-Type": "application/json"},
    )
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            text = response.read().decode()
            code = response.status
    except urllib.error.HTTPError as error:
        text = error.read().decode()
        code = error.code
    try:
        return code, json.loads(text)
    except json.JSONDecodeError:
        return code, text


def wait(what, check, timeout=TIMEOUT):
    deadline = time.monotonic() + timeout
    last = None
    while time.monotonic() < deadline:
        try:
            last = check()
            if last:
                return last
        except (OSError, urllib.error.URLError) as error:
            last = error
        time.sleep(0.2)
    raise RuntimeError(f"timed out waiting for {what} (last: {last!r})")


class Node:
    def __init__(self, index, binary, workdir, identity):
        self.index = index
        self.binary = binary
        self.dir = workdir / f"v{index}"
        self.identity = identity
        self.listen = f"127.0.0.1:{free_port()}"
        self.api = f"127.0.0.1:{free_port()}"
        self.process = None
        self.log_path = self.dir / "node.log"

    def write_config(self, genesis, peers):
        lines = [
            'data_dir = "data"',
            f'genesis = "{genesis}"',
            'consensus_key = "keys/consensus.key"',
            'noise_key = "keys/noise.key"',
            f'listen = "{self.listen}"',
            f'api = "{self.api}"',
            'log_level = "info"',
            'log_format = "json"',
            "",
            "[peers]",
        ]
        for peer in peers:
            if peer is not self:
                lines.append(f'"{peer.identity["validator_id"]}" = "{peer.listen}"')
        (self.dir / "node.toml").write_text("\n".join(lines) + "\n")

    def start(self):
        log_file = open(self.log_path, "a")
        self.process = subprocess.Popen(
            [str(self.binary), "run", "--config", str(self.dir / "node.toml")],
            stdout=log_file,
            stderr=subprocess.STDOUT,
        )
        log_file.close()

    def status(self):
        code, body = http(self.api, "GET", "/status")
        return body if code == 200 else None

    def committed(self):
        status = self.status()
        return status["committed"] if status else -1

    def block(self, height):
        code, body = http(self.api, "GET", f"/block/{height}")
        return body["id"] if code == 200 else None

    def tail(self, lines=20):
        if not self.log_path.exists():
            return ""
        return "\n".join(self.log_path.read_text().splitlines()[-lines:])


def build(release):
    args = ["cargo", "build", "--locked", "-p", "sagittarius-node", "--bin", "sagittarius-node"]
    if release:
        args.append("--release")
    log("building sagittarius-node")
    subprocess.run(args, cwd=ROOT, check=True)
    return ROOT / "target" / ("release" if release else "debug") / "sagittarius-node"


FAST = ["--delta-ms", 50, "--base-ms", 200, "--cap-ms", 4000]


def setup(binary, workdir, timing=FAST, app="exchange", fund=(), version=None):
    """Keys, genesis and configs. On the exchange (D-125) the client key is
    funded and is the faucet, and each `fund` entry (`SEED:COUNT`) funds the
    load generator's accounts of that seed. `version` overrides the protocol
    version (D-158)."""
    identities = []
    for i in range(NODES):
        identities.append(run(binary, "keygen", "--out", workdir / f"v{i}" / "keys"))
    client = run(binary, "keygen", "--out", workdir / "client")
    genesis = workdir / "genesis.hex"
    args = ["genesis", "--out", genesis, *timing, "--app", app]
    for identity in identities:
        args += ["--validator", f"{identity['consensus_public_key']}:1"]
    if app == "exchange":
        key = client["consensus_public_key"]
        args += ["--fund-key", key, "--faucet", key]
        for entry in fund:
            args += ["--fund", entry]
    if version is not None:
        args += ["--protocol-version", version]
        if int(version) >= 2:
            # Short epochs, so a long run certifies a boundary claim (D-159).
            args += ["--epoch-length", "1000"]
    chain = run(binary, *args)
    log(f"chain {chain['chain_id'][:16]}… ({chain['application']}, version "
        f"{chain['protocol_version']}) with {NODES} validators in {workdir}")
    nodes = [Node(i, binary, workdir, identities[i]) for i in range(NODES)]
    for node in nodes:
        node.write_config(genesis, nodes)
    return nodes, genesis, client


def submit(binary, genesis, client_dir, nonce, node, app="exchange"):
    if app == "exchange":
        # A resting ask one tick above the last; every fifth also mints.
        action = ["--place", f"0:ask:{6_500_000 + nonce}:1:gtc"]
        if nonce % 5 == 4:
            account = run(binary, "tx", "--genesis", genesis, "--key",
                          client_dir / "consensus.key", "--nonce", nonce)["account"]
            action += ["--mint", f"0:{account}:1000"]
    else:
        action = ["--put", f"key{nonce}=value{nonce}"]
    tx = run(
        binary, "tx", "--genesis", genesis, "--key", client_dir / "consensus.key",
        "--nonce", nonce, *action,
    )
    code, body = http(node.api, "POST", "/tx", {"tx": tx["tx"]})
    if code != 200:
        raise RuntimeError(f"submitting nonce {nonce} to v{node.index}: {body}")
    return tx["id"]


def committed_everywhere(nodes, ids, timed=False):
    """Every node reports the same applied receipt for each transaction; with
    `timed` (version 2, D-138) also the same block time."""
    receipts = {}
    times = {}
    for node in nodes:
        for tx in ids:
            code, body = http(node.api, "GET", f"/tx/{tx}")
            if code != 200 or body.get("status") != "committed":
                return False
            receipt = body["receipt"]
            if receipt["kind"] != "applied" or any(
                a["result"] == "rejected" for a in receipt.get("actions", [])
            ):
                raise RuntimeError(f"v{node.index}: {tx} has receipt {receipt}")
            if receipts.setdefault(tx, receipt["bytes"]) != receipt["bytes"]:
                raise RuntimeError(f"v{node.index}: {tx} has a different receipt")
            if timed and (
                not isinstance(body.get("time"), int)
                or times.setdefault(tx, body["time"]) != body["time"]
            ):
                raise RuntimeError(f"v{node.index}: {tx} has block time {body.get('time')}")
    return True


def commit_height(node, tx):
    code, body = http(node.api, "GET", f"/tx/{tx}")
    if code != 200 or body.get("status") != "committed":
        raise RuntimeError(f"v{node.index}: {tx} is not committed: {body}")
    return body["height"]


def same_blocks(nodes):
    common = min(node.committed() for node in nodes)
    for height in sorted({1, max(1, common // 2), common}):
        ids = {node.block(height) for node in nodes}
        if len(ids) != 1 or None in ids:
            raise RuntimeError(f"nodes disagree at height {height}: {ids}")
    return common


def same_certificates(nodes):
    """D-127: one claim per certified height, on every node."""
    height = min(n.status()["certified"] for n in nodes)
    if height == 0:
        raise RuntimeError("no state certificate formed")
    claims = set()
    for node in nodes:
        code, body = http(node.api, "GET", f"/certificate/{height}")
        if code != 200:
            raise RuntimeError(f"v{node.index} has no certificate at {height}: {body}")
        claims.add((body["block_id"], body["state_root"], body["commitment"]))
    if len(claims) != 1:
        raise RuntimeError(f"certificates disagree at {height}: {claims}")
    return height


def boundary_certificates(nodes, boundary=1000):
    """D-159: on version 2 the claim at a boundary height names the next set's
    hash, the same on every node. False if not every node certified it yet."""
    if min(n.status()["certified"] for n in nodes) < boundary:
        return False
    hashes = set()
    for node in nodes:
        code, body = http(node.api, "GET", f"/certificate/{boundary}")
        if code != 200 or not body.get("next_set_hash"):
            raise RuntimeError(f"v{node.index}: boundary certificate {code} {body}")
        hashes.add(body["next_set_hash"])
    if len(hashes) != 1:
        raise RuntimeError(f"boundary certificates disagree: {hashes}")
    return True


def scenario(binary, workdir, keep, app, version=None):
    nodes, genesis, client = setup(binary, workdir, app=app, version=version)
    timed = version is not None and int(version) >= 2
    client_dir = Path(client["dir"])
    for node in nodes:
        node.start()
    try:
        wait("all four validators to finalize blocks", lambda: all(n.committed() >= 3 for n in nodes))
        log("all validators are finalizing")

        ids = [submit(binary, genesis, client_dir, n, random.choice(nodes), app)
               for n in range(20)]
        wait("20 transactions to commit everywhere",
             lambda: committed_everywhere(nodes, ids, timed))
        log("20 transactions committed with applied receipts on every node")

        victim = nodes[2]
        victim.process.send_signal(signal.SIGKILL)
        victim.process.wait()
        survivors = [n for n in nodes if n is not victim]
        at_kill = max(n.committed() for n in survivors)
        log(f"killed v2 with SIGKILL at height {at_kill}")

        more = [submit(binary, genesis, client_dir, n, nodes[0], app) for n in range(20, 30)]
        wait("progress without v2", lambda: all(n.committed() >= at_kill + 5 for n in survivors))
        wait("10 more transactions on the survivors",
             lambda: committed_everywhere(survivors, more, timed))
        log("the other three kept finalizing")

        victim.start()
        status = wait("v2 to restart", victim.status)
        # D-100: restart resumes from the newest executor checkpoint, if any,
        # and replays the finalized blocks above it.
        recovered = status["checkpoint"] + status["replayed"]
        if recovered < at_kill - 5:
            raise RuntimeError(f"v2 recovered only {recovered} blocks: {status}")
        log(
            f"v2 restarted from checkpoint {status['checkpoint']} and replayed "
            f"{status['replayed']} finalized blocks from its store"
        )
        target = max(n.committed() for n in survivors)
        wait("v2 to catch up", lambda: victim.committed() >= target)
        # D-145: after a checkpoint restore, `/tx` knows only the blocks
        # replayed or executed since, like the trade history (D-133). A
        # validator starting late can let the chain pass a checkpoint
        # between these transactions and the kill; the survivors still
        # report every one of them (checked above).
        heights = {tx: commit_height(nodes[0], tx) for tx in ids + more}
        known = [tx for tx in ids + more if heights[tx] > status["checkpoint"]]
        wait("v2 to report every transaction above its checkpoint",
             lambda: committed_everywhere([victim], known, timed))
        if len(known) < len(ids + more):
            log(f"{len(ids + more) - len(known)} transactions lie at or below v2's checkpoint")
        common = same_blocks(nodes)
        log(f"v2 caught up; all four agree up to height {common}")
        certified = same_certificates(nodes)
        log(f"all four hold the same state certificate at height {certified}")
        if timed and boundary_certificates(nodes):
            log("all four certified the epoch boundary at 1000 with the next set's hash")

        code, metrics = http(victim.api, "GET", "/metrics")
        if code != 200 or "sagittarius_finalized_height" not in metrics:
            raise RuntimeError("no metrics")
        starts = [
            line for line in victim.log_path.read_text().splitlines()
            if json.loads(line).get("fields", {}).get("message") == "recovered and started"
        ]
        if len(starts) != 2:
            raise RuntimeError(f"v2 logged {len(starts)} starts")

        if keep:
            log("devnet running; endpoints:")
            for node in nodes:
                log(f"  v{node.index}: http://{node.api}/status  (logs: {node.log_path})")
            log("press Ctrl-C to stop")
            try:
                while True:
                    time.sleep(1)
            except KeyboardInterrupt:
                pass
    except Exception:
        for node in nodes:
            print(f"--- v{node.index} log tail ---\n{node.tail()}", file=sys.stderr)
        raise
    finally:
        for node in nodes:
            if node.process and node.process.poll() is None:
                node.process.send_signal(signal.SIGTERM)
    codes = [node.process.wait(timeout=20) for node in nodes]
    if any(code != 0 for code in codes):
        raise RuntimeError(f"unclean exit codes {codes}")
    log("all four validators stopped cleanly")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--binary", type=Path, help="use this binary instead of building")
    parser.add_argument("--release", action="store_true", help="build in release mode")
    parser.add_argument("--dir", type=Path, help="working directory (kept)")
    parser.add_argument("--keep", action="store_true", help="keep running until Ctrl-C")
    parser.add_argument("--app", choices=["exchange", "key-value"], default="exchange",
                        help="the application genesis names (D-123)")
    parser.add_argument("--protocol-version", choices=["0", "1", "2"],
                        help="the genesis protocol version (default: 1 on the exchange)")
    args = parser.parse_args()

    binary = args.binary or build(args.release)
    workdir = args.dir or Path(tempfile.mkdtemp(prefix="sagittarius-devnet-"))
    workdir.mkdir(parents=True, exist_ok=True)
    try:
        scenario(binary.resolve(), workdir.resolve(), args.keep, args.app,
                 args.protocol_version)
    except Exception as error:  # noqa: BLE001 - report and fail
        log(f"FAILED: {error}")
        return 1
    finally:
        if not args.dir:
            shutil.rmtree(workdir, ignore_errors=True)
    log("ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
