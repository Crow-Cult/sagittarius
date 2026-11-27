"use client"

/** W4.7 (D-215): the wallets in this page, Ethereum (EIP-6963) and Solana (Wallet Standard). */
import { useEffect, useMemo, useState } from "react"

import { watchEthereum } from "./ethereum"
import { watchSolana } from "./solana"
import type { Connector } from "./types"

export function useConnectors(): readonly Connector[] {
  const [ethereum, setEthereum] = useState<Connector[]>([])
  const [solana, setSolana] = useState<Connector[]>([])
  useEffect(() => {
    const offs = [watchEthereum(window, setEthereum), watchSolana(setSolana)]
    return () => offs.forEach((off) => off())
  }, [])
  return useMemo(() => [...ethereum, ...solana], [ethereum, solana])
}
