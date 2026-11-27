"use client"

/**
 * W4.7 (D-209, D-215): connect a wallet, approve this browser's agent key
 * once, see the account's agents with their marks, and revoke them.
 */
import { type AgentView, MAX_AGENTS } from "@sagittarius/sdk"
import { useState } from "react"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { useAccount } from "@/lib/account"
import { useTrust } from "@/lib/trust"
import { useNow } from "@/lib/now"
import { useAgentMark } from "@/lib/verifier"
import { useWallet } from "@/lib/wallet"
import type { Connector } from "@/lib/wallets/types"

import { VerifiedMark } from "../verify/verified-mark"

/** A name for this browser's agent: "Chrome on Linux", in D-212's safe characters. */
export function defaultAgentName(userAgent: string): string {
  const browser = /Firefox\//.test(userAgent)
    ? "Firefox"
    : /Edg\//.test(userAgent)
      ? "Edge"
      : /Chrome\//.test(userAgent)
        ? "Chrome"
        : /Safari\//.test(userAgent)
          ? "Safari"
          : "Browser"
  const os = /iPhone|iPad/.test(userAgent)
    ? "iOS"
    : /Android/.test(userAgent)
      ? "Android"
      : /Windows/.test(userAgent)
        ? "Windows"
        : /Mac OS X|Macintosh/.test(userAgent)
          ? "macOS"
          : /Linux/.test(userAgent)
            ? "Linux"
            : undefined
  return os ? `${browser} on ${os}` : browser
}

function useAction() {
  const [busy, setBusy] = useState<string | null>(null)
  const [message, setMessage] = useState<{
    text: string
    error?: boolean
  } | null>(null)
  async function act(label: string, what: () => Promise<string | void>) {
    setBusy(label)
    setMessage(null)
    try {
      const text = await what()
      if (text) setMessage({ text })
    } catch (error) {
      setMessage({
        text: error instanceof Error ? error.message : String(error),
        error: true,
      })
    } finally {
      setBusy(null)
    }
  }
  return { busy, message, act }
}

function Message({ text, error }: { text: string; error?: boolean }) {
  return (
    <p
      role={error ? "alert" : "status"}
      className={
        error ? "text-sm text-destructive" : "text-sm text-muted-foreground"
      }
    >
      {text}
    </p>
  )
}

function WalletIcon({ connector }: { connector: Connector }) {
  return connector.icon ? (
    // eslint-disable-next-line @next/next/no-img-element -- a data: URI the wallet announced
    <img src={connector.icon} alt="" className="size-4" />
  ) : null
}

function Wallets({ connectors }: { connectors: readonly Connector[] }) {
  const wallet = useWallet()
  const { busy, message, act } = useAction()
  if (connectors.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        No wallet found in this browser. Install an Ethereum or Solana wallet,
        or use a devnet key below.
      </p>
    )
  }
  return (
    <div className="space-y-2">
      <ul className="flex flex-wrap gap-2" aria-label="Wallets">
        {connectors.map((c) => (
          <li key={c.id}>
            <Button
              size="sm"
              variant="outline"
              disabled={busy !== null}
              onClick={() =>
                act(c.id, async () => {
                  await wallet.connect(c)
                })
              }
            >
              <WalletIcon connector={c} />
              Connect {c.name}
              <span className="text-xs text-muted-foreground">
                {c.scheme === "ethereum" ? "Ethereum" : "Solana"}
              </span>
            </Button>
          </li>
        ))}
      </ul>
      {message ? <Message {...message} /> : null}
    </div>
  )
}

function expiry(ms: bigint): string {
  return new Date(Number(ms)).toLocaleString()
}

function AgentRow({
  agent,
  mine,
  canSign,
  revoke,
  busy,
  now,
}: {
  agent: AgentView
  now: bigint
  mine: boolean
  canSign: boolean
  revoke: () => void
  busy: boolean
}) {
  const mark = useAgentMark(agent)
  const expired = agent.expiresAt <= now
  return (
    <tr>
      <td className="py-1">
        <VerifiedMark mark={mark} />
      </td>
      <td className="py-1">
        {agent.name}{" "}
        {mine ? <Badge variant="secondary">This browser</Badge> : null}
      </td>
      <td className="py-1 font-mono text-xs text-muted-foreground">
        {agent.key.slice(0, 8)}…
      </td>
      <td className="py-1 text-xs text-muted-foreground">
        {expired ? "Expired" : `Until ${expiry(agent.expiresAt)}`}
      </td>
      <td className="py-1 text-right">
        <Button
          size="sm"
          variant="ghost"
          disabled={!canSign || busy}
          title={canSign ? undefined : "Connect the wallet to sign"}
          onClick={revoke}
          aria-label={`Revoke ${agent.name}`}
        >
          Revoke
        </Button>
      </td>
    </tr>
  )
}

function Agents() {
  const wallet = useWallet()
  const trust = useTrust()
  const info = useAccount(wallet.account)
  const [name, setName] = useState(() =>
    typeof navigator === "undefined"
      ? "Browser"
      : defaultAgentName(navigator.userAgent)
  )
  const [ledger, setLedger] = useState(false)
  const { busy, message, act } = useAction()
  const now = useNow()
  const session = wallet.session
  if (!session) return null
  const canSign = wallet.connected && !trust.paused
  const agents = info.data?.agents ?? []
  const live = agents.filter((a) => a.expiresAt > now)
  const status = wallet.agent
  const needsApproval =
    status.kind === "none" || (status.kind === "ready" && status.expiring)
  const full =
    status.kind === "none" &&
    live.filter((a) => a.key !== wallet.agentKey).length >= MAX_AGENTS

  return (
    <div className="space-y-3">
      <p className="text-sm" role="status" aria-label="Agent key">
        {status.kind === "loading"
          ? "Looking for this browser's agent key…"
          : status.kind === "unsupported"
            ? "This browser can't hold an agent key (no Ed25519 in WebCrypto). Use a devnet key instead."
            : status.kind === "ready"
              ? status.expiring
                ? `This browser's agent key expires ${expiry(status.record.expiresAt)}: approve it again to keep trading.`
                : "This browser's agent key is approved: orders are signed here without asking the wallet."
              : status.why === "expired"
                ? "This browser's agent key expired: approve it again to trade."
                : "Approve an agent key for this browser once to trade. It can place and cancel orders for 30 days; it cannot move funds."}
      </p>
      {session.scheme === "solana" ? (
        <label className="flex items-center gap-2 text-sm">
          <input
            type="checkbox"
            checked={ledger}
            onChange={(e) => setLedger(e.target.checked)}
          />
          Signing with a Ledger? (approvals and revocations in the off-chain
          message format)
        </label>
      ) : null}
      {needsApproval ? (
        <form
          className="space-y-2"
          onSubmit={(e) => {
            e.preventDefault()
            void act("approve", async () => {
              await wallet.approve(name, { ledger })
              return "Approved: this browser trades for the wallet account now."
            })
          }}
        >
          <div className="grid gap-1.5 sm:max-w-sm">
            <Label htmlFor="agent-name">Name of this browser&apos;s key</Label>
            <Input
              id="agent-name"
              value={name}
              maxLength={32}
              onChange={(e) => setName(e.target.value)}
            />
          </div>
          <Button
            type="submit"
            size="sm"
            disabled={!canSign || busy !== null || full}
            title={canSign ? undefined : "Connect the wallet to sign"}
          >
            {busy === "approve"
              ? "Waiting for the wallet and the chain…"
              : status.kind === "ready" || status.why === "expired"
                ? "Approve again"
                : "Approve agent key"}
          </Button>
          {full ? (
            <Message
              error
              text={`The account has ${MAX_AGENTS} agents already: revoke one first.`}
            />
          ) : null}
        </form>
      ) : null}
      {agents.length > 0 ? (
        <table className="w-full text-sm" aria-label="Agents">
          <thead>
            <tr className="text-xs text-muted-foreground">
              <th className="w-5 pb-1">
                <span className="sr-only">Verified</span>
              </th>
              <th className="pb-1 text-left font-medium">Name</th>
              <th className="pb-1 text-left font-medium">Key</th>
              <th className="pb-1 text-left font-medium">Expiry</th>
              <th className="pb-1">
                <span className="sr-only">Revoke</span>
              </th>
            </tr>
          </thead>
          <tbody>
            {agents.map((a) => (
              <AgentRow
                key={a.key}
                agent={a}
                now={now}
                mine={a.key === wallet.agentKey}
                canSign={canSign}
                busy={busy !== null}
                revoke={() =>
                  act(`revoke:${a.key}`, async () => {
                    await wallet.revoke(a.key, { ledger })
                    return `Revoked ${a.name}.`
                  })
                }
              />
            ))}
          </tbody>
        </table>
      ) : null}
      {message ? <Message {...message} /> : null}
    </div>
  )
}

export function ConnectPanel({
  connectors,
}: {
  connectors: readonly Connector[]
}) {
  const wallet = useWallet()
  const { busy, message, act } = useAction()
  const session = wallet.session
  const again = session
    ? connectors.find((c) => c.id === session.connectorId)
    : undefined
  return (
    <Card>
      <CardHeader>
        <div className="space-y-1">
          <CardTitle>Wallet</CardTitle>
          <CardDescription>
            Your Ethereum or Solana wallet owns the account. It approves an
            agent key kept in this browser, which can&apos;t be copied out of
            it, and that key signs your orders.
          </CardDescription>
        </div>
      </CardHeader>
      <CardContent className="space-y-4">
        {session ? (
          <>
            <div className="space-y-1">
              <Label>
                {session.connectorName} ·{" "}
                {session.scheme === "ethereum" ? "Ethereum" : "Solana"}
              </Label>
              <p className="font-mono text-xs break-all" aria-label="Wallet address">
                {session.label}
              </p>
              <p className="font-mono text-xs break-all text-muted-foreground">
                Account {session.account}
              </p>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              {!wallet.connected ? (
                <Button
                  size="sm"
                  disabled={!again || busy !== null}
                  title={
                    again
                      ? undefined
                      : `${session.connectorName} is not in this browser`
                  }
                  onClick={() =>
                    again &&
                    act("reconnect", async () => {
                      await wallet.connect(again)
                    })
                  }
                >
                  Reconnect {session.connectorName} to sign
                </Button>
              ) : null}
              <Button
                size="sm"
                variant="outline"
                disabled={busy !== null}
                onClick={() =>
                  act("disconnect", async () => {
                    await wallet.disconnect()
                  })
                }
              >
                Disconnect
              </Button>
            </div>
            {message ? <Message {...message} /> : null}
            <Agents />
          </>
        ) : (
          <Wallets connectors={connectors} />
        )}
      </CardContent>
    </Card>
  )
}
