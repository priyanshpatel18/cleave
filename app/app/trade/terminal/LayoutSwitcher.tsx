"use client";

import { usePathname } from "next/navigation";
import { cn } from "@/lib/utils";
import { LAYOUTS, setLayout, useLayout } from "./useLayout";

// Navbar control for the terminal panel layout. Only shown on the trader
// surface (/markets) since that is where the panels live.
export function LayoutSwitcher() {
  const pathname = usePathname();
  const layout = useLayout();

  if (pathname !== "/trade") return null;

  return (
    <div className="hidden lg:flex items-center space-x-3">
      {LAYOUTS.map((l) => (
        <button
          key={l.id}
          onClick={() => setLayout(l.id)}
          title={l.title}
          className={cn(
            "flex space-x-0.5 w-4 h-4 justify-center items-center hover:opacity-80 transition-opacity cursor-pointer",
            layout === l.id ? "opacity-100" : "opacity-40"
          )}
        >
          {l.bars.map((b, i) => (
            <div
              key={i}
              className={cn(
                "h-3",
                b === "p" ? "w-1.5 bg-primary" : "w-0.5 bg-muted-foreground"
              )}
            />
          ))}
        </button>
      ))}
    </div>
  );
}
