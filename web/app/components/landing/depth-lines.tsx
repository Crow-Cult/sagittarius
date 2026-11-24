/** Depth contours behind the hero (W2): a fathom is a measure of depth, and
 * Deep Ocean & Ice is the palette (D-201). Decorative only. */
const LINES = 9

export function DepthLines() {
  return (
    <svg
      aria-hidden="true"
      focusable="false"
      className="pointer-events-none absolute inset-0 h-full w-full text-primary"
      viewBox="0 0 1200 600"
      preserveAspectRatio="xMidYMid slice"
    >
      <defs>
        <linearGradient id="depth-fade" x1="0" x2="1" y1="0" y2="0">
          <stop offset="0" stopColor="currentColor" stopOpacity="0" />
          <stop offset="0.55" stopColor="currentColor" stopOpacity="0.16" />
          <stop offset="1" stopColor="currentColor" stopOpacity="0.28" />
        </linearGradient>
      </defs>
      {Array.from({ length: LINES }, (_, i) => {
        const y = 140 + i * 48
        const a = 26 + i * 5
        return (
          <path
            key={i}
            d={`M0 ${y} C 260 ${y - a}, 420 ${y + a}, 640 ${y} S 1000 ${y - a}, 1200 ${y + a / 2}`}
            fill="none"
            stroke="url(#depth-fade)"
            strokeWidth={i % 3 === 0 ? 1.5 : 1}
          />
        )
      })}
    </svg>
  )
}
