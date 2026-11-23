/** Shown when the node, or the app's proxy to it, does not answer. */
export function NodeError({ error }: { error: Error | null }) {
  if (!error) return null
  return (
    <div
      role="alert"
      className="rounded-lg border border-destructive/30 bg-destructive/10 px-3 py-2 text-sm text-destructive"
    >
      The node is not answering: {error.message}. Retrying every half second.
    </div>
  )
}
