import { notFound } from "next/navigation"

import { MarketView } from "@/components/market/market-view"

export default async function MarketPage({
  params,
}: {
  params: Promise<{ id: string }>
}) {
  const { id } = await params
  if (!/^(0|[1-9][0-9]{0,9})$/.test(id) || Number(id) > 0xffffffff) notFound()
  return <MarketView id={Number(id)} />
}
