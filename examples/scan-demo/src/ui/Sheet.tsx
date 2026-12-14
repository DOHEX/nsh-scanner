import { type JSX, Text, View } from "nsh";
import { Sheet as BaseSheet } from "nsh/base";

/**
 * A sheet rising from the bottom edge over a dimmed backdrop: a titled panel that closes with a swipe
 * down, a press on the backdrop or the back button. The app owns `open` and follows `onOpenChange`.
 */
export function Sheet(props: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  children: JSX.Element;
  footer?: JSX.Element;
}) {
  return (
    <BaseSheet
      open={props.open}
      onOpenChange={(e) => props.onOpenChange(e.open)}
      side="bottom"
      closeOnSwipe
      grabber
      grabberClass="items-center py-3"
      grabberContent={<View class="h-1 w-10 rounded-full bg-border" />}
      grabberAccessibilityLabel="Drag to close"
      accessibilityLabel={props.title}
      backdropClass="bg-scrim"
      popupClass="rounded-t-(--radius-lg) bg-popover pb-[env(safe-area-inset-bottom)]"
      footer={props.footer}
      footerClass="gap-3 px-4 pb-4"
    >
      <View class="gap-4 px-4 pb-4">
        <Text role="header" class="text-xl font-semibold text-popover-foreground">
          {props.title}
        </Text>
        {props.children}
      </View>
    </BaseSheet>
  );
}
