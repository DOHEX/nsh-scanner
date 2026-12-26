# Scan Demo: design standards

A phone app (Android; iOS has no camera scanner yet) that shows the `nsh-scanner` live scanner. Quiet and precise:
the camera is the content, everything else stays out of its way. Mobile family only: 48dp targets (never under
44pt), body text 16pt, sheets for secondary work, safe areas respected.

## Where things live

| What | Where |
| --- | --- |
| Color, radius, press scale | `theme.json` (light and dark), read as token classes (`bg-primary`) or `token()` |
| Duration, easing, distance, enter specs | `src/ui/motion.ts` |
| Styled controls (wrap `nsh/base`) | `src/ui/`: `Icon`, `Button`, `IconButton`, `IconToggle`, `Segmented`, `Sheet`, `Toast`, `EmptyState` |
| Feature | `src/ScanScreen.tsx`, with `src/scan.ts` (pure helpers) |

Features import `src/ui`, never `nsh/base`, and write no colors, radii, font sizes or per-control padding.

## Tokens

**Color roles.** shadcn's set (`background`, `foreground`, `card`, `popover`, `primary`, `secondary`, `muted`,
`accent`, `destructive`, `border`, `input`, `ring`, each with its `-foreground`) plus the roles of UI over a live
camera, which look the same in both appearances because the camera does not change with them:

| Role | Used for |
| --- | --- |
| `camera` | Behind the camera view while it starts |
| `scrim` | Dims the camera outside the scan frame (and sheet backdrops) |
| `scan-frame` | The corner brackets of the scan frame |
| `on-camera` | Text and icons over the camera |
| `camera-surface` | A panel over the camera (the camera-problem notice) |
| `detected` | The highlight of a code just read, and the marker of a code to choose |
| `detected-foreground` | The glyph on a code's marker |

**Type.** System font. `text-base` (16, body, buttons, descriptions), `text-xl` (titles), `text-sm` only for the
format caption in a code row. Two weights: regular and `font-medium` / `font-semibold` for titles.

**Spacing.** 4pt steps: parts of a control `gap-2`, related controls `gap-3`, groups `gap-4`, screen insets `p-6`.

**Radius.** `rounded-(--radius)` (12) controls and highlights' sibling surfaces, `rounded-(--radius-lg)` (24) sheet
and empty-state badge, `rounded-(--radius-sm)` (6) detection boxes; `rounded-full` only for circles and the toast.

**Icons.** Lucide (SVG, `src/ui/glyphs.ts`) through `Icon`, tinted from tokens; sizes 16 / 20 / 24 / 40.

**Sizes.** Button `sm` 44, `md` 48 (default), `lg` 56. `IconButton` (a circle) `sm` drawn 40 with a 48dp target,
`md` 48 (default). `IconToggle` (a circle) 48. `Segmented` a pill 48 across (4 inset), its segments 48 × 40 with
their targets reaching 48 into the inset.

**Scan frame.** Portrait gets a square across most of the width; landscape a frame as tall as the room and up to 1.5
times as wide, which barcodes fill better.

**Toasts.** The toast host mounts while a toast is mounted, so its overlay is made after any open sheet's and draws
over it; it lets presses through to what is below.

**Camera controls.** Torch, zoom stops (1×, 2×, 4×, as far as the camera goes) and the switch between cameras sit in
fixed lanes: a row along the bottom in portrait, a column along the trailing edge in landscape (the zoom pill turns
vertical there), `gap-4`, 24 from the safe area's edge. A control the camera lacks leaves its lane empty.

**Motion tokens** (`src/ui/motion.ts`, values in ms / pt):

| Token | Value | For |
| --- | --- | --- |
| `instant` | 120 | A hover wash, a color change |
| `fast` | 180 | A press, a highlight appearing, a glyph leaving |
| `base` | 240 | A glyph growing in, something leaving |
| `slow` | 360 | A state or the frame arriving |
| easings | out, in, in-out, soft `cubic-bezier(0.22, 1, 0.36, 1)` | out for entering, in for leaving, soft for presses |
| distance | 4 / 8 / 16 | Rise of a label / of content / of a surface |
| scale | press 0.97 (`press-scale`), icon button 0.95 (`press-scale-icon`), enter 0.94, frame 1.08 | |

## Motion inventory: scan screen

Native tools only: transitions for state styles, `createMotion` for things that arrive and leave, the `Sheet` and
`ToastStack` for their own surfaces. Reduced motion (`reduceMotion()`, `motion-reduce:`) makes every line below land
at once; every state stays understandable without motion.

| Change | Tool and tokens | Reduced motion |
| --- | --- | --- |
| Press on a `Button` (Allow Camera, Open Settings, Try Again, Open, Copy, Scan Again) | Transition: scale to 0.97 (`press-scale`) and a deeper background, `fast`, soft | Background deepens, no scale, instant |
| Hover on a `Button` (pointer devices only) | Transition: background wash, `instant`, ease-out | Instant |
| Checking camera | No motion: nothing shows for the frame or two it takes (no spinner to flash) | Same |
| Any state arriving (no camera, explainer, denied) | `createMotion`: rise 8pt and fade in, `slow`, out, inside `EmptyState` | At once |
| Scanning arriving (after Allow Camera or after returning from Settings) | Nothing over the dark camera until its picture shows (`onReady`); then the scrim fades in `base`, out; brackets settle from 1.08 to 1 while fading in, `slow`, out; hint rises 8pt and fades in, `slow`, out, after `fast` | At once |
| Camera preview | No motion: the live camera is the motion | Same |
| Camera controls arriving (with the scan frame, at `onReady`) | `createMotion`: rise 8pt and fade in, `slow`, out, after `fast`, as the hint | At once |
| Press on the torch (`IconToggle`) | Transition: scale to 0.95 (`press-scale-icon`) and a deeper fill, `fast`, soft | Fill deepens, no scale, instant |
| Torch on / off | Transition: the fill turns to `on-camera` and back, `fast`, soft; the glyph swaps (flashlight-off ↔ flashlight, `Icon`'s own) | Fill and glyph at once |
| Zoom stop chosen | Transition: the one selection slides to the stop, `base`, in-out; the stop's text turns dark with it | At once |
| Switch camera pressed | `IconButton` press; the camera restarts (no motion: the other camera's picture replaces this one) and the torch, zoom and switch follow what it has (`onReady`), coming and going at once | Same |
| No back camera at startup | Try the front camera once before showing the viewfinder. Keep the camera switch hidden. | Same |
| No front camera | The back camera comes back; the switch leaves at once; the failure toast | Toast at once |
| Camera controls while the frame is held | Transition: fade out `base`, in, and back in `base`, out, when the camera goes live; not pressable or read while out | At once |
| Scan frame after rotation | No motion: the frame (`ScanArea`) and its scrim follow the system's rotation in the same layout, by their `portrait`/`landscape` classes | Same |
| Code read | The camera runs on for 300 ms, so the other codes being framed come in; then it holds its frame (`paused`) until the sheet closes, with the success haptic, and the highlight box of the one code in the held frame (`onPaused`) scales 0.94 to 1 and fades in over it, `fast`, soft; a held frame with no codes gets no box, and the sheet opens at once | Box at once |
| Held frame after rotation | No motion: the held frame turns with the display, and the highlight box or the markers move to their codes' new places at once (`onPausedLayout`) | Same |
| Highlights leaving as the sheet opens | One layer fades out, `base`, in | At once |
| Several codes in the held frame | The camera holds; a marker (an `IconButton`, arrow glyph) on each code's center, at least 56pt apart, pops in: scale 0.94 to 1 and fade, `fast`, soft, 40 ms apart in reading order; the Cancel button pops in with the last; the hint under the frame changes to "Choose a code"; the count is announced | Markers, Cancel and hint at once |
| Hint text changes (scanning ↔ choosing) | The new text rises 4pt and fades in, `base`, out | At once |
| Press on an `IconButton` (a marker, Cancel) | Transition: scale to 0.95 (`press-scale-icon`) and a deeper fill, `fast`, soft | Fill deepens, no scale, instant |
| A code chosen | The sheet opens with that code (the `Sheet`'s own); markers and Cancel fade out as one layer, `base`, in | At once |
| The sheet of a chosen code closed (swipe down, backdrop, back) | The `Sheet`'s own close; the choice comes back over the same held frame: markers and Cancel pop in as they first did, and the count is announced. Scan Again goes live instead | Markers and Cancel at once |
| Cancel (the button or Android back) | Markers and Cancel fade out as one layer, `base`, in; then the camera goes live (no motion: the preview replaces the held frame) and the codes turned down are not taken again for 2 s, while the camera tells them anew | At once |
| Result sheet opens / closes | The `Sheet`'s own: slides from the bottom while its backdrop (`scrim`) fades | The sheet's own, at once |
| Copy to Copied | Glyph swap in `Button`: Copy shrinks and fades out `fast`, Check grows in `base`; swaps back after 2 s | At once |
| A toast ("Copied" with a check; a failure, such as no front camera, with a warning glyph) | `ToastStack` springs; `Toast` starts 8pt above and transparent and fades in `slow`, out; leaves fading and scaling to 0.95, `base`, in | At once |
| Camera problem notice (busy, failed) | `createMotion`: rise 8pt and fade in, `slow`, out | At once |
| Try Again | Notice fades out `base`, in; the camera restarts (`active` off, then on) | At once |
| List of codes in the sheet | No motion: one to a few rows, no wave | Same |
| Drag or swipe released | The sheet's swipe to close is the `Sheet`'s own spring | The sheet's own |
