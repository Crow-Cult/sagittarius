import Link from "next/link"

import { LieBanner } from "@/components/verify/lie-banner"
import { AccountBadge } from "@/components/wallet/account-badge"
import { VerifierProvider } from "@/lib/verifier"

/** The trading app: its header and page width (W2 moved it under /markets),
 * and the light client checking what the node shows (E8.6, D-199). */
export default function AppLayout({
  children,
}: Readonly<{
  children: React.ReactNode
}>) {
  return (
    <VerifierProvider>
      <header className="border-b">
        <nav className="mx-auto flex max-w-7xl items-center gap-6 px-4 py-3">
          <Link href="/" className="font-heading text-lg">
            Fathom
          </Link>
          <Link
            href="/markets"
            className="text-sm text-muted-foreground hover:text-foreground"
          >
            Markets
          </Link>
          <Link
            href="/account"
            className="text-sm text-muted-foreground hover:text-foreground"
          >
            Account
          </Link>
          <div className="ml-auto flex items-center gap-3">
            <span className="hidden text-xs text-muted-foreground sm:inline">
              Sagittarius devnet · press <kbd>d</kbd> to switch theme
            </span>
            <AccountBadge />
          </div>
        </nav>
      </header>
      <LieBanner />
      <main className="mx-auto max-w-7xl px-4 py-6">{children}</main>
    </VerifierProvider>
  )
}
