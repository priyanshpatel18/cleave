"use client";

import * as React from "react";
import Link from "next/link";
import { RiArrowRightUpLine } from "@remixicon/react";

const STATS = [
  { value: "1ms", label: "Block time" },
  { value: "<50ms", label: "Quote refresh" },
  { value: "4×", label: "Faster than L1" },
];

export function Hero() {
  const ref = React.useRef<HTMLElement>(null);

  React.useEffect(() => {
    const el = ref.current;
    if (!el) return;
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;

    let raf = 0;
    let curX = el.clientWidth / 2;
    let curY = el.clientHeight * 0.42;
    let tgtX = curX;
    let tgtY = curY;

    const onMove = (e: PointerEvent) => {
      const rect = el.getBoundingClientRect();
      tgtX = e.clientX - rect.left;
      tgtY = e.clientY - rect.top;
    };

    const tick = () => {
      // Heavy smoothing: the glow drifts toward the cursor with a long lag, so
      // it trails ambiently instead of pinpointing where the pointer actually is.
      curX += (tgtX - curX) * 0.05;
      curY += (tgtY - curY) * 0.05;
      el.style.setProperty("--x", `${curX}px`);
      el.style.setProperty("--y", `${curY}px`);
      raf = requestAnimationFrame(tick);
    };

    el.addEventListener("pointermove", onMove, { passive: true });
    raf = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(raf);
      el.removeEventListener("pointermove", onMove);
    };
  }, []);

  return (
    <section
      ref={ref}
      className="group/hero relative isolate flex h-full flex-col overflow-hidden"
    >
      <BackdropGrid />

      <StatusStrip />

      {/* Cursor-tracked spotlight; breathes so it reads as live. */}
      <div
        aria-hidden
        className="pointer-events-none absolute inset-0 -z-10 opacity-50 motion-safe:cleave-cursor-breathe"
        style={{
          background:
            "radial-gradient(520px circle at var(--x, 50%) var(--y, 42%), color-mix(in oklch, var(--primary) 8%, transparent), transparent 62%)",
        }}
      />

      <div className="flex flex-1 flex-col items-center justify-center overflow-hidden px-4 pb-[5vh] text-center sm:pb-[7vh]">
        <div className="w-full max-w-3xl">
          <p
            data-hero-reveal
            data-hero-reveal-delay="1"
            className="font-mono text-[0.6875rem] uppercase tracking-[0.2em] text-muted-foreground"
          >
            01 / Thesis
          </p>

          <h1
            data-hero-reveal
            data-hero-reveal-delay="2"
            className="mt-5 font-heading text-[2.125rem] font-medium leading-[1.05] tracking-tight text-foreground text-balance sm:mt-6 sm:text-6xl lg:text-[4.5rem]"
          >
            Solana options
            <br />
            that <em className="font-normal italic">survive</em>.
          </h1>

          <p
            data-hero-reveal
            data-hero-reveal-delay="3"
            className="mx-auto mt-5 max-w-xl font-sans text-sm leading-relaxed text-foreground/75 sm:mt-6 sm:text-lg"
          >
            Sub-50ms cancel-replace on cash-settled SOL options, so market
            makers stop getting picked off on stale prices.
          </p>

          <div
            data-hero-reveal
            data-hero-reveal-delay="4"
            className="mt-7 flex justify-center sm:mt-9"
          >
            <Link
              href="/trade"
              className="group/cta relative inline-flex h-12 items-center gap-2.5 rounded-md border border-[color-mix(in_oklch,var(--primary)_45%,transparent)] bg-[color-mix(in_oklch,var(--card)_85%,var(--primary)_6%)] px-7 font-mono text-[0.8125rem] font-medium uppercase tracking-[0.14em] text-foreground transition-[transform,border-color,background-color] duration-200 hover:-translate-y-px hover:border-[color-mix(in_oklch,var(--primary)_75%,transparent)] hover:bg-[color-mix(in_oklch,var(--card)_70%,var(--primary)_12%)] focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-primary"
              style={{
                boxShadow:
                  "0 22px 64px -18px color-mix(in oklch, var(--primary) 80%, transparent), 0 0 22px -6px color-mix(in oklch, var(--primary) 45%, transparent), 0 1px 0 0 color-mix(in oklch, white 10%, transparent) inset",
              }}
            >
              <span>Launch terminal</span>
              <RiArrowRightUpLine className="size-4 text-primary transition-transform duration-200 group-hover/cta:translate-x-0.5 group-hover/cta:-translate-y-0.5" />
            </Link>
          </div>

          <dl
            data-hero-reveal
            data-hero-reveal-delay="5"
            className="mx-auto mt-10 grid max-w-2xl grid-cols-3 gap-4 sm:mt-14 sm:gap-10"
          >
            {STATS.map((s) => (
              <div key={s.label} className="flex flex-col items-center gap-2">
                <dt className="font-mono text-[0.625rem] uppercase tracking-[0.2em] text-muted-foreground sm:text-[0.6875rem]">
                  {s.label}
                </dt>
                <dd className="num font-heading text-2xl font-medium tracking-tight text-foreground sm:text-3xl lg:text-4xl">
                  {s.value}
                </dd>
              </div>
            ))}
          </dl>

          <p
            data-hero-reveal
            data-hero-reveal-delay="6"
            className="mt-8 font-sans text-xs italic text-muted-foreground/80 sm:mt-10"
          >
            Devnet preview. Mainnet behavior may differ.
          </p>
        </div>
      </div>
    </section>
  );
}

function StatusStrip() {
  return (
    <div className="relative z-10 border-b border-border bg-background">
      <div className="mx-auto flex h-9 max-w-7xl items-center gap-2.5 px-4 font-mono text-[0.6875rem] uppercase tracking-[0.12em] text-muted-foreground/90 sm:gap-4">
        <span className="flex items-center gap-1.5 text-foreground">
          <span className="relative inline-flex size-1.5">
            <span className="absolute inline-flex size-full rounded-full bg-bid opacity-70 motion-safe:animate-ping" />
            <span className="relative inline-flex size-1.5 rounded-full bg-bid" />
          </span>
          Live
        </span>
        <span aria-hidden className="hidden h-3 w-px bg-border sm:block" />
        <span className="hidden sm:inline">SOL Options</span>
        <span aria-hidden className="hidden h-3 w-px bg-border md:block" />
        <span className="hidden md:inline">MagicBlock ER</span>
        <span aria-hidden className="hidden h-3 w-px bg-border lg:block" />
        <span className="hidden lg:inline">Devnet</span>

        {/* Engine-latency status indicator. */}
        <span className="ml-auto flex shrink-0 items-center gap-2">
          <span className="hidden text-muted-foreground/70 sm:inline">
            Engine latency
          </span>
          <span aria-hidden className="hidden h-3 w-px bg-border sm:block" />
          <span className="flex items-center gap-1.5 text-foreground">
            <span
              aria-hidden
              className="size-1 rounded-full bg-primary motion-safe:cleave-latency-tick"
              style={{
                boxShadow:
                  "0 0 6px color-mix(in oklch, var(--primary) 80%, transparent)",
              }}
            />
            <span className="num">1ms</span>
          </span>
        </span>
      </div>
    </div>
  );
}

function BackdropGrid() {
  return (
    <div aria-hidden className="pointer-events-none absolute inset-0 -z-10">
      <div
        className="absolute inset-0 opacity-[0.24] motion-safe:cleave-grid-drift"
        style={{
          backgroundImage:
            "linear-gradient(to right, var(--border) 1px, transparent 1px), linear-gradient(to bottom, var(--border) 1px, transparent 1px)",
          backgroundSize: "72px 72px",
          maskImage:
            "radial-gradient(ellipse 90% 80% at 50% 40%, black 30%, transparent 90%)",
          WebkitMaskImage:
            "radial-gradient(ellipse 90% 80% at 50% 40%, black 30%, transparent 90%)",
        }}
      />
    </div>
  );
}
