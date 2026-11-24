import type { Metadata } from "next"

import { AccountPanel } from "@/components/wallet/account-panel"

export const metadata: Metadata = { title: "Account" }

export default function AccountPage() {
  return (
    <div className="space-y-4">
      <h1 className="text-xl font-medium">Account</h1>
      <AccountPanel />
    </div>
  )
}
