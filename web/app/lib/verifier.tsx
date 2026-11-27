"use client"

/**
 * E8.6 (D-197, D-198, D-199): the light client behind the trading screens.
 *
 * It opens from the genesis configuration `/api/chain` serves, follows the
 * epoch links, and each time the certified height advances it proves the
 * account (nonce and balances) and every order the node lists for it, up to
 * the proven height. It keeps the node's live answers by the height they
 * name, so a proof at h is compared with what the node showed for exactly
 * h (`lib/verification.ts`). A proof that fails, or a contradiction, refuses
 * the value and is reported to `TrustProvider`, which pauses signing.
 */
import {
  type AccountView,
  type AgentView,
  CERTIFY_EVERY,
  IndexedDbSetCache,
  LightClient,
  MemorySetCache,
  NodeApiError,
  type OrdersPage,
  type RestingOrder,
  Refused,
  type VerifiedAccount,
  type VerifiedAgent,
  type VerifiedOrder,
  fromHex,
} from "@sagittarius/sdk"
import { useQuery, useQueryClient } from "@tanstack/react-query"
import {
  createContext,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react"

import { node } from "./queries"
import { useTrust } from "./trust"
import {
  type AccountMarks,
  type Lie,
  type Mark,
  Shown,
  accountLies,
  accountMarks,
  agentLie,
  agentMark,
  fields,
  orderLie,
  orderMark,
} from "./verification"
import { useWallet } from "./wallet"

/** The page of orders the screens list, and so the one proven. */
export const ORDERS_SHOWN = 50

/**
 * How often the loop looks, and how long it keeps asking for the proof of a
 * certified height it holds an answer for: the node keeps only its newest
 * certified tree (D-205), so that proof can be had only until the next
 * certificate, and only it can catch a lie in that answer.
 */
const LOOK_MS = 100
const AIM_MS = 2_000

export interface Verification {
  /** `unavailable`: this chain or node serves no proofs (before version 3). */
  readonly state: "starting" | "ready" | "unavailable"
  readonly account: VerifiedAccount | undefined
  /** By `fields.order` key. */
  readonly orders: ReadonlyMap<string, VerifiedOrder>
  /** By agent key (hex): W4.7, D-214. */
  readonly agents: ReadonlyMap<string, VerifiedAgent>
  /** Refused values, by `fields` key, with why. */
  readonly refused: ReadonlyMap<string, string>
}

const STARTING: Verification = {
  state: "starting",
  account: undefined,
  orders: new Map(),
  agents: new Map(),
  refused: new Map(),
}

const VerificationContext = createContext<Verification>(STARTING)

export function useVerification(): Verification {
  return useContext(VerificationContext)
}

/** D-199's marks for the account's live view. */
export function useAccountMarks(live: AccountView | undefined): AccountMarks {
  const v = useVerification()
  return useMemo(
    () => accountMarks(live, v.account, v.refused),
    [live, v.account, v.refused]
  )
}

/** D-199's mark for one of the account's agents (W4.7). */
export function useAgentMark(agent: AgentView): Mark {
  const v = useVerification()
  return agentMark(agent, v.agents.get(agent.key), v.refused)
}

/** D-199's mark for one live order. */
export function useOrderMark(order: RestingOrder): Mark {
  const v = useVerification()
  return orderMark(
    order,
    v.orders.get(fields.order(order.market, order.order)),
    v.refused
  )
}

interface ChainInfo {
  readonly chainId: string
  readonly version: number
  readonly genesis: string
}

async function fetchChainInfo(): Promise<ChainInfo> {
  const response = await fetch("/api/chain")
  const body = (await response.json()) as {
    chain_id?: string
    version?: number
    genesis?: string
    error?: string
  }
  if (
    !response.ok ||
    !body.chain_id ||
    body.version === undefined ||
    !body.genesis
  ) {
    throw new Error(body.error ?? `HTTP ${response.status}`)
  }
  return {
    chainId: body.chain_id,
    version: body.version,
    genesis: body.genesis,
  }
}

function setCache() {
  return typeof indexedDB === "undefined"
    ? new MemorySetCache()
    : new IndexedDbSetCache()
}

/** E8.7: the node's epoch links did not verify (D-198). */
class LinkRefused extends Error {}

/** What a refused link is reported as. */
export const LINK_FIELD = "epoch link"

/** A proof answer the node could not give: wait for the next certificate. */
function unanswered(error: unknown): boolean {
  return !(error instanceof Refused)
}

export function VerifierProvider({ children }: { children: React.ReactNode }) {
  const { account } = useWallet()
  const trust = useTrust()
  const report = trust.report
  const queryClient = useQueryClient()
  const chain = useQuery({
    queryKey: ["chain", "genesis"],
    queryFn: fetchChainInfo,
    staleTime: Infinity,
  })
  const [client, setClient] = useState<LightClient | null>(null)
  const [failed, setFailed] = useState(false)
  // What was verified, for the account it was verified for: another key
  // starts over.
  const [held, setHeld] = useState<{
    owner: string | null | undefined
    verification: Verification
  }>({ owner: undefined, verification: STARTING })
  const shownAccount = useRef(new Shown<AccountView>())
  const shownOrders = useRef(new Shown<OrdersPage>())
  // An answer for a certified height, whose proof is worth asking for now.
  const aim = useRef<{ height: bigint; until: number } | null>(null)

  // Open the light client from genesis (D-198).
  useEffect(() => {
    const info = chain.data
    if (!info || info.version < 3) return
    let live = true
    LightClient.open(fromHex(info.genesis), {
      chainId: info.chainId,
      cache: setCache(),
    }).then(
      (c) => {
        if (live) setClient(c)
      },
      (error: unknown) => {
        if (!live) return
        setFailed(true)
        if (error instanceof Refused) {
          report({ field: "genesis", reason: error.message })
        }
      }
    )
    return () => {
      live = false
    }
  }, [chain.data, report])

  // Keep what the node showed, by height, for this account.
  useEffect(() => {
    shownAccount.current = new Shown()
    shownOrders.current = new Shown()
    aim.current = null
    if (!account) return
    return queryClient.getQueryCache().subscribe((event) => {
      if (event.type !== "updated" || event.action.type !== "success") return
      const key = event.query.queryKey
      if (key[0] !== "account" || key[1] !== account) return
      const data = event.query.state.data
      if (key.length === 2) {
        const view = data as AccountView
        shownAccount.current.record(view.height, view)
        if (view.height % CERTIFY_EVERY === 0n) {
          aim.current = { height: view.height, until: Date.now() + AIM_MS }
        }
      } else if (key[2] === "orders" && key[3] === ORDERS_SHOWN) {
        const page = data as OrdersPage
        shownOrders.current.record(page.height, page)
        if (page.height % CERTIFY_EVERY === 0n) {
          aim.current = { height: page.height, until: Date.now() + AIM_MS }
        }
      }
    })
  }, [queryClient, account])

  // Prove what is shown each time the certified height advances, and again
  // while an answer for a certified height awaits its proof.
  useEffect(() => {
    if (!client || !account) return
    let running = false
    let stopped = false
    let lastCertified = -1n
    let lastProven = -1n
    const me = fromHex(account)

    async function synced(epoch: bigint) {
      if (epoch > (client as LightClient).epoch) {
        try {
          await (client as LightClient).sync((from) => node.epochs(from))
        } catch (error) {
          if (error instanceof Refused) throw new LinkRefused(error.message)
          throw error
        }
      }
    }

    async function tick() {
      const live = queryClient.getQueryData<AccountView>(["account", account])
      if (running || !live) return
      const target = aim.current
      const aiming =
        target !== null &&
        target.height > lastProven &&
        Date.now() < target.until
      const advanced = live.certified > lastCertified
      if (!advanced && !aiming) return
      running = true
      const lies: Lie[] = []
      const refused = new Map<string, string>()
      let proven: VerifiedAccount | undefined
      const orders = new Map<string, VerifiedOrder>()
      const agents = new Map<string, VerifiedAgent>()
      const page = queryClient.getQueryData<OrdersPage>([
        "account",
        account,
        "orders",
        ORDERS_SHOWN,
      ])
      // E8.7: a link that does not verify leaves nothing checkable: every
      // value shown is refused, under the link.
      let linkRefused = false
      const refuseAll = (error: LinkRefused) => {
        linkRefused = true
        const reason = `the node served an epoch link that does not verify: ${error.message}`
        refused.set(fields.all, reason)
        if (!lies.some((l) => l.field === LINK_FIELD)) {
          lies.push({ field: LINK_FIELD, reason })
        }
      }
      try {
        try {
          const answer = await node.accountProof(account as string)
          await synced(answer.epoch)
          proven = (client as LightClient).verifyAccount(answer, me)
          if (proven.height > lastProven) lastProven = proven.height
          lies.push(
            ...accountLies(proven, shownAccount.current.at(proven.height))
          )
        } catch (error) {
          if (error instanceof NodeApiError && error.status === 404) {
            if (!stopped) setFailed(true)
            return
          }
          if (error instanceof LinkRefused) refuseAll(error)
          else if (unanswered(error)) return
          else {
            const reason = `the account's proof was refused: ${(error as Error).message}`
            refused.set(fields.nonce, reason)
            for (const b of live.balances)
              refused.set(fields.balance(b.asset), reason)
            lies.push({ field: "account proof", reason })
          }
        }
        const upTo = proven?.height ?? live.certified
        await Promise.all(
          (linkRefused ? [] : (page?.orders ?? []))
            .filter((o) => o.order.height <= upTo)
            .map(async (o) => {
              const field = fields.order(o.market, o.order)
              try {
                const answer = await node.orderProof(o.market, o.order)
                await synced(answer.epoch)
                const verified = (client as LightClient).verifyOrder(
                  answer,
                  o.market,
                  o.order
                )
                orders.set(field, verified)
                const lie = orderLie(
                  verified,
                  shownOrders.current.at(verified.height)
                )
                if (lie) lies.push(lie)
              } catch (error) {
                if (error instanceof LinkRefused) return refuseAll(error)
                if (unanswered(error)) return
                const reason = `the order's proof was refused: ${(error as Error).message}`
                refused.set(field, reason)
                lies.push({ field, reason })
              }
            })
        )
        // W4.7 (D-214): each agent the node lists for the account, at most
        // eight (D-212).
        await Promise.all(
          (linkRefused ? [] : live.agents).map(async (a) => {
            const field = fields.agent(a.key)
            try {
              const answer = await node.agentProof(account as string, a.key)
              await synced(answer.epoch)
              const verified = (client as LightClient).verifyAgent(
                answer,
                me,
                fromHex(a.key)
              )
              agents.set(a.key, verified)
              const lie = agentLie(
                a.key,
                verified,
                shownAccount.current.at(verified.height)
              )
              if (lie) lies.push(lie)
            } catch (error) {
              if (error instanceof LinkRefused) return refuseAll(error)
              if (unanswered(error)) return
              const reason = `the agent's proof was refused: ${(error as Error).message}`
              refused.set(field, reason)
              lies.push({ field, reason })
            }
          })
        )
        if (advanced) lastCertified = live.certified
        for (const lie of lies) refused.set(lie.field, lie.reason)
        if (stopped) return
        setHeld((h) => {
          const before = h.owner === account ? h.verification : STARTING
          return {
            owner: account,
            verification: {
              state: "ready",
              account: proven ?? before.account,
              orders,
              agents,
              refused: new Map([...before.refused, ...refused]),
            },
          }
        })
        for (const lie of lies) report(lie)
      } finally {
        running = false
      }
    }

    void tick()
    const timer = setInterval(() => void tick(), LOOK_MS)
    return () => {
      stopped = true
      clearInterval(timer)
    }
  }, [client, account, queryClient, report])

  const unavailable =
    failed || (chain.data !== undefined && chain.data.version < 3)
  const verification = unavailable
    ? { ...STARTING, state: "unavailable" as const }
    : held.owner === account
      ? held.verification
      : STARTING
  return (
    <VerificationContext.Provider value={verification}>
      {children}
    </VerificationContext.Provider>
  )
}
