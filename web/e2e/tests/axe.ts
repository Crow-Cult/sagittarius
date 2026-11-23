/** axe's WCAG 2.0 and 2.1 A and AA rules (W1.6): any violation fails. */
import AxeBuilder from "@axe-core/playwright"
import type { Page } from "@playwright/test"

export const TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"]

/** Each violation on the page, with where and why. */
export async function scan(page: Page): Promise<string[]> {
  const result = await new AxeBuilder({ page }).withTags(TAGS).analyze()
  return result.violations.map(
    (v) =>
      `${v.id} (${v.impact}): ${v.help} at ` +
      v.nodes.map((n) => `${n.target.join(" ")}: ${n.failureSummary ?? ""}`).join("; ")
  )
}
