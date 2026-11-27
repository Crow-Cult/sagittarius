"use client"

import { formatAmount } from "@sagittarius/sdk"
import { useState } from "react"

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
import { useMarkets } from "@/lib/queries"
import { useTrust } from "@/lib/trust"
import { useAccountMarks } from "@/lib/verifier"
import { useWallet } from "@/lib/wallet"
import { useConnectors } from "@/lib/wallets/discover"

import { Stamp } from "../market/stamp"
import { VerifiedMark } from "../verify/verified-mark"
import { ConnectPanel } from "./connect-panel"

function Message({ text, error }: { text: string | null; error?: boolean }) {
  if (!text) return null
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

function KeyActions() {
  const wallet = useWallet()
  const [passphrase, setPassphrase] = useState("")
  const [file, setFile] = useState<File | null>(null)
  const [message, setMessage] = useState<{
    text: string
    error?: boolean
  } | null>(null)
  const [busy, setBusy] = useState(false)

  async function act(what: () => Promise<string | void>) {
    setBusy(true)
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
      setBusy(false)
    }
  }

  const exportKey = () =>
    act(async () => {
      const json = await wallet.export(passphrase)
      const url = URL.createObjectURL(
        new Blob([json], { type: "application/json" })
      )
      const a = document.createElement("a")
      a.href = url
      a.download = `sagittarius-key-${(wallet.account ?? "").slice(0, 8)}.json`
      a.click()
      URL.revokeObjectURL(url)
      return "Exported. Keep the file and the passphrase: neither is stored anywhere else."
    })

  const importKey = () =>
    act(async () => {
      if (!file) throw new Error("choose a key file first")
      await wallet.import(JSON.parse(await file.text()), passphrase)
      return "Imported."
    })

  return (
    <div className="space-y-3">
      <div className="grid gap-1.5 sm:max-w-sm">
        <Label htmlFor="passphrase">Passphrase (for export and import)</Label>
        <Input
          id="passphrase"
          type="password"
          autoComplete="new-password"
          value={passphrase}
          onChange={(e) => setPassphrase(e.target.value)}
        />
      </div>
      <div className="flex flex-wrap items-center gap-2">
        {wallet.account ? (
          <Button
            size="sm"
            variant="outline"
            disabled={busy}
            onClick={exportKey}
          >
            Export encrypted key
          </Button>
        ) : (
          <Button
            size="sm"
            disabled={busy}
            onClick={() =>
              act(async () => {
                await wallet.create()
                return "A new key was made in this browser."
              })
            }
          >
            Create a key
          </Button>
        )}
        <Input
          aria-label="Key file to import"
          type="file"
          accept="application/json,.json"
          className="h-8 max-w-60 text-xs"
          onChange={(e) => setFile(e.target.files?.[0] ?? null)}
        />
        <Button
          size="sm"
          variant="outline"
          disabled={busy || !file}
          onClick={importKey}
        >
          Import
        </Button>
        {wallet.account ? (
          <Button
            size="sm"
            variant="destructive"
            disabled={busy}
            onClick={() =>
              act(async () => {
                if (
                  !window.confirm(
                    "Forget this key in this browser? Without an export it is gone."
                  )
                )
                  return
                await wallet.forget()
                return "Forgotten."
              })
            }
          >
            Forget key
          </Button>
        ) : null}
      </div>
      <Message text={message?.text ?? null} error={message?.error} />
    </div>
  )
}

function Balances({ account }: { account: string }) {
  const wallet = useWallet()
  const trust = useTrust()
  const info = useAccount(account)
  const marks = useAccountMarks(info.data)
  const markets = useMarkets()
  const [message, setMessage] = useState<{
    text: string
    error?: boolean
  } | null>(null)
  const [busy, setBusy] = useState(false)
  const assets = markets.data?.assets ?? []
  const fund = async () => {
    setBusy(true)
    try {
      const id = await wallet.fund()
      setMessage({
        text: `Devnet funds sent (transaction ${id.slice(0, 12)}…); they appear here once its block commits.`,
      })
    } catch (error) {
      setMessage({
        text: error instanceof Error ? error.message : String(error),
        error: true,
      })
    } finally {
      setBusy(false)
    }
  }
  return (
    <Card>
      <CardHeader>
        <CardTitle>Balances</CardTitle>
        <Stamp stamp={info.data} />
      </CardHeader>
      <CardContent className="space-y-3">
        <table className="w-full text-sm" aria-label="Balances">
          <thead>
            <tr className="text-xs text-muted-foreground">
              <th className="w-5 pb-1">
                <span className="sr-only">Verified</span>
              </th>
              <th className="pb-1 text-left font-medium">Asset</th>
              <th className="pb-1 text-right font-medium">Available</th>
              <th className="pb-1 text-right font-medium">In orders</th>
            </tr>
          </thead>
          <tbody>
            {assets.map((a) => {
              const b = info.data?.balances.find((x) => x.asset === a.id)
              return (
                <tr key={a.id}>
                  <td className="py-1">
                    <VerifiedMark
                      mark={marks.balances.get(a.id) ?? marks.other}
                    />
                  </td>
                  <td className="py-1">{a.symbol}</td>
                  <td className="py-1 text-right tabular-nums">
                    {formatAmount(b?.available ?? 0n, a)}
                  </td>
                  <td className="py-1 text-right text-muted-foreground tabular-nums">
                    {formatAmount(b?.locked ?? 0n, a)}
                  </td>
                </tr>
              )
            })}
          </tbody>
        </table>
        <div className="flex items-center gap-3">
          <Button
            size="sm"
            disabled={busy || trust.paused}
            title={trust.paused ? "Signing is paused" : undefined}
            onClick={fund}
          >
            Get devnet funds
          </Button>
          <span className="flex items-center gap-1 text-xs text-muted-foreground">
            <VerifiedMark mark={marks.nonce} />
            Nonce {info.data?.nonce.toString() ?? "–"} ·{" "}
            {info.data?.openOrders ?? 0} open orders
          </span>
        </div>
        <Message text={message?.text ?? null} error={message?.error} />
      </CardContent>
    </Card>
  )
}

/** The devnet key (D-181), second to wallets since W4.7 (D-216). */
function DevnetKey() {
  const wallet = useWallet()
  return (
    <Card>
      <CardHeader>
        <div className="space-y-1">
          <CardTitle>Devnet key</CardTitle>
          <CardDescription>
            Or trade with a devnet key, made and kept in this browser
            (IndexedDB) and never sent anywhere. Clearing this site&apos;s data
            loses it unless you export it.
          </CardDescription>
        </div>
      </CardHeader>
      <CardContent className="space-y-4">
        {wallet.account === undefined ? null : wallet.account === null ? (
          <p className="text-sm">No key in this browser yet.</p>
        ) : (
          <div className="space-y-1">
            <Label>Account</Label>
            <p className="font-mono text-xs break-all">{wallet.account}</p>
          </div>
        )}
        <KeyActions />
      </CardContent>
    </Card>
  )
}

export function AccountPanel() {
  const wallet = useWallet()
  const connectors = useConnectors()
  return (
    <div className="grid gap-4 lg:grid-cols-2">
      <div className="space-y-4">
        <ConnectPanel connectors={connectors} />
        {wallet.mode === "key" ? <DevnetKey /> : null}
      </div>
      {wallet.account ? <Balances account={wallet.account} /> : null}
    </div>
  )
}
