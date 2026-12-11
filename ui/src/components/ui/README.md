# Shared UI primitives

Every screen composes these building blocks instead of inventing its own
markup. The goal is that the ten screens read as one product: same spacing,
same control heights, same focus ring, same colour meaning.

Import from the barrel:

```ts
import { Button, Card, PageHeader, Table, THead, TBody, Tr, Th, Td } from '../components/ui';
```

Styling lives in `src/styles/components.css` and uses only `--au-*` tokens.
Do not add local colours or hard-coded pixel values in a screen; extend the
tokens instead.

## Rules that apply to every primitive

- Colour is never the only signal. A badge, dot or diff row always carries text
  that says the same thing.
- One `Button variant="primary"` per view. Orange is rationed; a second primary
  action destroys the hierarchy.
- Icons come from `src/components/icons` and are decorative by default. The
  visible label (or `aria-label` for icon-only controls) carries the meaning.
- Loading regions use `Skeleton`, not a spinner that replaces the layout.
- Empty regions use `EmptyState` with a reason and one next step.

## Button

`variant` `primary | secondary | ghost | danger`, `size` `sm | md`,
`loading`, `disabled`, `icon`, `iconAfter`, `fullWidth`.

- `primary` — the single main action of a view (Apply, Start review).
- `secondary` — normal actions; the default, safe next to a primary button.
- `ghost` — quiet actions in headers and toolbars, icon-only buttons.
- `danger` — destructive actions only (delete provider, remove project).
- `loading` disables the button, sets `aria-busy` and keeps the label visible.
- Icon-only buttons must pass `aria-label` and `title`.

## Badge / Pill

`tone` `neutral | accent | success | warning | danger | info`,
`variant` `subtle | solid`, `size` `sm | md`, `icon`.
`Pill` adds `dot` and a fully rounded shape.

Use for short factual states ("Applied", "Conflict", "Free"). Never use a badge
as decoration and never encode a state in colour alone.

## Card / Panel

Slots: `eyebrow`, `title` (or a custom `header`), `actions`, body children,
`footer`. `variant` `default | raised | sunken`, `padding` `none | sm | md`,
`as` `section | article | div`.

`Card` is the standard surface. Use `padding="none"` when the body is a
full-bleed table or list. `Panel` is the same component with `raised` as the
default, for large page regions.

## PageHeader

`eyebrow`, `title` (level-1 heading), `description`, `actions`, `id`.

Every screen starts with exactly one `PageHeader`; it owns the only `h1` of the
page. The application header shows a smaller breadcrumb-style title and never
renders a heading.

## Toolbar

`label`, `align` `start | between | end`, `stackOnNarrow`, children.

One compact row of filters and actions above a list or table. Keep it to
controls that apply to the region below it.

## Stat

`label`, `value`, `delta` (`value`, `tone`), `secondary`, `icon`.

A single metric tile. Put several in a grid on overview screens. `secondary`
carries the unit or the timestamp, never a second metric.

## EmptyState

`icon`, `title`, `description`, `action`, `compact`.

Explains an empty region. Always state why it is empty and, when the user can
act, offer one next step. Never leave a giant blank panel.

## Skeleton

`variant` `text | rect | circle`, `lines`, `width`, `height`.

Keeps the layout stable while data loads. Hidden from assistive technology; the
surrounding region should expose the busy state.

## Tooltip

`content`, `children` (single trigger element), `placement`
`top | bottom | left | right`, `disabled`.

Shows on hover and keyboard focus, closes on Escape, links itself with
`aria-describedby` and respects reduced motion. Use it when a label is not
visible (collapsed navigation, icon-only buttons); never put essential
information only in a tooltip.

## Field, Input, Select, Textarea

`Field`: `label`, `hint`, `error`, `required`, `htmlFor`, one control child.
It generates the control id and wires `aria-describedby` / `aria-invalid`.

`Input`, `Select`, `Textarea` accept the native props plus `invalid`.

## Tabs

`items` (`id`, `label`, `icon`, `disabled`), `value`, `onChange`, `label`.

Tab strip only; the screen renders the panel. Arrow keys, Home and End move
focus, and the strip is a single tab stop.

## Modal

`open`, `onClose`, `title`, `description`, `footer`, `size` `sm | md | lg`,
`closeLabel`.

Rendered in a portal. Moves focus in, traps Tab, closes on Escape and backdrop
click, restores focus on close. `closeLabel` must be translated by the caller.

## Table, THead, TBody, Tr, Th, Td

`Table`: `sticky`, `dense`, `caption`. `Tr`: `selected`. `Th` / `Td`: `numeric`.

Use `dense` for long histories and `sticky` when the body scrolls. Virtualise
large data sets in the screen; these primitives only style the markup.

## StatusDot

`tone`, `label`, `pulse`.

Health and connection states. The label repeats the colour in words; `pulse`
is removed by reduced motion.
