# Running Sagittarius and Fathom

Three terminals give you a four-validator Sagittarius devnet on your machine and Fathom, the
exchange's web app, at <http://localhost:3000>: make a key, take test funds and trade. The
first start builds the node and takes a few minutes; later starts take seconds. The last part
lists every check CI runs, to run them yourself. Commands run from the repository root unless
a step says otherwise; they are written for macOS and Linux shells.

## What you need

| Tool | Version | For | Check |
| --- | --- | --- | --- |
| Rust, through [rustup](https://rustup.rs) | 1.89.0, pinned in `rust-toolchain.toml`; rustup installs it on the first `cargo` command | the node, the simulator, the tests | `cargo --version` |
| Python | 3.10 or newer (CI uses 3.12) | the devnet and check scripts (standard library only) | `python3 --version` |
| [bun](https://bun.sh) | 1.4.4 | Fathom, the SDK and their tests | `bun --version` |
| Git | any recent | the code | `git --version` |

Only for some checks: Java 11 or newer for the TLA+ model check, Chromium for the end-to-end
tests (installed by Playwright, below), `cargo-deny` for the dependency policy, and two Python
packages for the golden vectors.

## 1. Get the code

```sh
git clone git@github.com:Crow-Cult/sagittarius.git
cd sagittarius
(cd web && bun install)
```

The clone needs access to the repository on GitHub (an SSH key on your account) while it
is private.

## 2. Start the devnet (terminal 1)

```sh
export SAG=/tmp/sagittarius
rm -rf "$SAG"
python3 scripts/devnet.py --release --serve "$SAG/endpoints.json" --dir "$SAG/devnet"
```

It builds `sagittarius-node` in release mode, makes keys and a genesis, and starts four
validators on localhost: the exchange with a BTC/USDC market, protocol version 4 (the
default, D-216: both state commitments certified, so the app can verify your balances and
orders, and wallet accounts, D-212), epochs
of 1,000 blocks, and a client key that is funded and is the faucet. It is ready when it prints
`[devnet] serving; endpoints in …/endpoints.json`. Leave it running;
**Ctrl-C** stops all four validators and removes `endpoints.json`.

`$SAG/endpoints.json` names each validator's API, process, command and log
(`$SAG/devnet/v0/node.log` and so on), the genesis and the client key. To ask the first
validator how it is doing:

```sh
export SAG=/tmp/sagittarius
NODE=$(python3 -c "import json; print(json.load(open('$SAG/endpoints.json'))['nodes'][0]['api'])")
curl -s "http://$NODE/status"
```

`committed` (the finalized height) and `certified` should rise every second.

## 3. Start Fathom (terminal 2)

```sh
export SAG=/tmp/sagittarius
export SAGITTARIUS_NODE_API="http://$(python3 -c "import json; print(json.load(open('$SAG/endpoints.json'))['nodes'][0]['api'])")"
export SAGITTARIUS_GENESIS="$SAG/devnet/genesis.hex"
export SAGITTARIUS_FAUCET_KEY_FILE="$SAG/devnet/client/consensus.key"
cd web/app
bun run dev
```

Open <http://localhost:3000>. The three variables are read by the app's server only; none
reaches the browser:

| Variable | What it is | Without it |
| --- | --- | --- |
| `SAGITTARIUS_NODE_API` | The node the app's server reads from and submits to (D-180) | `http://127.0.0.1:26700`, which the devnet does not use |
| `SAGITTARIUS_GENESIS` | The chain's `genesis.hex`, for the signing context (D-195) | Orders cannot be signed: "Cannot sign: the app has no genesis file" |
| `SAGITTARIUS_FAUCET_KEY_FILE` | The key that mints devnet funds (D-181) | "the faucet is off" |

For a production build instead of the development server: `bun run build`, then
`bun run start`. On another port: `bun run dev -p 3001`. Without
`SAGITTARIUS_FAUCET_KEY_FILE` the app still serves every page; only the faucet is off.

## 4. Trade

1. On the landing page, the live strip shows the devnet's heights and epoch. Choose
   **Open the app**.
2. **Account**: connect a wallet, or use a devnet key.
   - **A wallet** (W4, D-209, D-215): an Ethereum wallet (MetaMask, Rabby and others that
     announce themselves by EIP-6963) or a Solana wallet (Phantom, Solflare and others of
     the Wallet Standard). **Connect**, then **Approve agent key**: the wallet signs once,
     and approves a key kept in this browser that places and cancels your orders for 30
     days without asking again. It cannot move funds, and cannot be copied out of the
     browser. Revoke it, or another browser's, from the same page. With a Ledger on Solana,
     tick **Signing with a Ledger?** first.
   - **A devnet key** (D-181): **Create a key**. It is made and kept in this browser;
     **Export encrypted key** saves it to a file protected by a passphrase.
3. **Get devnet funds**: 1 BTC and 100,000 USDC, once a day per account.
4. **Markets**, then **BTC/USDC**: enter a price and a size, choose good till cancelled,
   immediate or cancel, or post only, and buy or sell. **Sent from this browser** shows each
   order's receipt; **Your orders** lists what rests, with **Cancel**.

Every panel shows the height its data reflects and how far the validators have certified it.
Each balance, the nonce and each of your orders carries a mark (D-199): a dashed circle while
it is the node's word, a green shield once your browser has checked it against a certified
state root (hover for the height), a red one if the node was caught showing something else.
If that happens a banner says so, and nothing is signed until you choose to continue. The
order book, the trades and receipts are the node's word and say so (D-197).
**d** switches between the dark and light themes.

## 5. Optional: other traders (terminal 3)

Two accounts that trade around a drifting price, so the book, the tape and the chart move:

```sh
export SAG=/tmp/sagittarius
cd web/app
bun scripts/devnet-activity.ts --node "$(python3 -c "import json; print(json.load(open('$SAG/endpoints.json'))['nodes'][0]['api'])")" --dir "$SAG/devnet"
```

It signs with the client key, which is also the faucet's; the faucet's retry handles the
shared nonce.

## 6. Stop and start again

**Ctrl-C** in each terminal. The devnet keeps its data in `$SAG/devnet` but does not resume
from it: start the next one from step 2, whose `rm -rf "$SAG"` clears it. Keys in the browser
survive; on a new devnet their balances are zero until you take funds again.

## Run the checks

What CI runs, by group. The times were measured with a warm build; a first build takes
longer.

| Check | Command | About |
| --- | --- | --- |
| Rust format, lints, tests | `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` | 9 min |
| Simulator without the consensus crates | `cargo clippy -p sagittarius-sim --no-default-features --all-targets --locked -- -D warnings`, `cargo test -p sagittarius-sim --no-default-features --locked` | 1 min |
| M3 acceptance report | `cargo run -p sagittarius-sim --release --locked -- all --check docs/m3-acceptance.md` | 2 min |
| Storage as a node builds it | `cargo clippy -p sagittarius-storage --lib --locked -- -D warnings` | seconds |
| Devnet with a killed node and a set change | `python3 scripts/devnet.py --light-client` (version 4, the default: both commitments certified and checked by the SDK's light client, and its wallet flow, D-216, D-198, D-214), then `python3 scripts/devnet.py --protocol-version 3 --light-client` and `python3 scripts/devnet.py --protocol-version 2` | 3 min |
| Performance harness | `python3 scripts/bench.py --smoke` | 1 min |
| Dependency policy | `cargo install --locked cargo-deny` once, then `cargo deny check advisories bans licenses sources`, `python3 scripts/check_core_deps.py --self-test`, `python3 scripts/check_core_deps.py` | seconds |
| Decision records | `python3 scripts/check_adr.py --self-test`, `python3 scripts/check_adr.py`, `python3 scripts/check_verification.py` | seconds |
| Golden vectors | `python3 -m venv .venv`, `.venv/bin/pip install -r tools/vectors/requirements.txt`, `.venv/bin/python tools/vectors/gen.py --check` | seconds |
| Review tooling | `python3 scripts/review_gate.py --self-test`, `python3 scripts/rulesets.py --self-test`, `python3 scripts/adr_review.py --self-test` | seconds |
| Web unit tests | from `web/`: `bun run --cwd sdk test`, `bun run --cwd sdk typecheck`, `bun run --cwd app test`, `bun run --cwd app typecheck`, `bun run --cwd app lint`, `bun run --cwd e2e typecheck` | 1 min |
| Web build and bundle check | from `web/`: `bun run --cwd app build`, `bun run --cwd app check-bundle` | 1 min |
| End to end and accessibility | `cargo build --release -p sagittarius-node`; from `web/e2e` once: `bunx playwright install chromium`; from `web/`: `bun run --cwd app build`, `bun run --cwd e2e e2e` | 3 min |
| TLA+ model check | `spec/tla/run.sh` (Java 11 or newer) | about an hour |

The end-to-end suite starts its own devnet and app on free ports and stops them after; set
`SAGITTARIUS_E2E_KEEP=1` to keep their logs. Before a pull request, the
groups that apply to your change are listed in [CONTRIBUTING](../CONTRIBUTING.md), with the
form check: `python3 scripts/review_gate.py local --title "..." --body-file pr.md`.

## When something goes wrong

| What you see | Why | What to do |
| --- | --- | --- |
| `[devnet] FAILED: … already holds a devnet` | The folder has a devnet from an earlier run | `rm -rf "$SAG"`, or another `--dir` |
| rustup cannot download 1.89.0 | No access to `static.rust-lang.org` | Allow it; as a stopgap `RUSTUP_TOOLCHAIN=stable` builds with your installed toolchain, which CI does not use |
| A script cannot find `sagittarius-node` | An older checkout ignored `CARGO_TARGET_DIR` | Update; or pass `--binary <your target dir>/release/sagittarius-node` to `scripts/devnet.py` |
| "The node is not answering" on every screen | The devnet is stopped, or `SAGITTARIUS_NODE_API` names another node | Check terminal 1; restart the app with the variables of step 3 |
| "Cannot sign: the app has no genesis file" | `SAGITTARIUS_GENESIS` was not set when the app started | Set it and restart the app |
| "the faucet is off" | `SAGITTARIUS_FAUCET_KEY_FILE` was not set | Set it and restart the app |
| "this account was funded recently" | The faucet gives each account funds once a day, an address five times an hour, and 30 mints a minute in all | Wait, or make another key |
| Port 3000 is in use | Another program holds it | `bun run dev -p 3001` |
| "Another next dev server is already running" | Next.js runs one development server per folder | Stop the other one (Ctrl-C in its terminal) |
| A font warning when the app starts | No access to Google Fonts | Harmless: the pages fall back to system fonts |

More: what each crate does and how a transaction becomes a trade in the
[overview](overview.md), the node's own commands in the [README](../README.md), the API in
[`crates/node/src/api.rs`](../crates/node/src/api.rs).
