/** E8.5: `/api/chain` serves the genesis configuration with the chain ID and
 * version, and the light client opens from what it serves. The v3 golden
 * vectors' exchange genesis stands in for the server's genesis file. */
import { afterAll, describe, expect, test } from "bun:test"
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

import { LightClient, Refused, fromHex } from "@sagittarius/sdk"

const vectors = new Map(
  readFileSync(
    join(import.meta.dir, "../../../crates/testkit/tests/vectors/v3.txt"),
    "utf8"
  )
    .split("\n")
    .filter((line) => line && !line.startsWith("#"))
    .map((line) => line.split(" ") as [string, string])
)
const dir = mkdtempSync(join(tmpdir(), "chain-route-"))
afterAll(() => rmSync(dir, { recursive: true, force: true }))

describe("/api/chain", () => {
  test("serves the genesis configuration beside the chain ID it hashes to", async () => {
    const path = join(dir, "genesis.hex")
    writeFileSync(path, `${vectors.get("genesis_config")}\n`)
    process.env.SAGITTARIUS_GENESIS = path
    const { GET } = await import("../app/api/chain/route")
    const response = GET()
    expect(response.status).toBe(200)
    const body = (await response.json()) as {
      chain_id: string
      version: number
      genesis: string
    }
    expect(body).toEqual({
      chain_id: vectors.get("chain_id")!,
      version: 3,
      genesis: vectors.get("genesis_config")!,
    })
    const client = await LightClient.open(fromHex(body.genesis), {
      chainId: body.chain_id,
    })
    expect(client.epoch).toBe(0n)
    // A server that serves another chain's genesis is refused.
    await expect(
      LightClient.open(fromHex(body.genesis), { chainId: "00".repeat(32) })
    ).rejects.toThrow(Refused)
  })
})
