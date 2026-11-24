import type { Side } from "@sagittarius/sdk"
import { cn } from "cn"

/** Buyer-initiated green, seller-initiated red, as on most exchanges. */
export function sideColor(side: Side): string {
  return side === "bid"
    ? "text-emerald-700 dark:text-emerald-400"
    : "text-red-700 dark:text-red-400"
}

export function Price({
  text,
  side,
  className,
}: {
  text: string
  side?: Side
  className?: string
}) {
  return (
    <span className={cn("tabular-nums", side && sideColor(side), className)}>
      {text}
    </span>
  )
}
