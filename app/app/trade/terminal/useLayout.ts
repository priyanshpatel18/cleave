"use client";

import { useSyncExternalStore } from "react";
import { flushSync } from "react-dom";

// Shared terminal layout store. The switcher lives in the navbar (Header)
// while the panels render in TerminalView, so the active layout is held in a
// module-scoped external store both can read — same pattern as
// useActiveMarket(). Persisted to localStorage and animated via the View
// Transitions API when available.
export type Layout = 1 | 2 | 3 | 4;

const KEY = "cleave-layout";
const listeners = new Set<() => void>();
let current: Layout = 1;
let hydrated = false;

function subscribe(cb: () => void): () => void {
  if (!hydrated) {
    hydrated = true;
    try {
      const saved = parseInt(localStorage.getItem(KEY) ?? "", 10);
      if ([1, 2, 3, 4].includes(saved)) current = saved as Layout;
    } catch {
      /* ignore */
    }
  }
  listeners.add(cb);
  return () => {
    listeners.delete(cb);
  };
}

function getSnapshot(): Layout {
  return current;
}

function getServerSnapshot(): Layout {
  return 1;
}

export function setLayout(next: Layout) {
  if (next === current) return;
  const update = () => {
    current = next;
    try {
      localStorage.setItem(KEY, String(next));
    } catch {
      /* ignore */
    }
    for (const l of listeners) l();
  };
  if (typeof document !== "undefined" && "startViewTransition" in document) {
    (
      document as Document & { startViewTransition: (cb: () => void) => void }
    ).startViewTransition(() => flushSync(update));
  } else {
    update();
  }
}

export function useLayout(): Layout {
  return useSyncExternalStore(subscribe, getSnapshot, getServerSnapshot);
}

export const LAYOUTS: { id: Layout; title: string; bars: ("p" | "m")[] }[] = [
  { id: 1, title: "Default (Chart | Book | Form)", bars: ["p", "m", "m"] },
  { id: 2, title: "Book First (Book | Chart | Form)", bars: ["m", "p", "m"] },
  { id: 3, title: "Compact (Book | Form)", bars: ["m", "m"] },
  { id: 4, title: "Chart Only (Chart | Form)", bars: ["p", "m"] },
];
