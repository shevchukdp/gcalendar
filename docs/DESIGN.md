# Design System: gcalendar (GM3 + Operate Mode)

## Visual World & Surface Mode
- **Mode:** `Operate` — task efficiency, rapid schedule scanning, unmistakable hierarchy, zero visual noise.
- **Identity:** Authentic Google Calendar Material 3 (`GM3`), synced automatically with Windows Light/Dark preference (`System | Light | Dark`).

## Core Tokens (`src/app.css`)
- **Light Mode:**
  - `--bg-canvas`: `#FFFFFF` | `--bg-surface`: `#F8FAFD` | `--bg-surface-hover`: `#EEF3FC` | `--bg-elevated`: `#FFFFFF`
  - `--border-subtle`: `#DADCE0` | `--border-grid`: `#E8EAED`
  - `--text-primary`: `#1F1F1F` | `--text-secondary`: `#444746` | `--text-muted`: `#5F6368`
  - `--accent`: `#1A73E8` | `--accent-hover`: `#1765CC` | `--accent-container`: `#D3E3FD` | `--on-accent-container`: `#041E49`
  - `--now-line`: `#EA4335`
- **Dark Mode:**
  - `--bg-canvas`: `#131314` | `--bg-surface`: `#1E1F20` | `--bg-surface-hover`: `#2A2C2E` | `--bg-elevated`: `#282A2C`
  - `--border-subtle`: `#3C4043` | `--border-grid`: `#2D2F31`
  - `--text-primary`: `#E3E3E3` | `--text-secondary`: `#C4C7C5` | `--text-muted`: `#9AA0A6`
  - `--accent`: `#8AB4F8` | `--accent-hover`: `#AECBFA` | `--accent-container`: `#004A77` | `--on-accent-container`: `#D3E3FD`
  - `--now-line`: `#F28B82`
- **Official Google Calendar 11 Event Colors (`1`–`11`):** Tomato (`#D50000`), Flamingo (`#E67C73`), Tangerine (`#F4511E`), Banana (`#F6BF26`), Sage (`#33B679`), Basil (`#0B8043`), Peacock (`#039BE5`), Blueberry (`#3F51B5`), Lavender (`#7986CB`), Grape (`#8E24AA`), Graphite (`#616161`), each mapped with WCAG AA accessible Light & Dark foreground/surface pairs.

## Typography
- Primary UI stack: `'Plus Jakarta Sans', 'Inter', 'Segoe UI Variable Text', 'Segoe UI', system-ui, sans-serif` (or bundled `@fontsource` / clean system fallback without network-blocking external CSS if offline).
- Mandatory `font-variant-numeric: tabular-nums` on time gutter labels, countdown badges, mini-calendar dates, and month grid numerals.

## Motion Grammar (Emil Kowalski Guardrails)
- **Curves:**
  - `--ease-out: cubic-bezier(0.23, 1, 0.32, 1)`
  - `--ease-in-out: cubic-bezier(0.77, 0, 0.175, 1)`
  - `--ease-drawer: cubic-bezier(0.32, 0.72, 0, 1)`
- **GPU-only:** Animate strictly `transform`, `opacity`, and `clip-path`. Never animate layout properties or use `transition: all` or `scale(0)` (use `scale(0.95–0.97)` + `opacity: 0` with trigger `transform-origin`).
- **Tiers (`data-motion="full" | "minimal" | "off"`):**
  - `Ctrl+K` Command Palette, Global Quick-Add, and keyboard day/period jumps: **always `0ms`**.
  - Slide-over detail panel: `240ms var(--ease-drawer)`; Tray popover & undo toast: `160–180ms var(--ease-out)`.
  - `@media (prefers-reduced-motion: reduce)` and `@media (hover: hover) and (pointer: fine)` strictly enforced.
