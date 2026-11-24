// D-181: the devnet faucet; see lib/faucet.ts. Off unless the server has the
// genesis file and the faucet key.
import { NodeClient } from "@sagittarius/sdk"

import { FAUCET_LIMITS, type Faucet, createFaucet } from "@/lib/faucet"
import { NODE_API, chainContext, faucetKey } from "@/lib/server-config"

let faucet: Faucet | null | undefined

function instance(): Faucet | null {
  if (faucet === undefined) {
    const context = chainContext()
    const secretKey = faucetKey()
    faucet =
      context && secretKey
        ? createFaucet({
            node: new NodeClient({ baseUrl: NODE_API }),
            context,
            secretKey,
            limits: FAUCET_LIMITS,
          })
        : null
  }
  return faucet
}

export async function POST(request: Request): Promise<Response> {
  const f = instance()
  if (!f) {
    return Response.json(
      {
        error:
          "the faucet is off (SAGITTARIUS_GENESIS, SAGITTARIUS_FAUCET_KEY_FILE)",
      },
      { status: 503 }
    )
  }
  return f.handle(request)
}
