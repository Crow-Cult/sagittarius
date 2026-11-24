/** "How a trade becomes final": the seven steps of docs/overview.md, drawn
 * as a line of numbered stops (W2). Two stops carry the heights the app
 * shows on every view (D-131). */
const STEPS: { title: string; text: string; shown?: string }[] = [
  {
    title: "Sign",
    text: "Your browser signs the order with your key. The key never leaves it.",
  },
  {
    title: "Admit",
    text: "A node checks the signature and the nonce, then shares the order with its peers.",
  },
  {
    title: "Propose",
    text: "The round's leader places the order in a block.",
  },
  {
    title: "Vote",
    text: "Validators check the block and vote; a quorum certifies it.",
  },
  {
    title: "Commit",
    text: "Once the next block is certified in the next round, the block is final and cannot be reversed.",
    shown: "the finalized height",
  },
  {
    title: "Execute",
    text: "Every node runs the order book on the block and writes your receipt.",
  },
  {
    title: "Certify",
    text: "Every tenth height, validators sign the resulting state, so anyone can check it.",
    shown: "the certified height",
  },
]

export function FinalityFlow() {
  return (
    <ol className="relative grid gap-6 lg:grid-cols-7 lg:gap-4">
      {STEPS.map((step, i) => (
        <li key={step.title} className="relative flex gap-4 lg:block">
          {/* The line between stops: down on narrow screens, across on wide. */}
          {i < STEPS.length - 1 ? (
            <span
              aria-hidden="true"
              className="absolute top-10 bottom-[-1.5rem] left-5 w-px bg-border lg:top-5 lg:right-[-1rem] lg:bottom-auto lg:left-10 lg:h-px lg:w-auto"
            />
          ) : null}
          <span
            aria-hidden="true"
            className="relative z-10 flex size-10 shrink-0 items-center justify-center rounded-full border border-primary bg-background font-mono text-sm text-primary"
          >
            {i + 1}
          </span>
          <div className="space-y-1 lg:mt-4">
            <h3 className="font-medium">{step.title}</h3>
            <p className="text-sm text-muted-foreground">{step.text}</p>
            {step.shown ? (
              <p className="text-xs text-primary">In Fathom: {step.shown}</p>
            ) : null}
          </div>
        </li>
      ))}
    </ol>
  )
}
