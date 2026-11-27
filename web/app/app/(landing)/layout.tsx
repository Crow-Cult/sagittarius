import Link from "next/link"

import { Button } from "@/components/ui/button"
import { Logo } from "@/components/ui/logo"

import { BottomBlur } from "@/components/landing/bottom-blur"
import { GITHUB_URL } from "@/components/landing/links"

/**
 * The landing's own frame (W2, D-200): no trading header, its own nav and
 * footer. Moving `app/(landing)` and `components/landing` out moves all of it.
 */
export default function LandingLayout({
  children,
}: Readonly<{
  children: React.ReactNode
}>) {
  return (
    <div className="flex min-h-svh flex-col">
      <a
        href="#main"
        className="sr-only focus:not-sr-only focus:absolute focus:top-3 focus:left-3 focus:z-50 focus:rounded-md focus:bg-primary focus:px-3 focus:py-2 focus:text-primary-foreground"
      >
        Skip to content
      </a>
      <header className="border-b">
        <nav
          aria-label="Main"
          className="mx-auto flex max-w-6xl items-center gap-6 px-4 py-4 sm:px-6"
        >
          <Link href="/" className="flex items-center gap-2">
            <Logo />
            <span className="font-heading text-2xl">Fathom</span>
          </Link>
          <div className="hidden items-center gap-5 text-sm text-muted-foreground md:flex">
            <a href="#how" className="hover:text-foreground">
              How it works
            </a>
            <a href="#checks" className="hover:text-foreground">
              What you can check
            </a>
            <a href="#roadmap" className="hover:text-foreground">
              Roadmap
            </a>
            <a href={GITHUB_URL} className="hover:text-foreground">
              GitHub
            </a>
          </div>
          <Button asChild size="default" className="ml-auto">
            <Link href="/markets">Open the app</Link>
          </Button>
        </nav>
      </header>
      <main id="main" className="flex-1">
        {children}
      </main>
      <BottomBlur />
      <footer className="border-t pb-32">
        <div className="mx-auto flex max-w-6xl flex-col gap-2 px-4 py-8 text-sm text-muted-foreground sm:px-6 md:flex-row md:justify-between">
          <p>
            Fathom is a spot exchange on the Sagittarius network.{" "}
            <a href={GITHUB_URL} className="underline hover:text-foreground">
              Open source on GitHub
            </a>
            .
          </p>
          <p>
            Devnet assets are for testing and have no value · press <kbd>d</kbd>{" "}
            to switch theme
          </p>
        </div>
      </footer>
    </div>
  )
}
