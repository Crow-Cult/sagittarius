// D-180: the browser reaches the node only through this allowlist; see
// lib/node-proxy.ts. The node's address is server configuration.
import { DEFAULTS, createNodeProxy } from "@/lib/node-proxy"
import { NODE_API } from "@/lib/server-config"

const proxy = createNodeProxy({
  ...DEFAULTS,
  upstream: NODE_API,
})

type Context = { params: Promise<{ path: string[] }> }

export async function GET(
  request: Request,
  context: Context
): Promise<Response> {
  return proxy.handle(request, (await context.params).path)
}

export async function POST(
  request: Request,
  context: Context
): Promise<Response> {
  return proxy.handle(request, (await context.params).path)
}
