import type { MetadataRoute } from "next";

const { appName, description } = {
  appName: "CLEAVE",
  description:
    "The first options venue on Solana where market makers can structurally exist. Cash-settled European options on SOL via MagicBlock Ephemeral Rollups.",
};

export default function manifest(): MetadataRoute.Manifest {
  return {
    name: appName,
    short_name: appName,
    description: description,
    start_url: "/",
    display: "standalone",
    background_color: "#fff",
    theme_color: "#fff",
    icons: [
      {
        src: "/favicon.ico",
        sizes: "any",
        type: "image/x-icon",
      },
    ],
  };
}
