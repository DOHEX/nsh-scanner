import { Text } from "nsh";
import { Button as BaseButton } from "nsh/base";
import { Icon, type IconName, type IconTone } from "./Icon";
import { transition } from "./motion";

export type ButtonVariant = "primary" | "secondary" | "ghost";
export type ButtonSize = "sm" | "md" | "lg";

const variants: Record<ButtonVariant, { class: string; tone: IconTone }> = {
  primary: {
    class: "bg-primary text-primary-foreground hover:bg-primary/90 active:bg-primary/80",
    tone: "primary-foreground",
  },
  secondary: {
    class: "bg-secondary text-secondary-foreground hover:bg-accent/60 active:bg-accent",
    tone: "secondary-foreground",
  },
  ghost: {
    class: "text-foreground hover:bg-accent/60 active:bg-accent",
    tone: "foreground",
  },
};

// Heights are the touch targets: 44pt, 48dp (default), 56.
const sizes: Record<ButtonSize, string> = {
  sm: "min-h-11 px-4",
  md: "min-h-12 px-5",
  lg: "min-h-14 px-6",
};

/**
 * A labelled action. Pressing scales it to the theme's `press-scale` and deepens its background;
 * the caller places it (width, margin), never colors it.
 */
export function Button(props: {
  children: string;
  onPress: () => void;
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: IconName;
  disabled?: boolean;
  class?: string;
}) {
  const look = () => variants[props.variant ?? "primary"];
  return (
    <BaseButton
      onPress={props.onPress}
      disabled={props.disabled}
      class={`flex-row items-center justify-center gap-2 rounded-(--radius) transition active:scale-(--press-scale) focus-visible:ring-2 focus-visible:ring-ring motion-reduce:active:scale-100 disabled:opacity-50 ${look().class} ${sizes[props.size ?? "md"]} ${props.class ?? ""}`}
      style={transition("fast", "soft")}
    >
      <If when={props.icon}>{(name) => <Icon name={name()} tone={look().tone} />}</If>
      <Text class="text-base font-medium">{props.children}</Text>
    </BaseButton>
  );
}
