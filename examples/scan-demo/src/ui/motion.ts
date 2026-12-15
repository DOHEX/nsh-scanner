import { type Easing, type MotionSpec, reduceMotion } from "nsh";

// The app's motion tokens (DESIGN.md "Motion tokens"). Colors and the press scale live in theme.json.

/** Milliseconds. */
export const duration = { instant: 120, fast: 180, base: 240, slow: 360 } as const;

/** Entering eases out, leaving eases in, a press settles softly. */
export const easing = {
  out: "easeOut",
  in: "easeIn",
  inOut: "easeInOut",
  soft: [0.22, 1, 0.36, 1],
} as const satisfies Record<string, Easing>;

/** The same curves as CSS transitions write them. */
const css = {
  out: "ease-out",
  in: "ease-in",
  inOut: "ease-in-out",
  soft: "cubic-bezier(0.22, 1, 0.36, 1)",
} as const;

/** Points. */
export const distance = { sm: 4, md: 8, lg: 16 } as const;

/** Factors of a view's size. */
export const scale = { glyph: 0.5, enter: 0.94, exit: 0.95, frame: 1.08 } as const;

/**
 * The style of a transition (with the `transition` class): `token`'s duration on `curve`, none
 * while the user asks for less motion.
 */
export function transition(token: keyof typeof duration, curve: keyof typeof css = "out") {
  return {
    transitionDuration: reduceMotion() ? 0 : duration[token],
    transitionTimingFunction: css[curve],
  } as const;
}

/** Motions to play on a `createMotion` (they land at once while the user asks for less motion). */
export const motion = {
  /** Content arriving: rises a little and fades in. */
  rise: (delay = 0): MotionSpec => ({
    duration: duration.slow,
    delay,
    easing: easing.out,
    keyframes: { opacity: [0, 1], translateY: [distance.md, 0] },
  }),
  /** The scan frame arriving: settles from slightly large. */
  settle: (): MotionSpec => ({
    duration: duration.slow,
    easing: easing.out,
    keyframes: { opacity: [0, 1], scale: [scale.frame, 1] },
  }),
  /** A scrim arriving. */
  fade: (): MotionSpec => ({
    duration: duration.base,
    easing: easing.out,
    keyframes: { opacity: [0, 1] },
  }),
  /** A highlight or a marker appearing. */
  pop: (delay = 0): MotionSpec => ({
    duration: duration.fast,
    delay,
    easing: easing.soft,
    keyframes: { opacity: [0, 1], scale: [scale.enter, 1] },
  }),
  /** A label's new text: rises a little and fades in. */
  relabel: (): MotionSpec => ({
    duration: duration.base,
    easing: easing.out,
    keyframes: { opacity: [0, 1], translateY: [distance.sm, 0] },
  }),
  /** Something leaving. */
  leave: (): MotionSpec => ({
    duration: duration.base,
    easing: easing.in,
    keyframes: { opacity: [1, 0] },
  }),
  /** A glyph making way for the next. */
  glyphOut: (): MotionSpec => ({
    duration: duration.fast,
    easing: easing.in,
    keyframes: { opacity: [1, 0], scale: [1, scale.glyph] },
  }),
  /** The next glyph growing in. */
  glyphIn: (): MotionSpec => ({
    duration: duration.base,
    easing: easing.out,
    keyframes: { opacity: [0, 1], scale: [scale.glyph, 1] },
  }),
};
