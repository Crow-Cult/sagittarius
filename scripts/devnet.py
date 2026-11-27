#!/usr/bin/env python3
"""Runs a local four-validator devnet and checks it survives a killed node (D-93)
and, on version 2, a change of membership (E6.5).

Builds `sagittarius-node`, generates keys and a genesis, starts four validator
processes on localhost, submits transactions over HTTP, kills one validator
with SIGKILL, keeps submitting, restarts it, and checks that:

- every transaction commits with an `applied` receipt, the same on every node;
  on the exchange (the default, D-125) the client is funded at genesis and is
  the faucet, rests asks and mints, and no action is rejected;
- the restarted validator recovers and catches up;
- every node reports the same finalized block at common heights;
- every node holds the same state certificate at a common certified height (D-127);
- on the exchange, every node reports the same commitment version 2 tree root
  once the transactions are in, the SIGKILLed one included (D-202, D-204);
- from version 3, every node also holds the same commitment 2 certificate at a
  common height, for the same block as commitment 1's, and at the epoch
  boundary both name the same next set (D-203);
- with `--light-client` (versions 3 and 4, D-198), the SDK's light client checks
  every node as the browser would: from the genesis file alone it follows
  the epoch links across the change of membership, then verifies the
  client's proven nonce and each of its resting orders against a commitment
  2 certificate (`web/sdk/scripts/light-check.ts`, needs `bun` and
  `web/node_modules`); on version 4 the SDK's wallet flow runs on every node
  too (`web/sdk/scripts/wallet-check.ts`, D-214);
- on version 5 (D-220, D-222), each validator is bonded at genesis by its own
  key's account; before the set change the fifth key registers that account as
  its operator (`register`, `POST /entry`) and bonds the minimum (`tx --bond`),
  or the boundary would drop it; after the change v3's operator unbonds its
  whole bond (`tx --unbond`), and every node pays it back once v3 has left the
  set and the unbonding period has passed since the end of its last epoch
  (`GET /validator/{id}`);
- the survivors stop cleanly on SIGTERM.

The protocol version is the node's default unless asked for: 4 on the
exchange (D-216), 2 on the key-value application (D-174). From version 2
the chain has 1,000 blocks per epoch, and a
fifth process with a key outside the genesis set starts as a follower (D-153).
While the client trades, `set-change propose`, `sign` (by all four) and
`submit` move the fifth key into the next epoch's set and v3 out of it
(D-173). After the boundary every node reports the new set, the fifth
process proposes and v3 follows without signing, and transactions keep
committing on all five.

    scripts/devnet.py                 build, run the checks, stop (CI smoke test)
    scripts/devnet.py --keep          leave the devnet running until Ctrl-C
    scripts/devnet.py --serve FILE    no checks: start four validators on the
                                      exchange, write their endpoints to FILE
                                      (JSON) once they finalize, and run until
                                      SIGTERM; the web end-to-end tests (W1.6)
    scripts/devnet.py --binary PATH   use an existing binary
    scripts/devnet.py --dir PATH      keep keys, configs, data, and logs there
    scripts/devnet.py --app key-value the toy key-value application instead
    scripts/devnet.py --protocol-version 2
                                      a version 2 exchange (D-154), commitment 1
                                      alone; 3 has no wallet accounts; version 4
                                      is the default (D-216)
    scripts/devnet.py --light-client  also check every node of a version 3, 4 or
                                      5 exchange with the SDK's light client
                                      (E8.5, D-198), and from 4 its wallet flow
    scripts/devnet.py --protocol-version 5
                                      a version 5 exchange (D-220): bonds,
                                      registration, unbonding and release
    scripts/devnet.py --equivocate    version 5 with a faulty validator (E9.5,
                                      D-223): v3 runs a build with the `faults`
                                      feature and `--fault double-vote=VIEW`;
                                      the honest nodes catch it, every node
                                      slashes it the same, it leaves the set
                                      at the boundary, and the other three go on
    scripts/devnet.py --faulty-binary PATH
                                      with --equivocate: that build instead of
                                      building one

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
# Version 5 (D-222): the bond asset, the genesis CLI's default bond and
# minimum, and windows short enough for a run.
STAKE = 2
GENESIS_BOND = 10_000
MIN_BOND = 1_000
EVIDENCE_WINDOW_MS = 10_000
UNBONDING_MS = 15_000


def log(message):
    print(f"[devnet] {message}", flush=True)


# Ports this process gave out: a probe frees its port at once, so two calls
# must not pick the same one before the nodes bind them.
HANDED_OUT = set()


def ephemeral_low():
    """The lowest port the kernel gives outgoing connections (Linux; macOS
    starts higher)."""
    try:
        return int(Path("/proc/sys/net/ipv4/ip_local_port_range").read_text().split()[0])
    except (OSError, ValueError, IndexError):
        return 32768


def free_port():
    """A free port below the ephemeral range. A node killed and started
    again binds its ports anew; a port the kernel can also hand to outgoing
    connections may meanwhile be some connection's source port, and the
    restarted node then fails to bind it and exits (seen in the end-to-end
    suite's restart test, E8.7)."""
    high = min(ephemeral_low(), 49152) - 1
    for _ in range(200):
        port = random.randint(20000, high)
        if port in HANDED_OUT:
            continue
        with socket.socket() as s:
            try:
                s.bind(("127.0.0.1", port))
            except OSError:
                continue
            HANDED_OUT.add(port)
            return port
    raise RuntimeError("no free port below the ephemeral range")


def run(binary, *args):
    out = subprocess.run(
        [str(binary), *map(str, args)], capture_output=True, text=True, check=False
    )
    if out.returncode != 0:
        raise RuntimeError(f"{' '.join(map(str, args))}: {out.stderr.strip()}")
    return json.loads(out.stdout) if out.stdout.strip() else None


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
        # D-223: flags after `run --config`, for the faulty validator only.
        self.extra = []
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
            [str(self.binary), "run", "--config", str(self.dir / "node.toml"), *self.extra],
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
    # Where cargo put it: CARGO_TARGET_DIR when set (relative to the
    # repository, where cargo ran), else ./target.
    target = ROOT / os.environ.get("CARGO_TARGET_DIR", "target")
    return target / ("release" if release else "debug") / "sagittarius-node"


def build_faulty(release):
    """D-223: the node with the `faults` feature, copied aside as
    `sagittarius-node-faults`; then the ordinary binary is built again in its
    place (only the node crate relinks), so nothing else runs the faulty one."""
    args = ["cargo", "build", "--locked", "-p", "sagittarius-node", "--bin", "sagittarius-node"]
    if release:
        args.append("--release")
    log("building sagittarius-node with the faults feature (D-223)")
    subprocess.run([*args, "--features", "faults"], cwd=ROOT, check=True)
    target = ROOT / os.environ.get("CARGO_TARGET_DIR", "target")
    built = target / ("release" if release else "debug") / "sagittarius-node"
    faulty = built.with_name("sagittarius-node-faults")
    shutil.copy2(built, faulty)
    subprocess.run(args, cwd=ROOT, check=True)
    return faulty


FAST = ["--delta-ms", 50, "--base-ms", 200, "--cap-ms", 4000]


EPOCH_LENGTH = 1000


def default_version(app):
    """The node's default protocol version for `app` (D-174, D-216)."""
    return "4" if app == "exchange" else "2"


def setup(binary, workdir, timing=FAST, app="exchange", fund=(), version=None, extra=0):
    """Keys, genesis and configs. On the exchange (D-125) the client key is
    funded and is the faucet, and each `fund` entry (`SEED:COUNT`) funds the
    load generator's accounts of that seed. `version` is the protocol version
    (the node's default for `app` unless given),
    2 by default (D-174), with 1,000 blocks per epoch so runs cross
    boundaries. `extra` more nodes get keys outside the genesis set and
    configs that dial the validators: they follow (D-153)."""
    version = version or default_version(app)
    identities = []
    for i in range(NODES + extra):
        identities.append(run(binary, "keygen", "--out", workdir / f"v{i}" / "keys"))
    client = run(binary, "keygen", "--out", workdir / "client")
    genesis = workdir / "genesis.hex"
    args = ["genesis", "--out", genesis, *timing, "--app", app]
    for identity in identities[:NODES]:
        args += ["--validator", f"{identity['consensus_public_key']}:1"]
    if app == "exchange":
        key = client["consensus_public_key"]
        args += ["--fund-key", key, "--faucet", key]
        for entry in fund:
            args += ["--fund", entry]
    args += ["--protocol-version", version]
    if int(version) >= 2:
        # Short epochs, so runs cross boundaries (D-174).
        args += ["--epoch-length", EPOCH_LENGTH]
    if int(version) >= 5:
        # D-222: every key's own account is funded (STAKE too) and operates
        # it; windows short enough to see funds return.
        for identity in identities:
            args += ["--fund-key", identity["consensus_public_key"]]
        args += ["--evidence-window-ms", str(EVIDENCE_WINDOW_MS),
                 "--unbonding-ms", str(UNBONDING_MS)]
    chain = run(binary, *args)
    log(f"chain {chain['chain_id'][:16]}… ({chain['application']}, version "
        f"{chain['protocol_version']}) with {NODES} validators in {workdir}")
    nodes = [Node(i, binary, workdir, identities[i]) for i in range(NODES + extra)]
    for node in nodes:
        node.write_config(genesis, nodes[:NODES])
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
    """The same block at height 1, half the common height and the common
    height on every node that holds it: a node restored from a certified
    checkpoint (D-130) holds blocks only above the height it synced from,
    and every node holds the common height."""
    bases = {node.index: node.status()["synced_from"] for node in nodes}
    common = min(node.committed() for node in nodes)
    for height in sorted({1, max(1, common // 2), common}):
        asked = [node for node in nodes if bases[node.index] < height]
        if height == common and len(asked) != len(nodes):
            raise RuntimeError(f"a node synced from above the common height {common}: {bases}")
        ids = {node.block(height) for node in asked}
        if len(ids) != 1 or None in ids:
            raise RuntimeError(f"nodes disagree at height {height}: {ids}")
    return common


def same_tree(nodes):
    """D-204: the same tree root on every node; it changes only with state,
    so nodes at different heights agree once no transaction is in flight."""
    roots = {(n.status() or {}).get("tree_root") for n in nodes}
    return len(roots) == 1 and None not in roots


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


def tree_certificates(nodes):
    """D-203: on version 3, one commitment 2 claim per certified height on
    every node, for the block commitment 1's certificate names there."""
    height = min(n.status()["tree_certified"] for n in nodes)
    if height == 0:
        raise RuntimeError("no commitment 2 certificate formed")
    claims = set()
    for node in nodes:
        code, tree = http(node.api, "GET", f"/certificate/{height}?commitment=2")
        if code != 200 or tree["commitment"] != 2:
            raise RuntimeError(f"v{node.index} has no tree certificate at {height}: {tree}")
        code, lthash = http(node.api, "GET", f"/certificate/{height}")
        if code == 200 and lthash["block_id"] != tree["block_id"]:
            raise RuntimeError(f"v{node.index}: the two certificates at {height} differ in block")
        claims.add((tree["block_id"], tree["state_root"], tree["next_set_hash"]))
    if len(claims) != 1:
        raise RuntimeError(f"tree certificates disagree at {height}: {claims}")
    return height


def boundary_certificates(nodes, boundary=1000, tree=False):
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
        if tree:
            code, body = http(node.api, "GET", f"/certificate/{boundary}?commitment=2")
            if code != 200:
                raise RuntimeError(f"v{node.index}: boundary tree certificate {code} {body}")
            hashes.add(body["next_set_hash"])
    if len(hashes) != 1:
        raise RuntimeError(f"boundary certificates disagree: {hashes}")
    return True


def account_of(binary, genesis, key):
    """The account of the key in `key`'s file (`tx` reports it)."""
    return run(binary, "tx", "--genesis", genesis, "--key", key, "--nonce", 0)["account"]


def validator_stake(node, validator_id):
    code, body = http(node.api, "GET", f"/validator/{validator_id}")
    return body if code == 200 else None


def stake_balance(node, account):
    code, body = http(node.api, "GET", f"/account/{account}")
    if code != 200:
        return None
    return next((b["available"] for b in body["balances"] if b["asset"] == STAKE), 0)


def wait_committed(nodes, tx_id, kind):
    """`tx_id` committed on every node; its receipt (the first node's)."""
    def check():
        receipts = []
        for node in nodes:
            code, body = http(node.api, "GET", f"/tx/{tx_id}")
            if code != 200 or body.get("status") != "committed":
                return None
            receipts.append(body["receipt"])
        return receipts[0]
    return wait(f"the {kind} to commit everywhere", check)


def register_and_bond(binary, genesis, nodes, joiner):
    """D-222: the joiner names its own account as operator and bonds the
    minimum, through two different nodes."""
    key = joiner.dir / "keys" / "consensus.key"
    validator = joiner.identity["validator_id"]
    operator = account_of(binary, genesis, key)
    r = run(binary, "register", "--genesis", genesis, "--key", key, "--operator", operator)
    code, body = http(nodes[1].api, "POST", "/entry", {"entry": r["entry"]})
    if code != 200:
        raise RuntimeError(f"registration refused: {body}")
    receipt = wait_committed(nodes, r["id"], "registration")
    if receipt.get("outcome") != "registered":
        raise RuntimeError(f"registration receipt {receipt}")
    tx = run(binary, "tx", "--genesis", genesis, "--key", key, "--nonce", 0,
             "--bond", f"{validator}:{MIN_BOND}")
    code, body = http(nodes[2].api, "POST", "/tx", {"tx": tx["tx"]})
    if code != 200:
        raise RuntimeError(f"bond refused: {body}")
    receipt = wait_committed(nodes, tx["id"], "bond")
    if receipt["actions"][0].get("result") != "done":
        raise RuntimeError(f"bond receipt {receipt}")
    stake = validator_stake(nodes[0], validator)
    if stake["operator"] != operator or stake["bonded"] != MIN_BOND:
        raise RuntimeError(f"the joiner's stake {stake}")


def unbond_and_release(binary, genesis, nodes, leaver):
    """D-220: the leaver's operator unbonds everything; every node pays it
    back the unbonding period after the end of its last epoch."""
    key = leaver.dir / "keys" / "consensus.key"
    validator = leaver.identity["validator_id"]
    operator = account_of(binary, genesis, key)
    before = stake_balance(nodes[0], operator)
    tx = run(binary, "tx", "--genesis", genesis, "--key", key, "--nonce", 0,
             "--unbond", f"{validator}:{GENESIS_BOND}")
    code, body = http(nodes[0].api, "POST", "/tx", {"tx": tx["tx"]})
    if code != 200:
        raise RuntimeError(f"unbond refused: {body}")
    receipt = wait_committed(nodes, tx["id"], "unbond")
    if receipt["actions"][0].get("result") != "done":
        raise RuntimeError(f"unbond receipt {receipt}")

    def released():
        for node in nodes:
            stake = validator_stake(node, validator)
            if stake is None or stake["unbonding"] or stake["member"] or stake["pending"]:
                return None
            if stake_balance(node, operator) != before + GENESIS_BOND:
                return None
        return stake
    stake = wait("the leaver's funds to return on every node", released,
                 timeout=TIMEOUT + UNBONDING_MS / 1000)
    if stake["time"] < stake["served_until"] + UNBONDING_MS:
        raise RuntimeError(f"released too early: {stake}")
    return stake


def validators(node):
    code, body = http(node.api, "GET", "/validators")
    return body if code == 200 else None


def change_membership(binary, workdir, genesis, nodes, joiner, leaver):
    """D-173: propose the next set (every validator but `leaver`, and
    `joiner`), have all four sign it, and submit it to two nodes. Returns
    the epoch it takes effect in."""
    keep = [n for n in nodes if n is not leaver] + [joiner]
    change = workdir / "change.json"
    args = ["set-change", "propose", "--genesis", genesis, "--api", nodes[0].api,
            "--out", change]
    for node in keep:
        args += ["--validator", f"{node.identity['consensus_public_key']}:1"]
    run(binary, *args)
    signatures = []
    for node in nodes:
        path = workdir / f"signature-v{node.index}.json"
        run(binary, "set-change", "sign", "--genesis", genesis, "--change", change,
            "--key", node.dir / "keys" / "consensus.key", "--out", path)
        signatures.append(path)
    args = ["set-change", "submit", "--genesis", genesis, "--change", change,
            "--api", f"{nodes[0].api},{nodes[1].api}"]
    for path in signatures:
        args += ["--signature", path]
    answer = run(binary, *args)
    statuses = [r.get("answer", {}).get("status") for r in answer["results"]]
    if statuses[0] != "accepted" or statuses[1] not in ("accepted", "known"):
        raise RuntimeError(f"set change answers: {answer['results']}")
    return answer["results"][0]["answer"]["next_epoch"]


def check_membership(nodes, joiner, leaver, epoch):
    """Every node runs `epoch` with `joiner` in and `leaver` out; the joiner
    proposes and the leaver follows."""
    ids = None
    for node in nodes:
        body = validators(node)
        if body["epoch"] < epoch:
            return False
        got = [v["id"] for v in body["validators"]]
        if ids is not None and got != ids:
            raise RuntimeError(f"v{node.index} reports another set: {got}")
        ids = got
    if joiner.identity["validator_id"] not in ids or leaver.identity["validator_id"] in ids:
        raise RuntimeError(f"epoch {epoch} set {ids}")
    if joiner.status()["follower"] or not leaver.status()["follower"]:
        return False
    return joiner.status()["proposals_sent"] > 0


def light_check(genesis, client_dir, binary, nonce, epoch, nodes, staked=None):
    """D-198: the SDK's light client, from the genesis file alone, follows
    the links to `epoch` or later and verifies the client's account (its
    nonce proven to be `nonce`) and its resting orders on every node."""
    account = run(binary, "tx", "--genesis", genesis, "--key",
                  client_dir / "consensus.key", "--nonce", 0)["account"]
    bun = shutil.which("bun")
    if bun is None:
        raise RuntimeError("--light-client needs bun on PATH")
    args = [bun, "scripts/light-check.ts", "--genesis", str(genesis), "--account", account,
            "--nonce", str(nonce), "--min-epoch", str(epoch)]
    if staked:
        # D-222: version 5, a validator's stake proven too: `ID:BONDED`.
        args += ["--validator", staked]
    args += [f"http://{node.api}" for node in nodes]
    names = {f"http://{node.api}": f"v{node.index}" for node in nodes}
    result = subprocess.run(args, cwd=ROOT / "web" / "sdk", capture_output=True, text=True,
                            timeout=TIMEOUT * len(nodes))
    reports = [json.loads(line) for line in result.stdout.splitlines() if line.startswith("{")]
    errors = [{**r, "node": names.get(r["api"])} for r in reports if "error" in r]
    if result.returncode != 0 or errors or len(reports) != len(nodes):
        raise RuntimeError(f"the light client refused: {errors or result.stdout + result.stderr}")
    for report in reports:
        report["api"] = names.get(report["api"], report["api"])
    return reports


def wallet_check(genesis, client_dir, nodes):
    """W4.6 (D-214): the SDK's wallet flow on every node of a version 4
    chain: two stand-in wallets funded by the faucet approve agents, the
    agents trade, the light client verifies the records, accounts and
    orders on each node, and a revoked agent is proven absent and refused."""
    bun = shutil.which("bun")
    if bun is None:
        raise RuntimeError("--light-client needs bun on PATH")
    args = [bun, "scripts/wallet-check.ts", "--genesis", str(genesis), "--faucet-key",
            str(client_dir / "consensus.key")]
    args += [f"http://{node.api}" for node in nodes]
    result = subprocess.run(args, cwd=ROOT / "web" / "sdk", capture_output=True, text=True,
                            timeout=TIMEOUT * (len(nodes) + 4), check=False)
    steps = [json.loads(line) for line in result.stdout.splitlines() if line.startswith("{")]
    errors = [s for s in steps if "error" in s]
    if result.returncode != 0 or errors:
        raise RuntimeError(f"the wallet check failed: {errors or result.stdout + result.stderr}")
    return steps


def scenario(binary, workdir, keep, app, version=None, light_client=False):
    version = version or default_version(app)
    membership = int(version) >= 2
    nodes, genesis, client = setup(binary, workdir, app=app, version=version,
                                   extra=1 if membership else 0)
    timed = int(version) >= 2
    certifies_tree = int(version) >= 3
    client_dir = Path(client["dir"])
    everyone = nodes
    joiner = nodes[NODES] if membership else None
    nodes = nodes[:NODES]
    for node in nodes:
        node.start()
    try:
        wait("all four validators to finalize blocks", lambda: all(n.committed() >= 3 for n in nodes))
        log("all validators are finalizing")

        ids = [submit(binary, genesis, client_dir, n, random.choice(nodes), app)
               for n in range(20)]
        if membership:
            # E6.5: a fifth process follows, and a set change moves it in
            # and v3 out at the next boundary, while the client trades.
            joiner.start()
            wait("the fifth process to follow", lambda: (joiner.status() or {}).get("follower"))
            leaver = nodes[3]
            if int(version) >= 5:
                register_and_bond(binary, genesis, nodes, joiner)
                log(f"v{joiner.index} registered its operator and bonded {MIN_BOND} STAKE")
            epoch = change_membership(binary, workdir, genesis, nodes, joiner, leaver)
            log(f"submitted a set change for epoch {epoch}: v{joiner.index} in, v3 out")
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
        if app == "exchange":
            wait("the same tree root on all four", lambda: same_tree(nodes))
            log(f"all four report tree root {nodes[0].status()['tree_root'][:16]}…")
        if certifies_tree:
            tree_at = tree_certificates(nodes)
            log(f"all four hold the same tree certificate at height {tree_at}")
        if timed and boundary_certificates(nodes, tree=certifies_tree):
            log("all four certified the epoch boundary at 1000 with the next set's hash")

        if membership:
            wait(f"epoch {epoch} with v{joiner.index} proposing and v3 following",
                 lambda: check_membership(everyone, joiner, leaver, epoch))
            log(f"epoch {epoch} runs with v{joiner.index} in and v3 following")
            if int(version) >= 5:
                stake = unbond_and_release(binary, genesis, everyone, leaver)
                log(f"v3's operator unbonded {GENESIS_BOND} STAKE and every node paid it back "
                    f"{(stake['time'] - stake['served_until']) / 1000:.1f} s after its last "
                    f"epoch ended (unbonding {UNBONDING_MS / 1000:.0f} s)")
            # The boundary has passed, so its certificates exist by now.
            wait("the boundary certificates at 1000 on all four",
                 lambda: boundary_certificates(nodes, tree=certifies_tree))
            log("all four certified the epoch boundary at 1000 with the next set's hash"
                + (", under both commitments" if certifies_tree else ""))
            later = [submit(binary, genesis, client_dir, n, everyone[n % len(everyone)], app)
                     for n in range(30, 40)]
            wait("10 transactions after the change on all five",
                 lambda: committed_everywhere(everyone, later, timed))
            common = same_blocks(everyone)
            log(f"10 more transactions committed; all five agree up to height {common}")
            if light_client:
                staked = (f"{joiner.identity['validator_id']}:{MIN_BOND}"
                          if int(version) >= 5 else None)
                reports = light_check(genesis, client_dir, binary, 40, epoch, everyone, staked)
                for r in reports:
                    log(f"  light client on {r['api']}: epoch {r['epoch']} (set changed: "
                        f"{r['set_changed']}), nonce {r['nonce']} and {r['orders_proven']} "
                        f"orders proven at {r['proof_height']} (epoch {r['proof_epoch']}); "
                        f"{r['unavailable']} answers of 503 first")
                log(f"the light client followed the links to epoch {epoch} and verified "
                    f"proofs on all {len(reports)} nodes")
                if staked:
                    log(f"the light client verified v{joiner.index}'s registration and bond of "
                        f"{MIN_BOND} on all {len(reports)} nodes (D-222)")
                if int(version) >= 4:
                    steps = wallet_check(genesis, client_dir, everyone)
                    verified = sum(1 for s in steps if s.get("step") == "verified")
                    log(f"wallets: an Ethereum and a Solana wallet approved agents that traded; "
                        f"every node refused their transactions replayed; the light client "
                        f"verified agents, accounts and orders on {verified // 2} nodes, before "
                        f"and after a revocation, and every node refused the revoked agent")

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
        for node in everyone:
            print(f"--- v{node.index} log tail ---\n{node.tail()}", file=sys.stderr)
        raise
    finally:
        for node in everyone:
            if node.process and node.process.poll() is None:
                node.process.send_signal(signal.SIGTERM)
    codes = [node.process.wait(timeout=20) for node in everyone if node.process]
    if any(code != 0 for code in codes):
        raise RuntimeError(f"unclean exit codes {codes}")
    log(f"all {len(codes)} nodes stopped cleanly")


# D-223: the faulty validator double-votes at the first view from this one,
# early in epoch 0.
FAULT_VIEW = 30


def equivocation(binary, faulty, workdir):
    """E9.5 (D-223): v3 double-votes once, and the honest nodes catch it,
    every node slashes it the same at the correlated rate and freezes it, it
    leaves the set at the next boundary, and the other three go on."""
    nodes, genesis, client = setup(binary, workdir, version="5")
    client_dir = Path(client["dir"])
    rogue = nodes[3]
    honest = nodes[:3]
    rogue.binary = faulty
    rogue.extra = ["--fault", f"double-vote={FAULT_VIEW}"]
    rogue_id = rogue.identity["validator_id"]
    for node in nodes:
        node.start()
    try:
        wait("all four validators to finalize blocks", lambda: all(n.committed() >= 3 for n in nodes))
        log(f"all validators are finalizing; v3 runs the faulty build, set to double-vote "
            f"at view {FAULT_VIEW}")

        def caught():
            records = []
            for node in nodes:
                stake = validator_stake(node, rogue_id)
                if not stake or not stake["caught"]:
                    return None
                records.append(stake)
            return records
        records = wait("every node to catch and slash v3", caught)
        record = records[0]["caught"]
        for node, stake in zip(nodes, records):
            if stake["caught"] != record or stake["bonded"] != records[0]["bonded"]:
                raise RuntimeError(f"v{node.index} disagrees: {stake} vs {records[0]}")
        if record["slashed"] <= 0 or records[0]["bonded"] + record["slashed"] != GENESIS_BOND:
            raise RuntimeError(f"slashed {record['slashed']} of {GENESIS_BOND}, "
                               f"bonded {records[0]['bonded']}")
        statuses = [n.status() for n in honest]
        detected = sum(s["evidence"]["detected"] for s in statuses)
        if detected < 1 or any(s["evidence"]["admitted"] < 1 for s in statuses):
            raise RuntimeError(f"evidence counts {statuses}")
        injected = [line for line in rogue.log_path.read_text().splitlines()
                    if "FAULT INJECTED" in line]
        if len(injected) != 1:
            raise RuntimeError(f"v3 logged {len(injected)} injected faults")
        log(f"v3 double-voted once; {detected} honest node(s) caught it, all three admitted the "
            f"evidence, and every node slashed {record['slashed']} of its {GENESIS_BOND} STAKE "
            f"(rate {record['rate_ppb'] / 1e7:.0f}%) in epoch {record['epoch']}")

        ids = [submit(binary, genesis, client_dir, n, honest[n % 3]) for n in range(10)]
        wait("10 transactions to commit everywhere",
             lambda: committed_everywhere(nodes, ids, True))

        def removed():
            sets = []
            for node in nodes:
                body = validators(node)
                if body is None or body["epoch"] <= record["epoch"]:
                    return None
                sets.append((body["epoch"], [v["id"] for v in body["validators"]]))
            if any(s != sets[0] for s in sets):
                raise RuntimeError(f"the nodes report different sets: {sets}")
            return sets[0]
        epoch, members = wait("the next epoch on every node", removed, timeout=3 * TIMEOUT)
        expected = [n.identity["validator_id"] for n in honest]
        if sorted(members) != sorted(expected):
            raise RuntimeError(f"epoch {epoch} set {members}, expected v0 to v2 alone")
        wait("v3 to follow", lambda: (rogue.status() or {}).get("follower"))
        stake = validator_stake(nodes[0], rogue_id)
        if stake["member"] or stake["pending"]:
            raise RuntimeError(f"v3 still in a set: {stake}")
        log(f"epoch {epoch} runs with v0 to v2 alone; v3 follows without signing")

        later = [submit(binary, genesis, client_dir, n, honest[n % 3]) for n in range(10, 20)]
        wait("10 transactions after the boundary on all four",
             lambda: committed_everywhere(nodes, later, True))
        common = same_blocks(nodes)
        log(f"10 more transactions committed; all four agree up to height {common}")
    except Exception:
        for node in nodes:
            print(f"--- v{node.index} log tail ---\n{node.tail()}", file=sys.stderr)
        raise
    finally:
        for node in nodes:
            if node.process and node.process.poll() is None:
                node.process.send_signal(signal.SIGTERM)
    codes = [node.process.wait(timeout=20) for node in nodes if node.process]
    if any(code != 0 for code in codes):
        raise RuntimeError(f"unclean exit codes {codes}")
    log(f"all {len(codes)} nodes stopped cleanly")


def serve(binary, workdir, endpoints, version=None):
    """Four validators on the exchange, for tests that drive them (W1.6).
    `endpoints` gets, once every node finalizes: each node's API, process
    ID, command and log, the genesis and the client (faucet) key. A test may
    kill a node and start its command again; this process stops the nodes it
    started on SIGTERM or SIGINT."""
    # A file left by an earlier run names nodes that are gone.
    endpoints.unlink(missing_ok=True)
    if (workdir / "genesis.hex").exists():
        raise RuntimeError(f"{workdir} already holds a devnet: remove it or choose another --dir")
    nodes, genesis, client = setup(binary, workdir, version=version)
    stop = []
    signal.signal(signal.SIGTERM, lambda *_: stop.append(True))
    signal.signal(signal.SIGINT, lambda *_: stop.append(True))
    for node in nodes:
        node.start()
    try:
        wait("all four validators to finalize blocks",
             lambda: all(n.committed() >= 3 for n in nodes))
        info = {
            "genesis": str(genesis),
            "client_key": str(Path(client["dir"]) / "consensus.key"),
            "nodes": [{
                "index": n.index,
                "api": n.api,
                "pid": n.process.pid,
                "command": [str(n.binary), "run", "--config", str(n.dir / "node.toml")],
                "log": str(n.log_path),
            } for n in nodes],
        }
        partial = endpoints.with_name(endpoints.name + ".partial")
        partial.write_text(json.dumps(info, indent=2) + "\n")
        partial.replace(endpoints)  # readers never see half a file
        log(f"serving; endpoints in {endpoints}")
        while not stop:
            time.sleep(0.2)
    finally:
        for node in nodes:
            if node.process.poll() is None:
                node.process.send_signal(signal.SIGTERM)
        for node in nodes:
            try:
                node.process.wait(timeout=20)
            except subprocess.TimeoutExpired:
                node.process.kill()
        # The nodes it names are gone.
        endpoints.unlink(missing_ok=True)
    log("stopped")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--binary", type=Path, help="use this binary instead of building")
    parser.add_argument("--release", action="store_true", help="build in release mode")
    parser.add_argument("--dir", type=Path, help="working directory (kept)")
    parser.add_argument("--keep", action="store_true", help="keep running until Ctrl-C")
    parser.add_argument("--serve", type=Path, metavar="FILE",
                        help="no checks: run four validators, write their endpoints to FILE")
    parser.add_argument("--app", choices=["exchange", "key-value"], default="exchange",
                        help="the application genesis names (D-123)")
    parser.add_argument("--protocol-version", choices=["0", "1", "2", "3", "4", "5"],
                        help="the genesis protocol version (default: the node's, 4 on the "
                             "exchange and 2 on key-value; D-174, D-216; 4 adds wallet "
                             "accounts, D-212)")
    parser.add_argument("--light-client", action="store_true",
                        help="versions 3 and 4: check every node with the SDK's light client "
                             "(D-198); on 4, also the SDK's wallet flow (D-214)")
    parser.add_argument("--equivocate", action="store_true",
                        help="version 5 with v3 double-voting from a fault-injection build "
                             "(E9.5, D-223): caught, slashed and removed")
    parser.add_argument("--faulty-binary", type=Path,
                        help="with --equivocate: this `faults` build instead of building one")
    args = parser.parse_args()
    version = args.protocol_version or default_version(args.app)
    if args.equivocate and (args.app != "exchange" or version != "5" and args.protocol_version
                            or args.light_client or args.serve or args.keep):
        parser.error("--equivocate runs a version 5 exchange on its own")
    if args.faulty_binary and not args.equivocate:
        parser.error("--faulty-binary needs --equivocate")
    if args.light_client and version not in ("3", "4", "5"):
        parser.error("--light-client needs protocol version 3 to 5 (4 is the exchange's default)")

    faulty = None
    if args.equivocate:
        faulty = args.faulty_binary or build_faulty(args.release)
    binary = args.binary or build(args.release)
    workdir = args.dir or Path(tempfile.mkdtemp(prefix="sagittarius-devnet-"))
    workdir.mkdir(parents=True, exist_ok=True)
    if args.serve:
        try:
            serve(binary.resolve(), workdir.resolve(), args.serve.resolve(),
                  args.protocol_version)
        except Exception as error:  # noqa: BLE001 - report and fail
            log(f"FAILED: {error}")
            return 1
        finally:
            if not args.dir:
                shutil.rmtree(workdir, ignore_errors=True)
        return 0
    try:
        if faulty:
            equivocation(binary.resolve(), faulty.resolve(), workdir.resolve())
        else:
            scenario(binary.resolve(), workdir.resolve(), args.keep, args.app,
                     args.protocol_version, args.light_client)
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
