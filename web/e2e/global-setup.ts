/**
 * Starts a devnet and the app for the run, and returns their teardown.
 * Writes `.state/run.json` (see `tests/devnet.ts`) for the tests.
 */
import { type ChildProcess, spawn } from "node:child_process"
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs"
import { createServer } from "node:net"
import { tmpdir } from "node:os"
import { dirname, join, resolve } from "node:path"
import { fileURLToPath } from "node:url"

import { STATE, type Run } from "./tests/devnet.ts"

const HERE = dirname(fileURLToPath(import.meta.url))
const ROOT = resolve(HERE, "../..")

function freePort(): Promise<number> {
  return new Promise((ok, fail) => {
    const server = createServer()
    server.once("error", fail)
    server.listen(0, "127.0.0.1", () => {
      const address = server.address()
      server.close(() =>
        typeof address === "object" && address ? ok(address.port) : fail(new Error("no port"))
      )
    })
  })
}

async function until<T>(
  what: string,
  check: () => Promise<T | undefined> | T | undefined,
  ms: number
): Promise<T> {
  const end = Date.now() + ms
  for (;;) {
    try {
      const value = await check()
      if (value !== undefined) return value
    } catch {
      // not yet
    }
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`)
    await new Promise((r) => setTimeout(r, 250))
  }
}

function stop(child: ChildProcess | undefined) {
  if (child?.pid && child.exitCode === null) child.kill("SIGTERM")
}

export default async function globalSetup() {
  const binary =
    process.env.SAGITTARIUS_NODE_BINARY ??
    resolve(ROOT, process.env.CARGO_TARGET_DIR ?? "target", "release/sagittarius-node")
  if (!existsSync(binary)) {
    throw new Error(
      `no node binary at ${binary}: cargo build --release -p sagittarius-node, or set SAGITTARIUS_NODE_BINARY`
    )
  }
  if (!existsSync(join(ROOT, "web/app/.next/BUILD_ID"))) {
    throw new Error("the app is not built: bun run --cwd app build")
  }
  const work = mkdtempSync(join(tmpdir(), "sagittarius-e2e-"))
  const endpoints = join(work, "endpoints.json")
  const devnet = spawn(
    "python3",
    [
      join(ROOT, "scripts/devnet.py"),
      "--binary",
      binary,
      "--serve",
      endpoints,
      // The node's default, version 4 (D-216): commitment 2 certified for
      // proofs (E8.6, D-203) and wallet accounts (W4.7, D-212).
      "--dir",
      join(work, "devnet"),
    ],
    {
      stdio: [
        "ignore",
        openSync(join(work, "devnet.log"), "a"),
        openSync(join(work, "devnet.log"), "a"),
      ],
    }
  )
  let app: ChildProcess | undefined
  let liar: ChildProcess | undefined
  try {
    const served = await until(
      "the devnet",
      () => {
        if (devnet.exitCode !== null) throw new Error(`devnet.py exited: see ${work}/devnet.log`)
        return existsSync(endpoints) ? JSON.parse(readFileSync(endpoints, "utf8")) : undefined
      },
      120_000
    )
    const port = await freePort()
    const url = `http://127.0.0.1:${port}`
    // The app reads from the first validator, through the liar (E8.6), which
    // forwards everything until a test asks it to lie; the restart test
    // restarts that validator.
    const appNode = served.nodes[0]
    const liarPort = await freePort()
    liar = spawn("bun", [join(HERE, "liar.ts"), String(liarPort), `http://${appNode.api}`], {
      stdio: ["ignore", openSync(join(work, "liar.log"), "a"), openSync(join(work, "liar.log"), "a")],
    })
    const liarUrl = `http://127.0.0.1:${liarPort}`
    await until(
      "the liar",
      async () => ((await fetch(`${liarUrl}/status`)).ok ? true : undefined),
      30_000
    )
    app = spawn("bun", ["run", "start", "-p", String(port), "-H", "127.0.0.1"], {
      cwd: join(ROOT, "web/app"),
      env: {
        ...process.env,
        SAGITTARIUS_NODE_API: liarUrl,
        SAGITTARIUS_GENESIS: served.genesis,
        SAGITTARIUS_FAUCET_KEY_FILE: served.client_key,
      },
      stdio: ["ignore", openSync(join(work, "app.log"), "a"), openSync(join(work, "app.log"), "a")],
    })
    await until(
      "the app",
      async () => ((await fetch(`${url}/api/chain`)).ok ? true : undefined),
      60_000
    )
    const run: Run = { url, work, appNode: 0, liar: liarUrl, ...served, restarted: [] }
    mkdirSync(dirname(STATE), { recursive: true })
    writeFileSync(STATE, JSON.stringify(run, null, 2))
    process.env.SAGITTARIUS_E2E_URL = url
  } catch (error) {
    stop(app)
    stop(liar)
    stop(devnet)
    throw error
  }
  return async () => {
    stop(app)
    stop(liar)
    // Nodes a test started again are not devnet.py's children.
    const run = JSON.parse(readFileSync(STATE, "utf8")) as Run
    for (const pid of run.restarted) {
      try {
        process.kill(pid, "SIGTERM")
      } catch {
        // already gone
      }
    }
    stop(devnet)
    await until(
      "the devnet to stop",
      () => (devnet.exitCode !== null ? true : undefined),
      30_000
    ).catch(() => devnet.kill("SIGKILL"))
    if (!process.env.SAGITTARIUS_E2E_KEEP) rmSync(work, { recursive: true, force: true })
  }
}
