import { Overlay, safeArea, signal, Text } from "nsh";
import { Toast as BaseToast, type ToastEntry, ToastManager, ToastStack } from "nsh/base";
import { Icon } from "./Icon";
import { duration } from "./motion";

const SHOWN = 3;
const TIMEOUT = 2000;
/** How often the manager moves its toasts on (ms). */
const TICK = 50;

const manager = new ToastManager();
const shown = signal<ToastEntry[]>([]);
const expanded = signal(false);

const sync = () => shown.set(manager.visible(SHOWN));

setInterval(() => {
  if (manager.advance(expanded()).changed) sync();
}, TICK);

/** What a toast tells: something done (a check), or something that could not be done (a warning). */
export type ToastKind = "done" | "failed";

interface Message {
  text: string;
  kind: ToastKind;
}

/** Shows `text` briefly at the top of the screen, above any sheet. */
export function toast(text: string, kind: ToastKind = "done") {
  manager.push(crypto.randomUUID(), { text, kind } satisfies Message, { timeout: TIMEOUT });
  sync();
}

const dismiss = (id: string) => {
  manager.dismiss(id);
  sync();
};

function Toaster() {
  return (
    <Overlay class="pointer-events-none inset-x-0 top-0 items-center px-4" style={{ paddingTop: safeArea().top + 16 }}>
      <ToastStack
        placement="topCenter"
        class="pointer-events-auto w-full"
        onExpandedChange={(e) => expanded.set(e.expanded)}
        onCancel={() => {
          const newest = shown().findLast((t) => t.status !== "ending");
          if (newest) dismiss(newest.id);
        }}
      >
        <Each of={shown()} key={(t: ToastEntry) => t.id}>
          {(t) => (
            <BaseToast
              transitionStatus={t().status}
              accessibilityLabel={(t().value as Message).text}
              swipeDirection="up"
              onDismissRequest={() => dismiss(t().id)}
              class="flex-row items-center justify-center gap-2 self-center rounded-full border border-border bg-popover px-5 py-3 shadow-lg transition-all"
              style={{ transitionDuration: duration.slow }}
              startingClass="-translate-y-2 opacity-0"
              endingClass="scale-95 opacity-0"
            >
              {(t().value as Message).kind === "done" ? (
                <Icon name="check" tone="foreground" />
              ) : (
                <Icon name="triangle-alert" tone="destructive" />
              )}
              <Text class="text-base font-medium text-popover-foreground">{(t().value as Message).text}</Text>
            </BaseToast>
          )}
        </Each>
      </ToastStack>
    </Overlay>
  );
}

/**
 * Where toasts show. It mounts while a toast is mounted, so its overlay is made after any sheet that
 * is open and draws over it; it lets presses through to what is below.
 */
export function ToastHost() {
  return (
    <If when={shown().length > 0}>
      <Toaster />
    </If>
  );
}
