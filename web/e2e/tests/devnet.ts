/** The devnet the global setup started, and what a test may do to it. */
import { spawn } from "node:child_process"
import { openSync, readFileSync, writeFileSync } from "node:fs"
import { dirname, join } from "node:path"
import { fileURLToPath } from "node:url"

import { NodeClient } from "@sagittarius/sdk"

export const STATE = join(dirname(fileURLToPath(import.meta.url)), "../.state/run.json")

export interface ServedNode {
  readonly index: number
  readonly api: string
  pid: number
  readonly command: string[]
  readonly log: string
}

export interface Run {
  readonly url: string
  readonly work: string
  /** Index of the node the app's server reads from. */
  readonly appNode: number
  /** The liar in front of it (E8.6): `lie` makes it lie. */
  readonly liar: string
  readonly genesis: string
  readonly client_key: string
  readonly nodes: ServedNode[]
  /** Nodes started again by a test, for the teardown to stop. */
  readonly restarted: number[]
}

export function run(): Run {
  return JSON.parse(readFileSync(STATE, "utf8")) as Run
}

async function tellLiar(body: object): Promise<void> {
  const response = await fetch(`${run().liar}/__lie`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  })
  if (!response.ok) throw new Error(`the liar answered ${response.status}`)
}

/**
 * E8.6: the app's node inflates `account`'s available balance of `asset` by
 * `add` units in its live answers (E8.7: or its first listed order's size by
 * `order` lots); `undefined` stops it.
 */
export async function lie(
  account: string,
  change?: { asset: number; add: bigint } | { order: bigint }
): Promise<void> {
  await tellLiar(
    change === undefined
      ? { account }
      : "order" in change
        ? { account, order: change.order.toString() }
        : { account, asset: change.asset, add: change.add.toString() }
  )
}

/** E8.7: the app's node serves epoch links with a signature byte changed. */
export async function forgeLinks(on: boolean): Promise<void> {
  await tellLiar({ epochs: on })
}

export function clients(): NodeClient[] {
  return run().nodes.map((n) => new NodeClient({ baseUrl: `http://${n.api}` }))
}

async function answers(node: ServedNode): Promise<boolean> {
  try {
    return (
      await fetch(`http://${node.api}/status`, {
        signal: AbortSignal.timeout(1000),
      })
    ).ok
  } catch {
    return false
  }
}

async function until(what: string, check: () => Promise<boolean>, ms = 60_000) {
  const end = Date.now() + ms
  while (!(await check())) {
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`)
    await new Promise((r) => setTimeout(r, 200))
  }
}

/** SIGKILL a validator; it stops answering. */
export async function kill(index: number): Promise<void> {
  const node = run().nodes[index] as ServedNode
  process.kill(node.pid, "SIGKILL")
  await until(`v${index} to stop answering`, async () => !(await answers(node)))
}

/** SIGSTOP a validator: it neither votes nor answers until resumed. */
export function pause(index: number): void {
  process.kill((run().nodes[index] as ServedNode).pid, "SIGSTOP")
}

export function resume(index: number): void {
  process.kill((run().nodes[index] as ServedNode).pid, "SIGCONT")
}

/** Start a killed validator again with its own command and log. */
export async function restart(index: number): Promise<void> {
  const state = run()
  const node = state.nodes[index] as ServedNode
  const out = openSync(node.log, "a")
  const child = spawn(node.command[0] as string, node.command.slice(1), {
    stdio: ["ignore", out, out],
    detached: true,
  })
  child.unref()
  node.pid = child.pid as number
  state.restarted.push(node.pid)
  writeFileSync(STATE, JSON.stringify(state, null, 2))
  await until(`v${index} to answer again`, () => answers(node))
}

/** What every node says, once they all say the same. */
export async function agreed<T>(read: (node: NodeClient) => Promise<T>): Promise<T> {
  const nodes = clients()
  const end = Date.now() + 30_000
  let last = ""
  for (;;) {
    try {
      const views = await Promise.all(nodes.map(read))
      const texts = views.map((v) =>
        JSON.stringify(v, (_, x) => (typeof x === "bigint" ? x.toString() : x))
      )
      if (texts.every((t) => t === texts[0])) return views[0] as T
      last = texts.join(" | ")
    } catch (error) {
      last = String(error)
    }
    if (Date.now() > end) throw new Error(`the nodes do not agree: ${last}`)
    await new Promise((r) => setTimeout(r, 250))
  }
}
