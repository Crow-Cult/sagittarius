"use client"

/**
 * The browser's account (W1.5, D-181): its key, the chain's signing
 * context, and the pipelined sender of its transactions (`Sequencer`).
 */
import {
  type Action,
  type Entry,
  type ProtocolContext,
  Sequencer,
  accountId,
  decryptKey,
  encodeBody,
  encryptKey,
  fromHex,
  generateSecretKey,
  publicKeyOf,
  signTransaction,
  toHex,
} from "@sagittarius/sdk"
import { useQuery, useQueryClient } from "@tanstack/react-query"
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react"

import { forgetKey, loadKey, saveKey } from "./keystore"
import { POLL_MS } from "./market-data"
import { node } from "./queries"
import { useTrust } from "./trust"
import { PAUSED } from "./verification"

/** A transaction the node no longer knows this long after admission is lost. */
export const LOST_AFTER_MS = 20_000

export interface Wallet {
  /** `undefined` while the stored key loads; `null` without a key. */
  readonly account: string | null | undefined
  readonly context: ProtocolContext | undefined
  readonly contextError: Error | null
  /** Newest first. */
  readonly entries: readonly Entry<Action[]>[]
  create(): Promise<void>
  import(file: unknown, passphrase: string): Promise<void>
  export(passphrase: string): Promise<string>
  forget(): Promise<void>
  fund(): Promise<string>
  submit(actions: Action[]): void
}

const WalletContext = createContext<Wallet | null>(null)

export function useWallet(): Wallet {
  const w = useContext(WalletContext)
  if (!w) throw new Error("useWallet outside WalletProvider")
  return w
}

async function fetchChain(): Promise<ProtocolContext> {
  const response = await fetch("/api/chain")
  const body = (await response.json()) as {
    chain_id?: string
    version?: number
    error?: string
  }
  if (!response.ok || !body.chain_id || body.version === undefined) {
    throw new Error(body.error ?? `HTTP ${response.status}`)
  }
  return { chainId: fromHex(body.chain_id), version: body.version }
}

export function WalletProvider({ children }: { children: React.ReactNode }) {
  const [secret, setSecret] = useState<Uint8Array | null | undefined>(undefined)
  // D-199: nothing is signed while a caught lie waits for the trader.
  const { paused } = useTrust()
  // The sequencer lives in a ref; its entries reach React as a snapshot.
  const sequencer = useRef(new Sequencer<Action[]>())
  const [entries, setEntries] = useState<readonly Entry<Action[]>[]>([])
  const admittedAt = useRef(new Map<number, number>())
  const busy = useRef(false)
  const queryClient = useQueryClient()
  const chain = useQuery({
    queryKey: ["chain"],
    queryFn: fetchChain,
    staleTime: Infinity,
  })
  const context = chain.data

  const refresh = useCallback(
    () => setEntries(sequencer.current.list().reverse()),
    []
  )

  useEffect(() => {
    loadKey().then(
      (k) => setSecret(k ?? null),
      () => setSecret(null)
    )
  }, [])

  const account = secret ? toHex(accountId(publicKeyOf(secret))) : secret

  const adopt = useCallback(async (seed: Uint8Array | null) => {
    if (seed) await saveKey(seed)
    else await forgetKey()
    sequencer.current = new Sequencer<Action[]>()
    admittedAt.current.clear()
    setSecret(seed)
    setEntries([])
  }, [])

  /** Reads the nonce when needed, then signs and submits what is ready. */
  const pump = useCallback(async () => {
    if (!secret || !context || busy.current || paused) return
    busy.current = true
    const s = sequencer.current
    try {
      for (let round = 0; round < 3; round++) {
        if (s.needsNonce())
          s.nonceIs((await node.account(accountId(publicKeyOf(secret)))).nonce)
        const ready = s.take()
        if (ready.length === 0) break
        refresh()
        await Promise.all(
          ready.map(async ({ id, nonce, payload }) => {
            const tx = signTransaction(
              context,
              secret,
              nonce,
              encodeBody(payload)
            )
            try {
              s.submitted(id, (await node.submit(tx)).id)
              admittedAt.current.set(id, Date.now())
            } catch (error) {
              s.refused(
                id,
                error instanceof Error ? error.message : String(error)
              )
            }
          })
        )
        refresh()
      }
    } catch {
      // The node did not answer; the next poll tries again.
    } finally {
      busy.current = false
      // A resync can settle entries without sending anything (W1.6).
      refresh()
    }
  }, [secret, context, refresh, paused])

  // Follow admitted transactions to their receipts, at D-182's interval.
  useEffect(() => {
    const timer = setInterval(async () => {
      const s = sequencer.current
      const waiting = s.list().filter((e) => e.state === "admitted" && e.txId)
      if (waiting.length === 0) {
        if (
          s.list().some((e) => e.state === "queued" || e.state === "retrying")
        )
          void pump()
        return
      }
      let changed = false
      await Promise.all(
        waiting.map(async (e) => {
          try {
            const status = await node.transaction(e.txId as string)
            if (status.status === "committed") {
              s.receipt(e.id, status.receipt)
              changed = true
            } else if (
              status.status === "unknown" &&
              Date.now() - (admittedAt.current.get(e.id) ?? Date.now()) >
                LOST_AFTER_MS
            ) {
              // Never resent: an empty body fills its nonce (D-195).
              s.lost(e.id, [])
              changed = true
            }
          } catch {
            // The next poll asks again.
          }
        })
      )
      if (changed) {
        refresh()
        void queryClient.invalidateQueries({ queryKey: ["account"] })
        void pump()
      }
    }, POLL_MS)
    return () => clearInterval(timer)
  }, [pump, refresh, queryClient])

  const wallet = useMemo<Wallet>(
    () => ({
      account,
      context,
      contextError: chain.error,
      entries,
      create: () => adopt(generateSecretKey()),
      import: async (file, passphrase) =>
        adopt(await decryptKey(file, passphrase)),
      export: async (passphrase) => {
        if (!secret) throw new Error("no key to export")
        return JSON.stringify(await encryptKey(secret, passphrase), null, 2)
      },
      forget: () => adopt(null),
      fund: async () => {
        if (!account) throw new Error("no key")
        if (paused) throw new Error(PAUSED)
        const response = await fetch("/api/faucet", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ account }),
        })
        const body = (await response.json()) as { id?: string; error?: string }
        if (!response.ok || !body.id)
          throw new Error(body.error ?? `HTTP ${response.status}`)
        return body.id
      },
      submit: (actions) => {
        if (paused) throw new Error(PAUSED)
        sequencer.current.add(actions)
        refresh()
        void pump()
      },
    }),
    [
      account,
      context,
      chain.error,
      entries,
      secret,
      adopt,
      pump,
      refresh,
      paused,
    ]
  )

  return (
    <WalletContext.Provider value={wallet}>{children}</WalletContext.Provider>
  )
}
