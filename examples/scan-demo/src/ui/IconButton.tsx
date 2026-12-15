import { Button as BaseButton } from "nsh/base";
import { Icon, type IconName, type IconTone } from "./Icon";
import { transition } from "./motion";

export type IconButtonVariant = "camera" | "detected";
export type IconButtonSize = "sm" | "md";

const variants: Record<IconButtonVariant, { class: string; tone: IconTone }> = {
  // A control over the camera.
  camera: { class: "bg-camera-surface active:bg-camera-surface/80", tone: "on-camera" },
  // A code's marker over the camera, ringed to stand out of whatever the code is printed on.
  detected: { class: "border-2 border-on-camera bg-detected active:bg-detected/80", tone: "detected-foreground" },
};

// Drawn 40 and 48; the small one's target reaches past its edge to 48dp.
const sizes: Record<IconButtonSize, { class: string; slop: number }> = {
  sm: { class: "size-10", slop: 4 },
  md: { class: "size-12", slop: 0 },
};

/**
 * A round action shown by its glyph alone, named by `label` for screen readers. Pressing scales it to
 * the theme's `press-scale-icon` and deepens its fill; the caller places it, never colors it.
 */
export function IconButton(props: {
  icon: IconName;
  label: string;
  onPress: () => void;
  variant?: IconButtonVariant;
  size?: IconButtonSize;
}) {
  const look = () => variants[props.variant ?? "camera"];
  const size = () => sizes[props.size ?? "md"];
  return (
    <BaseButton
      onPress={props.onPress}
      accessibilityLabel={props.label}
      hitSlop={size().slop}
      class={`items-center justify-center rounded-full transition active:scale-(--press-scale-icon) focus-visible:ring-2 focus-visible:ring-ring motion-reduce:active:scale-100 ${look().class} ${size().class}`}
      style={transition("fast", "soft")}
    >
      <Icon name={props.icon} tone={look().tone} />
    </BaseButton>
  );
}
