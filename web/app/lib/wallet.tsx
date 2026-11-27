"use client"

/**
 * The browser's account and what signs for it.
 *
 * - **A wallet** (W4.7, D-209, D-215): an Ethereum or Solana wallet owns the
 *   account and approves an agent key once; the agent key, a
 *   non-extractable WebCrypto key in this browser, signs every trade
 *   without a prompt. The connection is remembered; the wallet itself is
 *   asked only to approve and revoke.
 * - **A devnet key** (W1.5, D-181, D-216): a key made in this browser,
 *   second to wallets.
 *
 * Either way the chain's signing context, and the pipelined sender of the
 * account's transactions (`Sequencer`).
 */
import {
  type Action,
  type AgentView,
  type Entry,
  MAX_AGENTS,
  type ProtocolContext,
  type Receipt,
  Sequencer,
  accountId,
  agentMaySend,
  agentTransactionEntry,
  decryptKey,
  encodeBody,
  encryptKey,
  fromHex,
  generateSecretKey,
  publicKeyOf,
  signAgentTransactionWith,
  signTransaction,
  toHex,
  validAgentName,
  walletAccountId,
  walletActionEntry,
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
  useSyncExternalStore,
} from "react"

import { useAccount } from "./account"
import {
  type AgentKey,
  type KeyStore,
  agentKeysSupported,
  forgetAgentKey,
  indexedDbKeys,
  keepAgentKey,
  loadAgentKey,
  newAgentKey,
} from "./agent-key"
import { forgetKey, loadKey, saveKey } from "./keystore"
import { POLL_MS } from "./market-data"
import { useNow } from "./now"
import { node } from "./queries"
import { receiptText } from "./reasons"
import { useTrust } from "./trust"
import { PAUSED } from "./verification"
import type { Connected, Connector, SignOptions } from "./wallets/types"

/** A transaction the node no longer knows this long after admission is lost. */
export const LOST_AFTER_MS = 20_000

/** An agent this close to its expiry is approved again (D-215). */
export const RENEW_BEFORE_MS = 24n * 60n * 60n * 1000n

/** How long a wallet action may take to commit before the app stops waiting. */
export const COMMIT_WAIT_MS = 60_000

/** The connected wallet, remembered across visits. */
export interface Session {
  readonly connectorId: string
  readonly connectorName: string
  readonly scheme: "ethereum" | "solana"
  /** The wallet's address, hex. */
  readonly address: string
  /** As the wallet shows it. */
  readonly label: string
  /** The wallet account's ID, hex (D-209). */
  readonly account: string
}

export type AgentStatus =
  | { readonly kind: "loading" }
  /** No Ed25519 in this browser's WebCrypto: wallets can't trade here. */
  | { readonly kind: "unsupported" }
  | {
      readonly kind: "none"
      readonly why: "no-key" | "not-approved" | "expired"
    }
  | {
      readonly kind: "ready"
      readonly record: AgentView
      /** Within `RENEW_BEFORE_MS` of its expiry. */
      readonly expiring: boolean
    }

export interface Wallet {
  /** `undefined` while loading. */
  readonly mode: "wallet" | "key" | undefined
  /** `undefined` while the stored key loads; `null` without a key or wallet. */
  readonly account: string | null | undefined
  readonly context: ProtocolContext | undefined
  readonly contextError: Error | null
  /** Newest first. */
  readonly entries: readonly Entry<Action[]>[]
  /** Why orders can't be sent now, or `null`. */
  readonly blocked: string | null
  // The devnet key (D-181).
  create(): Promise<void>
  import(file: unknown, passphrase: string): Promise<void>
  export(passphrase: string): Promise<string>
  forget(): Promise<void>
  // A wallet (D-215).
  readonly session: Session | null
  /** The wallet answered this visit, so it can sign now. */
  readonly connected: boolean
  readonly agent: AgentStatus
  /** This browser's agent key for the account, hex, if it has one. */
  readonly agentKey: string | null
  connect(connector: Connector): Promise<void>
  disconnect(): Promise<void>
  approve(name: string, options?: SignOptions): Promise<void>
  revoke(agent: string, options?: SignOptions): Promise<void>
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

const SESSION = "sagittarius.wallet"

export function readSession(): Session | null {
  try {
    const raw = localStorage.getItem(SESSION)
    if (!raw) return null
    const s = JSON.parse(raw) as Partial<Session>
    const hex = (v: unknown) => typeof v === "string" && /^[0-9a-f]+$/.test(v)
    if (
      typeof s.connectorId !== "string" ||
      typeof s.connectorName !== "string" ||
      (s.scheme !== "ethereum" && s.scheme !== "solana") ||
      !hex(s.address) ||
      typeof s.label !== "string" ||
      !hex(s.account) ||
      s.account?.length !== 64
    )
      return null
    return s as Session
  } catch {
    return null
  }
}

/** The remembered session as an external store: read once, then as written. */
const sessions = {
  current: undefined as Session | null | undefined,
  listeners: new Set<() => void>(),
  subscribe(listener: () => void) {
    sessions.listeners.add(listener)
    return () => sessions.listeners.delete(listener)
  },
  snapshot(): Session | null {
    if (sessions.current === undefined) sessions.current = readSession()
    return sessions.current
  },
  /** Not known on the server: rendered as loading, then read in the browser. */
  serverSnapshot: (): Session | null | undefined => undefined,
}

function writeSession(session: Session | null) {
  try {
    if (session) localStorage.setItem(SESSION, JSON.stringify(session))
    else localStorage.removeItem(SESSION)
  } catch {
    // Not remembered: the trader connects again next visit.
  }
  sessions.current = session
  sessions.listeners.forEach((l) => l())
}


/** The agent's state from this browser's key and the account's agents. */
export function agentStatus(
  supported: boolean | undefined,
  key: AgentKey | null | undefined,
  agents: readonly AgentView[] | undefined,
  now: bigint
): AgentStatus {
  if (supported === false) return { kind: "unsupported" }
  if (supported === undefined || key === undefined) return { kind: "loading" }
  if (key === null) return { kind: "none", why: "no-key" }
  if (agents === undefined) return { kind: "loading" }
  const record = agents.find((a) => a.key === toHex(key.publicKey))
  if (!record) return { kind: "none", why: "not-approved" }
  if (record.expiresAt <= now) return { kind: "none", why: "expired" }
  return {
    kind: "ready",
    record,
    expiring: record.expiresAt - now <= RENEW_BEFORE_MS,
  }
}

/**
 * Whether approving `key` would make more than `MAX_AGENTS` live agents
 * (D-212): renewing a live key does not add one.
 */
export function tooManyAgents(
  agents: readonly AgentView[],
  key: string,
  now: bigint
): boolean {
  return (
    agents.filter((a) => a.expiresAt > now && a.key !== key).length >=
    MAX_AGENTS
  )
}

/** Why `actions` can't be queued now, or `null` (D-199, D-212). */
export function cannotSend(
  paused: boolean,
  blocked: string | null,
  mode: "wallet" | "key" | undefined,
  actions: readonly Action[]
): string | null {
  if (paused) return PAUSED
  if (blocked) return blocked
  if (mode === "wallet" && !agentMaySend(actions))
    return "an agent key places and cancels orders only"
  return null
}

/** Waits for a wallet action's receipt on the node. */
async function receiptOf(id: string): Promise<Receipt> {
  const deadline = Date.now() + COMMIT_WAIT_MS
  for (;;) {
    try {
      const status = await node.transaction(id)
      if (status.status === "committed") return status.receipt
    } catch {
      // The next look asks again.
    }
    if (Date.now() > deadline)
      throw new Error(
        "the wallet action did not commit in time; look again in a moment"
      )
    await new Promise((r) => setTimeout(r, POLL_MS))
  }
}

export function WalletProvider({
  children,
  keys = indexedDbKeys,
}: {
  children: React.ReactNode
  /** Where agent keys are kept: IndexedDB, unless a test says otherwise. */
  keys?: KeyStore
}) {
  const [secret, setSecret] = useState<Uint8Array | null | undefined>(undefined)
  const session = useSyncExternalStore<Session | null | undefined>(
    sessions.subscribe,
    sessions.snapshot,
    sessions.serverSnapshot
  )
  // The agent key loaded, with the account it was loaded for.
  const [loaded, setLoaded] = useState<{
    account: string
    key: AgentKey | null
  }>()
  const [supported, setSupported] = useState<boolean | undefined>(undefined)
  const live = useRef<Connected | null>(null)
  const [connected, setConnected] = useState(false)
  // D-199: nothing is signed while a caught lie waits for the trader.
  const { paused } = useTrust()
  // The sequencer lives in a ref; its entries reach React as a snapshot.
  const sequencer = useRef(new Sequencer<Action[]>())
  const [entries, setEntries] = useState<readonly Entry<Action[]>[]>([])
  const admittedAt = useRef(new Map<number, number>())
  const busy = useRef(false)
  /** The approval the agent signs under, read with its nonce. */
  const approval = useRef<bigint | undefined>(undefined)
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

  const restart = useCallback(() => {
    sequencer.current = new Sequencer<Action[]>()
    admittedAt.current.clear()
    approval.current = undefined
    setEntries([])
  }, [])

  useEffect(() => {
    loadKey().then(
      (k) => setSecret(k ?? null),
      () => setSecret(null)
    )
    agentKeysSupported().then(setSupported, () => setSupported(false))
  }, [])

  const mode =
    session === undefined ? undefined : session ? "wallet" : ("key" as const)
  const account =
    mode === undefined
      ? undefined
      : mode === "wallet"
        ? (session as Session).account
        : secret
          ? toHex(accountId(publicKeyOf(secret)))
          : secret

  // This browser's agent key for the wallet account.
  useEffect(() => {
    if (mode !== "wallet" || !account) return
    let current = true
    loadAgentKey(keys, account).then(
      (k) => current && setLoaded({ account, key: k ?? null }),
      () => current && setLoaded({ account, key: null })
    )
    return () => {
      current = false
    }
  }, [mode, account, keys])
  const agentKey =
    mode === "wallet" && loaded && loaded.account === account
      ? loaded.key
      : undefined
  const setAgentKey = useCallback(
    (key: AgentKey | null) =>
      setLoaded(
        session ? { account: session.account, key } : undefined
      ),
    [session]
  )

  const view = useAccount(mode === "wallet" ? account : null)
  const agents = view.data?.agents
  const now = useNow()
  const agent = useMemo(
    () => agentStatus(supported, agentKey, agents, now),
    [supported, agentKey, agents, now]
  )
  const agentHex = agentKey ? toHex(agentKey.publicKey) : null

  const adopt = useCallback(
    async (seed: Uint8Array | null) => {
      if (seed) await saveKey(seed)
      else await forgetKey()
      restart()
      setSecret(seed)
    },
    [restart]
  )

  const blocked: string | null =
    mode === undefined
      ? "Loading"
      : mode === "key"
        ? secret
          ? null
          : "Create or import a key, or connect a wallet, to trade"
        : agent.kind === "ready"
          ? null
          : agent.kind === "unsupported"
            ? "This browser can't hold an agent key (no Ed25519 in WebCrypto); use a devnet key"
            : agent.kind === "loading"
              ? "Loading"
              : "Approve an agent key for this browser on the account page to trade"

  /** Reads the nonce when needed, then signs and submits what is ready. */
  const pump = useCallback(async () => {
    if (!context || !account || busy.current || paused || blocked) return
    busy.current = true
    const s = sequencer.current
    try {
      for (let round = 0; round < 3; round++) {
        if (s.needsNonce()) {
          const v = await node.account(account)
          if (mode === "wallet") {
            const record = v.agents.find((a) => a.key === agentHex)
            if (!record) break
            approval.current = record.approval
            s.nonceIs(record.nonce)
          } else {
            s.nonceIs(v.nonce)
          }
        }
        const ready = s.take()
        if (ready.length === 0) break
        refresh()
        await Promise.all(
          ready.map(async ({ id, nonce, payload }) => {
            try {
              const body = encodeBody(payload)
              const sent =
                mode === "wallet"
                  ? await node.submitEntry(
                      agentTransactionEntry(
                        await signAgentTransactionWith(
                          context,
                          (agentKey as AgentKey).signer,
                          fromHex(account),
                          approval.current as bigint,
                          nonce,
                          body
                        )
                      )
                    )
                  : await node.submit(
                      signTransaction(context, secret as Uint8Array, nonce, body)
                    )
              s.submitted(id, sent.id)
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
  }, [
    secret,
    context,
    account,
    mode,
    agentKey,
    agentHex,
    blocked,
    refresh,
    paused,
  ])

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

  /** Has the connected wallet sign `op`, submits it and waits for its receipt. */
  const walletAction = useCallback(
    async (
      op: Parameters<Connected["sign"]>[2],
      options: SignOptions | undefined
    ): Promise<Receipt> => {
      if (paused) throw new Error(PAUSED)
      if (!context) throw new Error("the chain's context is not loaded yet")
      const wallet = live.current
      if (!wallet || !session)
        throw new Error("connect the wallet again to sign")
      const { nonce } = await node.account(session.account)
      const action = await wallet.sign(context, nonce, op, options)
      const { id } = await node.submitEntry(walletActionEntry(action))
      return receiptOf(id)
    },
    [paused, context, session]
  )

  const value = useMemo<Wallet>(
    () => ({
      mode,
      account,
      context,
      contextError: chain.error,
      entries,
      blocked,
      create: () => adopt(generateSecretKey()),
      import: async (file, passphrase) =>
        adopt(await decryptKey(file, passphrase)),
      export: async (passphrase) => {
        if (!secret) throw new Error("no key to export")
        return JSON.stringify(await encryptKey(secret, passphrase), null, 2)
      },
      forget: () => adopt(null),
      session: session ?? null,
      connected,
      agent,
      agentKey: agentHex,
      connect: async (connector) => {
        const wallet = await connector.connect()
        const next: Session = {
          connectorId: connector.id,
          connectorName: connector.name,
          scheme: wallet.owner.scheme,
          address: toHex(wallet.owner.address),
          label: wallet.label,
          account: toHex(walletAccountId(wallet.owner)),
        }
        live.current = wallet
        setConnected(true)
        if (next.account !== session?.account) restart()
        writeSession(next)
      },
      disconnect: async () => {
        // The agent key stays: connecting the same wallet again trades at once.
        live.current = null
        setConnected(false)
        restart()
        writeSession(null)
      },
      approve: async (name, options) => {
        if (!session) throw new Error("connect a wallet first")
        if (!validAgentName(name))
          throw new Error(
            "a name is 1 to 32 letters, digits, spaces, dots, dashes or underscores"
          )
        const { agents } = await node.account(session.account)
        const now = BigInt(Date.now())
        // Renewing keeps this browser's key; otherwise a new one.
        const fresh = agentKey ? undefined : await newAgentKey()
        const key = agentKey?.publicKey ?? (fresh as { publicKey: Uint8Array }).publicKey
        if (tooManyAgents(agents, toHex(key), now)) {
          throw new Error(
            `the account has ${MAX_AGENTS} agents already: revoke one first`
          )
        }
        const receipt = await walletAction(
          { kind: "approve", agent: key, name },
          options
        )
        if (receipt.kind !== "wallet" || receipt.outcome !== "approved") {
          throw new Error(`not approved: ${receiptText(receipt)}`)
        }
        if (fresh) setAgentKey(await keepAgentKey(keys, session.account, fresh))
        restart()
        await queryClient.invalidateQueries({
          queryKey: ["account", session.account],
        })
      },
      revoke: async (agent, options) => {
        if (!session) throw new Error("connect a wallet first")
        const receipt = await walletAction(
          { kind: "revoke", agent: fromHex(agent) },
          options
        )
        if (receipt.kind !== "wallet" || receipt.outcome !== "revoked") {
          throw new Error(`not revoked: ${receiptText(receipt)}`)
        }
        if (agent === agentHex) {
          await forgetAgentKey(keys, session.account)
          setAgentKey(null)
          restart()
        }
        await queryClient.invalidateQueries({
          queryKey: ["account", session.account],
        })
      },
      fund: async () => {
        if (!account) throw new Error("no account")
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
        const refusal = cannotSend(paused, blocked, mode, actions)
        if (refusal) throw new Error(refusal)
        sequencer.current.add(actions)
        refresh()
        void pump()
      },
    }),
    [
      mode,
      account,
      context,
      chain.error,
      entries,
      blocked,
      secret,
      session,
      connected,
      agent,
      agentKey,
      agentHex,
      setAgentKey,
      keys,
      adopt,
      restart,
      walletAction,
      queryClient,
      pump,
      refresh,
      paused,
    ]
  )

  return (
    <WalletContext.Provider value={value}>{children}</WalletContext.Provider>
  )
}
