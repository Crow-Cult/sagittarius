"use client"

import { QueryClient, QueryClientProvider } from "@tanstack/react-query"
import { useState } from "react"

import { TrustProvider } from "@/lib/trust"
import { WalletProvider } from "@/lib/wallet"

export function Providers({ children }: { children: React.ReactNode }) {
  // One client per browser session; created in state so a re-render keeps it.
  const [client] = useState(() => new QueryClient())
  return (
    <QueryClientProvider client={client}>
      {/* D-199: the wallet pauses signing while a caught lie waits. */}
      <TrustProvider>
        <WalletProvider>{children}</WalletProvider>
      </TrustProvider>
    </QueryClientProvider>
  )
}
