// W1.5: the chain's signing context, from the genesis file the server was
// given (SAGITTARIUS_GENESIS). Public data: the chain ID and the version.
import { toHex } from "@sagittarius/sdk"

import { chainContext } from "@/lib/server-config"

export function GET(): Response {
  const context = chainContext()
  if (!context) {
    return Response.json(
      { error: "the app has no genesis file (SAGITTARIUS_GENESIS)" },
      { status: 503 }
    )
  }
  return Response.json(
    { chain_id: toHex(context.chainId), version: context.version },
    { headers: { "cache-control": "public, max-age=300" } }
  )
}
