import { Geist, Geist_Mono, Playfair_Display } from "next/font/google"

import type { Metadata } from "next"
import Link from "next/link"

import "./globals.css"
import { ThemeProvider } from "@/components/theme-provider"
import { cn } from "@/lib/utils"

import { AccountBadge } from "@/components/wallet/account-badge"

import { Providers } from "./providers"

export const metadata: Metadata = {
  title: "Sagittarius",
  description: "A spot exchange on the Sagittarius devnet",
}

const playfairDisplayHeading = Playfair_Display({
  subsets: ["latin"],
  variable: "--font-heading",
})

const geist = Geist({ subsets: ["latin"], variable: "--font-sans" })

const fontMono = Geist_Mono({
  subsets: ["latin"],
  variable: "--font-mono",
})

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode
}>) {
  return (
    <html
      lang="en"
      suppressHydrationWarning
      className={cn(
        "antialiased",
        fontMono.variable,
        "font-sans",
        geist.variable,
        playfairDisplayHeading.variable
      )}
    >
      <body>
        <ThemeProvider>
          <Providers>
            <header className="border-b">
              <nav className="mx-auto flex max-w-7xl items-center gap-6 px-4 py-3">
                <Link href="/" className="font-heading text-lg">
                  Sagittarius
                </Link>
                <Link
                  href="/"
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
                    devnet · press <kbd>d</kbd> for dark mode
                  </span>
                  <AccountBadge />
                </div>
              </nav>
            </header>
            <main className="mx-auto max-w-7xl px-4 py-6">{children}</main>
          </Providers>
        </ThemeProvider>
      </body>
    </html>
  )
}
