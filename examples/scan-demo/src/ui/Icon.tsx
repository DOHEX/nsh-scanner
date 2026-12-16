import { createMotion, effect, Image, signal, token, untracked } from "nsh";
import * as lucide from "./glyphs";
import { motion } from "./motion";

const glyphs = {
  "arrow-right": lucide.ArrowRight,
  barcode: lucide.Barcode,
  camera: lucide.Camera,
  "camera-off": lucide.CameraOff,
  check: lucide.Check,
  copy: lucide.Copy,
  "external-link": lucide.ExternalLink,
  flashlight: lucide.Flashlight,
  "flashlight-off": lucide.FlashlightOff,
  lock: lucide.Lock,
  "qr-code": lucide.QrCode,
  "refresh-cw": lucide.RefreshCw,
  settings: lucide.Settings,
  "switch-camera": lucide.SwitchCamera,
  "triangle-alert": lucide.TriangleAlert,
  x: lucide.X,
};

export type IconName = keyof typeof glyphs;
export type IconSize = "sm" | "md" | "lg" | "xl";
/** A theme color role the glyph is drawn in. */
export type IconTone =
  | "foreground"
  | "muted-foreground"
  | "primary"
  | "primary-foreground"
  | "secondary-foreground"
  | "camera"
  | "on-camera"
  | "detected"
  | "detected-foreground"
  | "destructive";

const sizes: Record<IconSize, string> = { sm: "size-4", md: "size-5", lg: "size-6", xl: "size-10" };

/**
 * A Lucide glyph drawn in a theme color. A changed `name` swaps: the old glyph shrinks and fades out
 * while the new one grows in. Without a `label` it is decorative and hidden from screen readers.
 */
export function Icon(props: { name: IconName; size?: IconSize; tone?: IconTone; label?: string }) {
  const shown = signal(props.name);
  const swap = createMotion();
  let version = 0;
  effect(() => {
    const next = props.name;
    if (untracked(shown) === next) return;
    const mine = ++version;
    void (async () => {
      await swap.play(motion.glyphOut());
      if (mine !== version) return;
      shown.set(next);
      await swap.play(motion.glyphIn());
    })();
  });
  return (
    <Image
      src={glyphs[shown()]}
      class={`shrink-0 ${sizes[props.size ?? "md"]}`}
      style={{ tintColor: token(props.tone ?? "foreground"), ...swap.style }}
      accessible={props.label !== undefined}
      accessibilityElementsHidden={props.label === undefined}
      accessibilityLabel={props.label}
      role="image"
    />
  );
}
