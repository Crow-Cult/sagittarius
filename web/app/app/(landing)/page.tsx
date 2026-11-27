import type { Metadata } from "next"
import Link from "next/link"

import { Button } from "@/components/ui/button"

import { FinalityFlow } from "@/components/landing/finality-flow"
import { HeroFibers } from "@/components/landing/hero-fibers"
import { GITHUB_URL } from "@/components/landing/links"
import { LiveStrip } from "@/components/landing/live-strip"
import TextType from "@/components/landing/text-type"

export const metadata: Metadata = {
  title: { absolute: "Fathom · a spot exchange on the Sagittarius network" },
  description:
    "Trade on an order book you can check. Your key stays in your browser, and every screen shows how far the validators have confirmed what you see.",
}

/** What a trader can check today, in the brand's voice (D-201). */
const CHECKS = [
  {
    title: "Your key stays with you",
    text: "Fathom makes your key in the browser and keeps it there. Export it, encrypted, whenever you like.",
  },
  {
    title: "How final is this?",
    text: "Every view shows the height it reflects and the highest height the validators have certified.",
  },
  {
    title: "What happened to my order?",
    text: "Each order returns a receipt: what filled, what rests, and why anything was refused.",
  },
  {
    title: "Cancel, then quote",
    text: "Within a block, cancellations run before new orders, so the funds they release are there for the replacement quote.",
  },
]

/** True today, on the devnet; the direction is said as a direction. */
const TODAY = [
  "No identity documents to start: make a key, take devnet funds, trade.",
  "Trades are public on the chain, under an account that is a key, not a name.",
  "This is a devnet: its assets are for testing and have no value.",
  "Privacy and access without identity documents are where we are heading, built in the open.",
]

const EVIDENCE = [
  {
    title: "Model-checked protocol",
    text: "The consensus rules and the hand-over between validator sets are checked with TLA+.",
  },
  {
    title: "An adversarial simulator",
    text: "Crashes, partitions and validators that lie are replayed from a seed, and safety is checked after every event.",
  },
  {
    title: "Independent vectors",
    text: "Every signed and hashed encoding matches a second implementation, written separately in Python.",
  },
  {
    title: "Written decisions",
    text: "Every design decision is a written record with its reasons, and the records are checked on every change.",
  },
  {
    title: "Real browsers, real validators",
    text: "On every change, two browsers trade on a four-validator network, and a validator restarts mid-order.",
  },
]

const ROADMAP = [
  {
    when: "Now",
    title: "A working exchange on its own chain",
    text: "Consensus, an order book, live validator changes, and Fathom on the devnet.",
  },
  {
    when: "Next",
    title: "Your browser checks for itself",
    text: "Balances and orders verified in the browser against state the validators signed (M8).",
  },
  {
    when: "Alongside",
    title: "A public testnet",
    text: "Validators across regions, open to anyone through Fathom (T1).",
  },
]

function Section({
  id,
  title,
  lead,
  children,
}: {
  id: string
  title: string
  lead?: string
  children: React.ReactNode
}) {
  return (
    <section
      id={id}
      aria-labelledby={`${id}-title`}
      className="mx-auto max-w-6xl scroll-mt-8 px-4 py-16 sm:px-6"
    >
      <h2 id={`${id}-title`} className="font-heading text-3xl">
        {title}
      </h2>
      {lead ? (
        <p className="mt-3 max-w-2xl text-muted-foreground">{lead}</p>
      ) : null}
      <div className="mt-10">{children}</div>
    </section>
  )
}

export default function LandingPage() {
  return (
    <>
      <div className="relative isolate min-h-[calc(100svh-4.25rem)] overflow-hidden">
        <div
          aria-hidden="true"
          className="absolute inset-0 [mask-image:linear-gradient(to_bottom,black_0%,black_64%,transparent_92%)]"
        >
          <HeroFibers />
        </div>
        <div
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 bg-[linear-gradient(to_bottom,color-mix(in_oklab,var(--background)_78%,transparent),color-mix(in_oklab,var(--background)_42%,transparent)_46%,transparent_78%)] sm:bg-[linear-gradient(to_right,var(--background)_0%,color-mix(in_oklab,var(--background)_72%,transparent)_28%,transparent_62%)]"
        />
        <div
          aria-hidden="true"
          className="pointer-events-none absolute inset-x-0 -bottom-px h-1/2 bg-gradient-to-t from-background from-28% to-transparent"
        />
        <div className="relative mx-auto flex min-h-[calc(100svh-4.25rem)] max-w-6xl flex-col justify-center px-4 pt-16 pb-32 sm:px-6">
          <div className="max-w-4xl">
            <p className="text-sm text-primary">Sagittarius devnet</p>
            <TextType
              as="h1"
              text={["Keep your keys.", "Check every step."]}
              typingSpeed={100}
              pauseDuration={1500}
              deletingSpeed={50}
              deleteMode="backspace"
              typeEffect="fade"
              mistakes={0.2}
              cursorStyle="bar"
              cursorClassName="text-primary"
              cursorGlide
              showCursor
              className="mt-4 max-w-4xl font-heading text-[2.5rem] leading-[1.05] sm:text-7xl lg:text-8xl"
            />
            <p className="mt-6 max-w-2xl text-xl text-muted-foreground">
              Fathom is a spot exchange on Sagittarius, a Layer 1 network built
              for order books. Your key is made and kept in your browser, and
              every screen shows how far the validators have confirmed what you
              see.
            </p>
            <div className="mt-8 flex flex-wrap gap-3">
              <Button asChild size="default">
                <Link href="/markets">Open the app</Link>
              </Button>
              <Button asChild size="default" variant="outline">
                <a href={GITHUB_URL}>Read the code</a>
              </Button>
            </div>
            <p className="mt-4 text-sm text-muted-foreground">
              A devnet: assets are for testing and have no value.
            </p>
          </div>
        </div>
      </div>

      <div className="relative z-10 mx-auto max-w-6xl px-4 pt-4 sm:px-6">
        <LiveStrip />
      </div>

      <Section
        id="how"
        title="How a trade becomes final"
        lead="An order goes from your browser to a final, certified result in seven steps. Every screen in Fathom tells you which step its data has reached."
      >
        <FinalityFlow />
      </Section>

      <Section
        id="checks"
        title="What you can check"
        lead="Fathom explains what happened in plain words and shows you where to look, so the decision stays yours."
      >
        <ul className="grid gap-4 sm:grid-cols-2">
          {CHECKS.map((c) => (
            <li key={c.title} className="rounded-2xl border bg-card p-6">
              <h3 className="font-medium">{c.title}</h3>
              <p className="mt-2 text-sm text-muted-foreground">{c.text}</p>
            </li>
          ))}
        </ul>
      </Section>

      <Section id="today" title="What is true today">
        <ul className="max-w-3xl space-y-3">
          {TODAY.map((line) => (
            <li key={line} className="flex gap-3">
              <span
                aria-hidden="true"
                className="mt-2.5 size-1.5 shrink-0 rounded-full bg-primary"
              />
              <span>{line}</span>
            </li>
          ))}
        </ul>
      </Section>

      <Section
        id="evidence"
        title="Built to be checked"
        lead="Sagittarius is open source, and what this page says is tested, not promised."
      >
        <ul className="grid gap-x-8 gap-y-6 sm:grid-cols-2 lg:grid-cols-3">
          {EVIDENCE.map((e) => (
            <li key={e.title} className="border-l-2 border-primary pl-4">
              <h3 className="font-medium">{e.title}</h3>
              <p className="mt-1 text-sm text-muted-foreground">{e.text}</p>
            </li>
          ))}
        </ul>
      </Section>

      <Section id="roadmap" title="Where it is going">
        <ol className="grid gap-6 md:grid-cols-3">
          {ROADMAP.map((r) => (
            <li key={r.title} className="rounded-2xl border bg-card p-6">
              <p className="text-xs tracking-wide text-primary uppercase">
                {r.when}
              </p>
              <h3 className="mt-2 font-medium">{r.title}</h3>
              <p className="mt-2 text-sm text-muted-foreground">{r.text}</p>
            </li>
          ))}
        </ol>
      </Section>

      <section
        aria-labelledby="start-title"
        className="mx-auto max-w-6xl px-4 pb-20 sm:px-6"
      >
        <div className="rounded-2xl border bg-card p-8 text-center sm:p-12">
          <h2 id="start-title" className="font-heading text-3xl">
            Try it on the devnet
          </h2>
          <p className="mx-auto mt-3 max-w-xl text-muted-foreground">
            Make a key, take test funds from the faucet, and place your first
            order. It takes about a minute.
          </p>
          <Button asChild size="default" className="mt-6">
            <Link href="/markets">Open the app</Link>
          </Button>
        </div>
      </section>
    </>
  )
}
