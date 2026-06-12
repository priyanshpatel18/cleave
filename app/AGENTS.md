<!-- BEGIN:nextjs-agent-rules -->
# This is NOT the Next.js you know

This version has breaking changes — APIs, conventions, and file structure may all differ from your training data. Read the relevant guide in `node_modules/next/dist/docs/` before writing any code. Heed deprecation notices.
<!-- END:nextjs-agent-rules -->

# UI: always use shadcn

When updating anything under `app/` (or any UI in this project), **always use shadcn/ui components** — never hand-roll buttons, inputs, dialogs, dropdowns, cards, tables, forms, etc. with raw `<button>`/`<div>` + Tailwind.

## Rules

- Before adding a new UI primitive, check `components/ui/` first. If it exists, import from `@/components/ui/*`.
- If the primitive is missing, install it with `bunx --bun shadcn@latest add <component>` (e.g. `bunx --bun shadcn@latest add dialog`) — do not copy-paste shadcn source by hand.
- Style via the preset's CSS variables / theme tokens in `app/globals.css` and the `cn()` helper from `@/lib/utils`. Do not override the design system with one-off color values.
- Use the `cva` variant pattern already established in `components/ui/button.tsx` when adding new variants — extend, don't fork.
- `components.json` is the source of truth for aliases, style, and the active preset (`bdvwAQNM`). Do not edit components inside `components/ui/` unless you are intentionally diverging from the registry — note the divergence in a comment if you do.

## Quick reference

| Need | Do |
| --- | --- |
| A button | `import { Button } from "@/components/ui/button"` |
| Missing primitive | `bunx --bun shadcn@latest add <name>` |
| Combine classNames | `cn(...)` from `@/lib/utils` |
| Theme tokens | CSS variables in `app/globals.css` (preset `bdvwAQNM`) |

