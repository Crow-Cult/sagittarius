import type { Stamp as StampData } from "@sagittarius/sdk"

import { Badge } from "@/components/ui/badge"
import { uncertified } from "@/lib/market-data"

/** D-131: the height a view reflects and the highest certified height. */
export function Stamp({ stamp }: { stamp: StampData | undefined }) {
  if (!stamp) return null
  const behind = uncertified(stamp)
  return (
    <span className="flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground tabular-nums">
      <span className="whitespace-nowrap">
        height {stamp.height.toLocaleString()}
      </span>
      <Badge
        variant={behind === 0n ? "secondary" : "outline"}
        className="whitespace-nowrap"
        title={`State certified up to height ${stamp.certified.toLocaleString()} (D-131)`}
      >
        certified {stamp.certified.toLocaleString()}
        {behind > 0n ? ` (+${behind})` : ""}
      </Badge>
    </span>
  )
}
