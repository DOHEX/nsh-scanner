import { Toggle } from "nsh/base";
import { Icon, type IconName } from "./Icon";
import { transition } from "./motion";

/**
 * A round on/off control over the camera, shown by its glyph alone (48dp), named by `label` for screen readers, which
 * also hear whether it is on. On, it fills with the camera's foreground and its glyph turns dark; pressing scales it to
 * the theme's `press-scale-icon`. The caller picks the glyph for each state and places it, never colors it.
 */
export function IconToggle(props: {
  icon: IconName;
  label: string;
  pressed: boolean;
  onChange: (pressed: boolean) => void;
}) {
  return (
    <Toggle
      pressed={props.pressed}
      onChange={(event) => props.onChange(event.pressed)}
      accessibilityLabel={props.label}
      class="size-12 items-center justify-center rounded-full bg-camera-surface transition active:scale-(--press-scale-icon) active:bg-camera-surface/80 aria-pressed:bg-on-camera focus-visible:ring-2 focus-visible:ring-ring motion-reduce:active:scale-100"
      style={transition("fast", "soft")}
    >
      <Icon name={props.icon} tone={props.pressed ? "camera" : "on-camera"} />
    </Toggle>
  );
}
