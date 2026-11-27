/**
 * D-181: the faucet stays on the server. After `next build`, no file the
 * browser can load (`.next/static`) may carry the faucet's code or the name
 * of its key's configuration. The same markers must appear in the server
 * build, so a renamed message cannot make this check pass vacuously.
 *
 * D-215: the page reaches wallets through the standards directly. The
 * client carries the app's own EIP-1193 call and the Wallet Standard's
 * event, and none of viem, ox or `@solana/kit` (their error texts name
 * them).
 *
 *     bun run check-bundle    (after bun run build)
 */
import { readdirSync, readFileSync, statSync } from "node:fs"
import { join } from "node:path"

const MARKERS = [
  "SAGITTARIUS_FAUCET_KEY_FILE", // server-config.ts
  "the faucet could not mint", // faucet.ts
]

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name)
    return statSync(path).isDirectory() ? files(path) : [path]
  })
}

function carrying(dir: string, marker: string): string[] {
  return files(dir).filter((f) => readFileSync(f, "latin1").includes(marker))
}

let failed = false
for (const marker of MARKERS) {
  const server = carrying(".next/server", marker)
  if (server.length === 0) {
    console.error(`no server file carries "${marker}": update MARKERS`)
    failed = true
  }
  for (const f of carrying(".next/static", marker)) {
    console.error(`${f} carries "${marker}": faucet code reached the browser`)
    failed = true
  }
}
const WALLETS_PRESENT = ["eth_signTypedData_v4", "wallet-standard:app-ready"]
const WALLETS_ABSENT = ["Version: viem@", "viem@2", "Version: ox@", "SOLANA_ERROR__"]
for (const marker of WALLETS_PRESENT) {
  if (carrying(".next/static", marker).length === 0) {
    console.error(`no client file carries "${marker}": update WALLETS_PRESENT`)
    failed = true
  }
}
for (const marker of WALLETS_ABSENT) {
  for (const f of carrying(".next/static", marker)) {
    console.error(`${f} carries "${marker}": a wallet library D-215 left out reached the browser`)
    failed = true
  }
}
if (failed) process.exit(1)
console.log(
  `the client bundle carries none of ${MARKERS.length} faucet markers, the wallet standards, and none of ${WALLETS_ABSENT.length} wallet library markers`
)
