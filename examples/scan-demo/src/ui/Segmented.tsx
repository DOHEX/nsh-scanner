import { Text, View } from "nsh";
import { Toggle, ToggleGroup } from "nsh/base";
import { transition } from "./motion";

/** One choice of a `Segmented`: its short label, and what screen readers say when the label is not enough. */
export interface Segment<T extends string | number> {
  value: T;
  label: string;
  accessibilityLabel?: string;
}

/** A segment's size (points): 48 wide and 40 tall, its target reaching 48 across the pill's inset. */
const WIDTH = 48;
const HEIGHT = 40;

/**
 * A pill of exclusive choices over the camera, in a row or, `vertical`, a column: one selection slides to the choice
 * pressed. Each segment is a toggle screen readers hear as on or off, the group one toolbar named by `label`. The
 * caller keeps the value and places the pill, never colors it.
 */
export function Segmented<T extends string | number>(props: {
  label: string;
  segments: Segment<T>[];
  value: T;
  onChange: (value: T) => void;
  vertical?: boolean;
}) {
  // A binding (the component runs once): the selected segment's place, current as `value` changes.
  const selected = () => Math.max(0, props.segments.findIndex((segment) => segment.value === props.value));
  return (
    <ToggleGroup
      accessibilityLabel={props.label}
      class={`rounded-full bg-camera-surface p-1 ${props.vertical ? "flex-col" : "flex-row"}`}
    >
      <View
        class="pointer-events-none absolute left-1 top-1 h-10 w-12 rounded-full bg-on-camera transition"
        style={{
          translate: props.vertical ? [0, selected() * HEIGHT] : [selected() * WIDTH, 0],
          ...transition("base", "inOut"),
        }}
        accessibilityElementsHidden
      />
      <Each of={props.segments} key={(segment) => segment.value}>
        {(segment) => (
          <Toggle
            pressed={segment().value === props.value}
            onChange={() => props.onChange(segment().value)}
            accessibilityLabel={segment().accessibilityLabel ?? null}
            hitSlop={props.vertical ? { left: 4, right: 4 } : { top: 4, bottom: 4 }}
            class="group h-10 w-12 items-center justify-center rounded-full transition active:scale-(--press-scale-icon) focus-visible:ring-2 focus-visible:ring-ring motion-reduce:active:scale-100"
            style={transition("fast", "soft")}
          >
            <Text class="text-base font-medium text-on-camera group-aria-pressed:text-camera">{segment().label}</Text>
          </Toggle>
        )}
      </Each>
    </ToggleGroup>
  );
}
