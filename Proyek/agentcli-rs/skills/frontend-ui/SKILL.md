---
name: frontend-ui
description: Build production-grade, responsive, WCAG 2.2 AA accessible web UIs with intentional design systems, complete UI state machines, anti-AI-slop craft, and fast Core Web Vitals.
---

# Frontend & UI Engineering (Expert Playbook)

## When to Activate
Use when creating or refining web pages, UI components, design systems, interactive dashboards, forms, responsive layouts, or auditing visual craft, accessibility, and frontend performance.

## Non-Negotiable Principles
1. **Intentional Design System Over Ad-Hoc Styling**: Define coherent design tokens (surface hierarchy, text contrast scale, 1 primary accent + semantic status colors, type ramp, spacing rhythm, border radii) before coding components.
2. **Zero AI-Slop Aesthetics**: Every visual element must serve information hierarchy or user action — never add decorative clutter just to fill space.
3. **Complete State Machine for Every View**: Never build only the happy path. Every async/interactive region MUST handle: `loading`, `empty`, `populated`, `error + retry`, `submitting/disabled`, and `offline/partial`.
4. **Accessibility Built In, Never Bolted On**: Semantic HTML, full keyboard operability, visible focus rings, screen-reader landmarks/labels, and WCAG 2.2 AA contrast (`>= 4.5:1` body text, `>= 3:1` large text & UI controls).
5. **Minimal, Derived State**: Keep state closest to where it is used; derive computed values during render instead of syncing duplicate state via `useEffect`.

## Visual Craft & Anti-AI-Slop Checklist
Avoid these unmistakable generic/template tells:
- Gratuitous purple/indigo-to-violet gradients, gradient-clipped headlines, or glowing neon drop shadows.
- Cards nested inside cards inside cards with heavy shadows and excessive pill/badge spam.
- Low-contrast glassmorphism (`backdrop-blur`) over noisy backgrounds that destroys text legibility.
- Invented decorative stat rows, `01 / 02 / 03` kickers above every heading, or emoji decorating every UI label.
- Flat type hierarchy where headings, body, and captions barely differ in weight, size, or spacing.

Instead, apply high-craft fundamentals:
- **Typography**: Clear scale (`display / h1 / h2 / body / caption / mono`), constrained measure (`55–72ch` for prose), `tabular-nums` for metrics/tables/prices, crisp line-height (`1.1–1.25` headings, `1.5–1.65` body).
- **Spacing & Alignment**: Consistent 4px/8px grid; generous whitespace around sections; tighter spacing inside related groups (Law of Proximity).
- **Surface Depth**: Subtle neutral luminance steps + crisp 1px borders (`rgba` / semantic border tokens) over heavy drop shadows.
- **Motion**: Purposeful, fast transitions (`120–220ms`, `ease-out`) animating only GPU-composited `transform`/`opacity`; ALWAYS respect `@media (prefers-reduced-motion: reduce)`.

## Component & State Architecture
1. **Forms & Validation**:
   - Validate on blur/submit (not aggressively on first keystroke), announce errors with `aria-invalid` + `aria-describedby`, preserve user input on failed submit, and disable/debounce submit to prevent double mutations.
2. **Data Fetching & Caching**:
   - Cancel stale in-flight requests on unmount or query change (`AbortController`) to prevent out-of-order response races.
   - Deduplicate requests, show skeletons matching final layout geometry (prevents CLS), and provide explicit retry on failure.
3. **Responsive Design**:
   - Mobile-first breakpoints (`360px`, `768px`, `1024px`, `1280px+`).
   - Prevent horizontal overflow (`min-w-0` on flex/grid children, `overflow-x-auto` for wide tables, `truncate`/`break-words` for long user strings).
   - Ensure touch targets are at least `44x44px` on coarse pointers.

## WCAG 2.2 AA Accessibility Checklist
- Proper landmarks (`<header>`, `<nav>`, `<main>`, `<footer>`) and a single `<h1>` with logical heading order (`h1 -> h2 -> h3`).
- Native controls first: `<button>` for actions, `<a href>` for navigation — never `<div onClick>`.
- Every icon-only button has an accessible `aria-label`; every form input has an explicit `<label htmlFor>`.
- Modals/drawers/popovers trap focus while open, close on `Escape`, and restore focus to the trigger element on close.
- Never convey meaning by color alone (pair with icon, label, or pattern).

## Core Web Vitals & Performance Guardrails
- **LCP (< 2.5s)**: Preload hero image, set explicit `width`/`height` or `aspect-ratio`, avoid blocking JS before first paint.
- **CLS (< 0.1)**: Reserve space for images, skeletons, fonts (`font-display: swap`), and dynamic banners.
- **INP (< 200ms)**: Keep event handlers lean, virtualize large lists (> 200 rows), debounce heavy filtering, and avoid triggering full-tree re-renders on every keystroke.

## Definition of Done
- Layout verified conceptually/visually across mobile and desktop viewports with zero horizontal overflow or clipping.
- Every interactive control works via keyboard (`Tab`, `Enter`, `Space`, `Escape`, arrow keys where expected) and exposes all UI states (`loading`, `empty`, `error`, `success`).
- Build, typecheck, and lint pass cleanly with zero console errors or hydration mismatches.
