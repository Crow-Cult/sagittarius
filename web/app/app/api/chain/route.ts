// W1.5, E8.5: the chain's signing context and its genesis configuration, from
// the genesis file the server was given (SAGITTARIUS_GENESIS). Public data:
// the chain ID, the version, and the genesis bytes the light client starts
// from (D-198). The client hashes those bytes to the chain ID itself, so a
// server that lies about them is refused, not trusted.
import { toHex } from "@sagittarius/sdk"

import { chainContext, genesisConfig } from "@/lib/server-config"

export function GET(): Response {
  const context = chainContext()
  const genesis = genesisConfig()
  if (!context || !genesis) {
    return Response.json(
      { error: "the app has no genesis file (SAGITTARIUS_GENESIS)" },
      { status: 503 }
    )
  }
  return Response.json(
    {
      chain_id: toHex(context.chainId),
      version: context.version,
      genesis: toHex(genesis),
    },
    { headers: { "cache-control": "public, max-age=300" } }
  )
}
