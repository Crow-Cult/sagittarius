/**
 * D-181: the faucet stays on the server. After `next build`, no file the
 * browser can load (`.next/static`) may carry the faucet's code or the name
 * of its key's configuration. The same markers must appear in the server
 * build, so a renamed message cannot make this check pass vacuously.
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
if (failed) process.exit(1)
console.log(
  `the client bundle carries none of ${MARKERS.length} faucet markers`
)
