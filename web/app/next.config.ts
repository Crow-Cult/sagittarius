import type { NextConfig } from "next"

const nextConfig: NextConfig = {
  // D-191: the SDK is TypeScript source in the workspace.
  transpilePackages: ["@sagittarius/sdk"],
}

export default nextConfig
