"use client"

import Link from "next/link"

import { useWallet } from "@/lib/wallet"

export function AccountBadge() {
  const { account, session } = useWallet()
  return (
    <Link
      href="/account"
      className="rounded-md border px-2 py-1 font-mono text-xs text-muted-foreground hover:text-foreground"
    >
      {account === undefined
        ? "…"
        : account === null
          ? "Connect"
          : session
            ? `${session.label.slice(0, 6)}…${session.label.slice(-4)}`
            : `${account.slice(0, 6)}…${account.slice(-4)}`}
    </Link>
  )
}
