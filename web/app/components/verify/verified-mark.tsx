import { CircleDashed, ShieldCheck, ShieldX } from "lucide-react"

import { type Mark, markText } from "@/lib/verification"
import { cn } from "@/lib/utils"

/**
 * D-199's mark beside a value: unverified (the node's latest word),
 * verified at a height, or refused. Read as words by screen readers and
 * shown as words on hover.
 */
export function VerifiedMark({
  mark,
  className,
}: {
  mark: Mark
  className?: string
}) {
  const text = markText(mark)
  const Icon =
    mark.kind === "verified"
      ? ShieldCheck
      : mark.kind === "refused"
        ? ShieldX
        : CircleDashed
  return (
    <span
      role="img"
      aria-label={text}
      title={text}
      data-mark={mark.kind}
      className={cn(
        "inline-flex shrink-0 align-[-2px]",
        mark.kind === "verified" && "text-emerald-600 dark:text-emerald-400",
        mark.kind === "refused" && "text-destructive",
        mark.kind === "unverified" && "text-muted-foreground",
        className
      )}
    >
      <Icon aria-hidden="true" className="size-3.5" />
    </span>
  )
}

/** The node's word: what the light client does not prove (D-197). */
export function NodesWord() {
  return (
    <span
      className="text-xs text-muted-foreground"
      title="Served by the node and not proven: only your balances, nonce and orders are verified (D-197)"
    >
      The node&apos;s word
    </span>
  )
}
