"use client"

/**
 * D-199: whether the browser still trusts the node's answers. A lie the
 * light client catches (a proof that fails, or a value the certified root
 * contradicts) pauses signing until the trader confirms they continue; the
 * confirmation lasts for this page, and a lie about another value pauses
 * again (E8.6).
 */
import {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useState,
} from "react"

import {
  type Lie as CaughtLie,
  confirmedPast,
  newestLie,
  pausedBy,
} from "./verification"

export type { CaughtLie }

export interface Trust {
  /** The newest lie caught on this page, if any. */
  readonly lie: CaughtLie | null
  /** Signing is off: a lie was caught and the trader has not confirmed. */
  readonly paused: boolean
  report(lie: CaughtLie): void
  /** The trader continues anyway. */
  confirm(): void
}

const TrustContext = createContext<Trust | null>(null)

export function useTrust(): Trust {
  const t = useContext(TrustContext)
  if (!t) throw new Error("useTrust outside TrustProvider")
  return t
}

export { PAUSED } from "./verification"

export function TrustProvider({ children }: { children: React.ReactNode }) {
  const [lie, setLie] = useState<CaughtLie | null>(null)
  // Lies the trader has seen and continued past; the same one again does
  // not pause again.
  const [confirmed, setConfirmed] = useState<ReadonlySet<string>>(new Set())
  const report = useCallback((caught: CaughtLie) => {
    setLie((held) => newestLie(held, caught))
  }, [])
  const confirm = useCallback(() => {
    if (lie) setConfirmed((c) => confirmedPast(c, lie))
  }, [lie])
  const trust = useMemo<Trust>(
    () => ({
      lie,
      paused: pausedBy(lie, confirmed),
      report,
      confirm,
    }),
    [lie, confirmed, report, confirm]
  )
  return <TrustContext.Provider value={trust}>{children}</TrustContext.Provider>
}
