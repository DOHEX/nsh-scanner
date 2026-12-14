import { cleanup, computed, createMotion, safeArea, signal, Text, View } from "nsh";
import { Haptics } from "nsh/mobile";
import { type DetectedBarcode, ScannerView } from "nsh-scanner";
import { ResultSheet } from "./ResultSheet";
import { codeKey, highlightBox, type ScanFrame, scanFormats, scanFrame, withCodes } from "./scan";
import { Button, duration, Icon, motion } from "./ui";

/** How long the highlights of a code just read show before the result sheet opens (ms). */
const HIGHLIGHT_HOLD = 500;

type CameraProblem = "busy" | "failed";

const problems: Record<CameraProblem, { title: string; description: string }> = {
  busy: { title: "Camera is busy", description: "Another app is using the camera. Close it, then try again." },
  failed: { title: "Camera stopped", description: "Something went wrong with the camera. Try again." },
};

/**
 * The live camera with its scan frame. Reading a code highlights it, then opens the result sheet and
 * stops the camera until the sheet closes. The camera's failures show over it; the ones only the screen
 * can answer (access refused, no camera) go to `onDenied` and `onUnavailable`.
 */
export function Viewfinder(props: { onDenied: () => void; onUnavailable: () => void }) {
  const size = signal<{ width: number; height: number } | null>(null);
  const frame = computed(() => {
    const view = size();
    return view ? scanFrame(view, safeArea()) : null;
  });

  const cameraOn = signal(true);
  const problem = signal<CameraProblem | null>(null);
  const sheetOpen = signal(false);
  const hits = signal<DetectedBarcode[]>([]);
  const results = signal<DetectedBarcode[]>([]);
  const hitsLayer = createMotion();
  let reveal: number | undefined;
  cleanup(() => clearTimeout(reveal));

  const showResults = async () => {
    reveal = undefined;
    results.set(hits());
    sheetOpen.set(true);
    await hitsLayer.play(motion.leave());
    hits.set([]);
    hitsLayer.reset();
  };

  const onScan = (event: { codes: DetectedBarcode[] }) => {
    if (sheetOpen()) return;
    hits.update((known) => withCodes(known, event.codes));
    if (reveal !== undefined) return;
    Haptics.notification("success");
    reveal = setTimeout(showResults, HIGHLIGHT_HOLD);
  };

  const onError = (event: { code: string }) => {
    if (event.code === "EACCES") props.onDenied();
    else if (event.code === "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM") props.onUnavailable();
    else problem.set(event.code === "EBUSY" ? "busy" : "failed");
  };

  // The camera starts again when `active` goes from false to true.
  const retry = () => {
    problem.set(null);
    cameraOn.set(false);
    setTimeout(() => cameraOn.set(true), duration.instant);
  };

  return (
    <View class="flex-1 bg-camera" onLayout={(e) => size.set(e.bounds.size)}>
      <If when={frame()}>
        {(f) => (
          <>
            <ScannerView
              class="absolute inset-0"
              active={cameraOn() && !sheetOpen()}
              formats={scanFormats}
              scanArea={f().region}
              accessibilityLabel="Camera viewfinder"
              onScan={onScan}
              onError={onError}
            />
            <Reticle frame={f} />
          </>
        )}
      </If>
      <View class="pointer-events-none absolute inset-0" style={hitsLayer.style} accessibilityElementsHidden>
        <Each of={hits()} key={codeKey}>
          {(code) => <Highlight code={code} />}
        </Each>
      </View>
      <If when={problem()}>{(kind) => <Notice kind={kind()} onRetry={retry} />}</If>
      <ResultSheet
        open={sheetOpen()}
        codes={results()}
        onClose={() => sheetOpen.set(false)}
      />
    </View>
  );
}

/** The scrim outside the scan frame, the frame's corner brackets and the hint under it. */
function Reticle(props: { frame: () => ScanFrame }) {
  const scrim = createMotion({ enter: motion.fade() });
  const brackets = createMotion({ enter: motion.settle() });
  const hint = createMotion({ enter: motion.rise(duration.fast) });
  const rect = () => props.frame().rect;
  return (
    <View class="pointer-events-none absolute inset-0">
      <View class="absolute inset-0" style={scrim.style} accessibilityElementsHidden>
        <View class="absolute inset-x-0 top-0 bg-scrim" style={{ height: rect().y }} />
        <View class="absolute inset-x-0 bottom-0 bg-scrim" style={{ top: rect().y + rect().height }} />
        <View class="absolute left-0 bg-scrim" style={{ top: rect().y, height: rect().height, width: rect().x }} />
        <View
          class="absolute right-0 bg-scrim"
          style={{ top: rect().y, height: rect().height, left: rect().x + rect().width }}
        />
      </View>
      <View
        class="absolute"
        style={{ left: rect().x, top: rect().y, width: rect().width, height: rect().height, ...brackets.style }}
        accessibilityElementsHidden
      >
        <View class="absolute left-0 top-0 size-8 rounded-tl-(--radius) border-l-4 border-t-4 border-scan-frame" />
        <View class="absolute right-0 top-0 size-8 rounded-tr-(--radius) border-r-4 border-t-4 border-scan-frame" />
        <View class="absolute bottom-0 left-0 size-8 rounded-bl-(--radius) border-b-4 border-l-4 border-scan-frame" />
        <View class="absolute bottom-0 right-0 size-8 rounded-br-(--radius) border-b-4 border-r-4 border-scan-frame" />
      </View>
      <View
        class="absolute inset-x-0 items-center px-6 pt-4"
        style={{ top: rect().y + rect().height, ...hint.style }}
      >
        <Text class="text-center text-base font-medium text-on-camera">Point at a QR code or barcode</Text>
      </View>
    </View>
  );
}

/** A code just read, outlined where the camera saw it. */
function Highlight(props: { code: () => DetectedBarcode }) {
  const appear = createMotion({ enter: motion.pop() });
  const box = () => highlightBox(props.code());
  return (
    <View
      class="absolute rounded-(--radius-sm) border-2 border-detected bg-detected/20"
      style={{ left: box().x, top: box().y, width: box().width, height: box().height, ...appear.style }}
    />
  );
}

/** What went wrong with the camera, over it, with the way to try again. */
function Notice(props: { kind: CameraProblem; onRetry: () => void }) {
  const arrive = createMotion({ enter: motion.rise() });
  const retry = async () => {
    await arrive.play(motion.leave());
    props.onRetry();
  };
  return (
    <View
      class="absolute inset-x-0 bottom-0 px-4"
      style={{ paddingBottom: safeArea().bottom, ...arrive.style }}
      accessibilityLiveRegion="polite"
    >
      <View class="mb-4 gap-4 rounded-(--radius-lg) bg-camera-surface p-4">
        <View class="flex-row items-start gap-3">
          <Icon name="triangle-alert" tone="on-camera" />
          <View class="flex-1 gap-1">
            <Text class="text-base font-semibold text-on-camera">{problems[props.kind].title}</Text>
            <Text class="text-base text-on-camera/80">{problems[props.kind].description}</Text>
          </View>
        </View>
        <Button class="w-full" icon="refresh-cw" onPress={retry}>
          Try Again
        </Button>
      </View>
    </View>
  );
}
