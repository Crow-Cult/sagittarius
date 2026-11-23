import { MarketsTable } from "@/components/market/markets-table"

export default function Page() {
  return (
    <div className="space-y-4">
      <div>
        <h1 className="text-xl font-medium">Spot markets</h1>
        <p className="text-sm text-muted-foreground">
          Live from a Sagittarius devnet node, refreshed every half second.
        </p>
      </div>
      <MarketsTable />
    </div>
  )
}
