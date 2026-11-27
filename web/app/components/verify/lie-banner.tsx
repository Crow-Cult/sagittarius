"use client"

import { useState } from "react"

import { Button } from "@/components/ui/button"
import { useTrust } from "@/lib/trust"

/**
 * D-199: when the light client catches the node lying, say so, and keep
 * signing paused until the trader confirms they continue anyway.
 */
export function LieBanner() {
  const trust = useTrust()
  const [asking, setAsking] = useState(false)
  if (!trust.lie) return null
  return (
    <div
      role={trust.paused ? "alert" : "status"}
      className="border-b border-destructive/40 bg-destructive/10"
    >
      <div className="mx-auto flex max-w-[96rem] flex-wrap items-center gap-3 px-4 py-3 text-sm">
        <p className="min-w-0 flex-1">
          <strong>The node lied.</strong> {trust.lie.reason}.{" "}
          {trust.paused
            ? "Signing is paused: nothing is signed against its answers until you continue."
            : "You chose to continue: orders are signed against its answers."}
        </p>
        {trust.paused ? (
          asking ? (
            <span className="flex flex-wrap items-center gap-2">
              <span>Sign orders against a node that lied?</span>
              <Button size="sm" variant="destructive" onClick={trust.confirm}>
                Yes, continue
              </Button>
              <Button
                size="sm"
                variant="outline"
                onClick={() => setAsking(false)}
              >
                Not now
              </Button>
            </span>
          ) : (
            <Button size="sm" variant="outline" onClick={() => setAsking(true)}>
              Continue signing…
            </Button>
          )
        ) : null}
      </div>
    </div>
  )
}
