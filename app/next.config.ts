import type { NextConfig } from "next";
import path from "node:path";

const nextConfig: NextConfig = {
  // Hide the floating Next.js dev-tools "N" indicator (default bottom-left).
  // It reads as experimental/hacker-ish against the institutional aesthetic.
  devIndicators: false,
  turbopack: {
    root: path.join(__dirname, "..", ".."),
  },
};

export default nextConfig;
