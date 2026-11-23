/**
 * The W1.3 smoke test (`web/app/scripts/devnet-smoke.ts`) on the same
 * devnet: through the D-180 proxy in its own process, and through the
 * running app. It signs with the devnet's client key, which is also the
 * faucet's, so the trade test after it finds the faucet's nonce taken and
 * exercises the faucet's retry (D-181) against a real node.
 */
import { spawnSync } from "node:child_process"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"

import { expect, test } from "@playwright/test"

import { run } from "./devnet.ts"

const APP = join(dirname(fileURLToPath(import.meta.url)), "../../app")

for (const [name, extra] of [
  ["in process", []],
  ["through the app", ["--app"]],
] as const) {
  test(`the devnet smoke test, ${name}`, () => {
    const state = run()
    const node = state.nodes[state.appNode]?.api as string
    const args = ["scripts/devnet-smoke.ts", "--node", node, "--dir", dirname(state.genesis)]
    if (extra.length) args.push("--app", state.url)
    const result = spawnSync("bun", args, { cwd: APP, encoding: "utf8", timeout: 90_000 })
    expect(result.status, `${result.stdout}\n${result.stderr}`).toBe(0)
  })
}
