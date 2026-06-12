import { Metadata } from "next";

const { title, description, ogImage, baseURL, appName } = {
  title:
    "CLEAVE | On-chain Options on MagicBlock - Solana Options DEX",
  description:
    "The first options venue on Solana where market makers can structurally exist. Cash-settled European options on SOL with sub-50ms quote refresh, per-block IV surface, and 1ms blocks via MagicBlock Ephemeral Rollups.",
  baseURL: "https://cleave.markets",
  ogImage: "https://cleave.markets/open-graph.png",
  appName: "CLEAVE",
};

export const siteConfig: Metadata = {
  title,
  description,
  metadataBase: new URL(baseURL),
  openGraph: {
    title,
    description,
    images: [ogImage],
    url: baseURL,
  },
  twitter: {
    card: "summary_large_image",
    title,
    description,
    images: ogImage,
  },
  icons: {
    icon: [
      { rel: "icon", type: "image/x-icon", url: "/favicon.ico" },
      {
        rel: "icon",
        type: "image/png",
        sizes: "48x48",
        url: "/favicon-48x48.png",
      },
      { rel: "icon", type: "image/svg+xml", url: "/favicon.svg" },
    ],
    apple: "/apple-touch-icon.png",
  },
  applicationName: appName,
  alternates: {
    canonical: baseURL,
  },
  keywords: [
    "CLEAVE",
    "Solana Options",
    "On-chain Options",
    "MagicBlock",
    "Ephemeral Rollups",
    "SOL Options",
    "Options DEX",
    "DeFi Derivatives",
    "Pyth Lazer",
    "Cash-settled Options",
  ],
};
