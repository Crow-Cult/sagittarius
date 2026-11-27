"use client"

import { useEffect, useState } from "react"

/** The time now (ms), read again every `ms`: for agents' expiries, shown and checked (W4.7). */
export function useNow(ms = 30_000): bigint {
  const [now, setNow] = useState(() => BigInt(Date.now()))
  useEffect(() => {
    const timer = setInterval(() => setNow(BigInt(Date.now())), ms)
    return () => clearInterval(timer)
  }, [ms])
  return now
}
