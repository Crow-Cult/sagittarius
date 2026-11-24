import { defineConfig, globalIgnores } from "eslint/config"
import nextVitals from "eslint-config-next/core-web-vitals"
import nextTs from "eslint-config-next/typescript"

const eslintConfig = defineConfig([
  ...nextVitals,
  ...nextTs,
  // W2, D-200: the landing moves to its own site later. It may use the SDK,
  // React, Next.js, the shared UI kit (components/ui, lib/utils) and its own
  // folder, and nothing else of the app.
  {
    files: ["app/(landing)/**", "components/landing/**"],
    rules: {
      "no-restricted-imports": [
        "error",
        {
          patterns: [
            {
              group: [
                "@/app/*",
                "@/lib/*",
                "!@/lib/utils",
                "@/components/*",
                "!@/components/ui",
                "!@/components/landing",
                "@/test/*",
                "@/hooks/*",
              ],
              message:
                "The landing imports only the SDK, the UI kit and its own folder (D-200).",
            },
            {
              group: ["../*"],
              message: "The landing does not reach outside its folder (D-200).",
            },
          ],
        },
      ],
    },
  },
  // Override default ignores of eslint-config-next.
  globalIgnores([
    // Default ignores of eslint-config-next:
    ".next/**",
    "out/**",
    "build/**",
    "next-env.d.ts",
  ]),
])

export default eslintConfig
