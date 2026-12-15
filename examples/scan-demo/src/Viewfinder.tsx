import { cleanup, createMotion, safeArea, signal, Text, View } from "nsh";
import { Haptics } from "nsh/mobile";
import { type DetectedBarcode, ScanArea, ScannerView } from "nsh-scanner";
import { ResultSheet } from "./ResultSheet";
import { codeKey, highlightBox, scanFormats } from "./scan";
import { Button, duration, Icon, motion } from "./ui";

/** How long the highlights of a code just read show before the result sheet opens (ms). */
const HIGHLIGHT_HOLD = 500;

type CameraProblem = "busy" | "failed";

const problems: Record<CameraProblem, { title: string; description: string }> = {
  busy: { title: "Camera is busy", description: "Another app is using the camera. Close it, then try again." },
  failed: { title: "Camera stopped", description: "Something went wrong with the camera. Try again." },
};

/**
 * The live camera with its scan frame. Reading a code holds the camera's frame until the result sheet closes,
 * highlights the codes in the held frame, then opens the sheet with them. The camera's failures show over it; the
 * ones only the screen can answer (access refused, no camera) go to `onDenied` and `onUnavailable`.
 */
export function Viewfinder(props: { onDenied: () => void; onUnavailable: () => void }) {
  const cameraOn = signal(true);
  const problem = signal<CameraProblem | null>(null);
  const sheetOpen = signal(false);
  /** The camera holds the frame a code was read in, from the read until the sheet closes. */
  const held = signal(false);
  /** The codes read, for the sheet when the held frame shows none (they moved out of the frame). */
  let read: DetectedBarcode[] = [];
  const hits = signal<DetectedBarcode[]>([]);
  const results = signal<DetectedBarcode[]>([]);
  const hitsLayer = createMotion();
  let reveal: number | undefined;
  cleanup(() => clearTimeout(reveal));

  const showResults = async (codes: DetectedBarcode[]) => {
    reveal = undefined;
    results.set(codes);
    sheetOpen.set(true);
    await hitsLayer.play(motion.leave());
    hits.set([]);
    hitsLayer.reset();
  };

  const onScan = (event: { codes: DetectedBarcode[] }) => {
    if (held()) return;
    read = event.codes;
    held.set(true);
    Haptics.notification("success");
  };

  // Highlighted where the held frame shows them. A held frame showing none gets no highlight (the codes read may
  // have moved anywhere since): the sheet opens at once.
  const onPaused = (event: { codes: DetectedBarcode[] }) => {
    if (!held() || sheetOpen()) return;
    if (event.codes.length === 0) {
      void showResults(read);
      return;
    }
    hits.set(event.codes);
    reveal = setTimeout(() => void showResults(event.codes), HIGHLIGHT_HOLD);
  };

  const onError = (event: { code: string }) => {
    if (event.code === "EACCES") props.onDenied();
    else if (event.code === "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM") props.onUnavailable();
    else problem.set(event.code === "EBUSY" ? "busy" : "failed");
  };

  // The camera starts again when `active` goes from false to true.
  const retry = () => {
    problem.set(null);
    held.set(false);
    cameraOn.set(false);
    setTimeout(() => cameraOn.set(true), duration.instant);
  };

  return (
    <View class="flex-1 bg-camera">
      {/* The frame is centered in what the system's insets leave, with room for the hint above and below it. */}
      <ScannerView
        class="absolute inset-0 items-center justify-center pb-[calc(env(safe-area-inset-bottom)+56px)] pl-[env(safe-area-inset-left)] pr-[env(safe-area-inset-right)] pt-[calc(env(safe-area-inset-top)+56px)]"
        active={cameraOn()}
        paused={held()}
        formats={scanFormats}
        accessibilityLabel="Camera viewfinder"
        onScan={onScan}
        onPaused={onPaused}
        onError={onError}
      >
        <Reticle />
        <View class="pointer-events-none absolute inset-0" style={hitsLayer.style} accessibilityElementsHidden>
          <Each of={hits()} key={codeKey}>
            {(code) => <Highlight code={code} />}
          </Each>
        </View>
      </ScannerView>
      <If when={problem()}>{(kind) => <Notice kind={kind()} onRetry={retry} />}</If>
      <ResultSheet
        open={sheetOpen()}
        codes={results()}
        onClose={() => {
          sheetOpen.set(false);
          held.set(false);
        }}
      />
    </View>
  );
}

/**
 * The scan frame: what the camera reads, with the scrim outside it, its corner brackets and the hint under it.
 * Portrait gets a square across most of the width; landscape a frame as tall as the room and up to 1.5 times as
 * wide, which barcodes fill better.
 */
function Reticle() {
  const scrim = createMotion({ enter: motion.fade() });
  const brackets = createMotion({ enter: motion.settle() });
  const hint = createMotion({ enter: motion.rise(duration.fast) });
  return (
    <ScanArea
      testID="scan-frame"
      class="pointer-events-none aspect-square w-[72%] landscape:aspect-3/2 landscape:h-full landscape:max-w-[72%] landscape:w-auto"
      maskClass="bg-scrim"
      maskStyle={scrim.style}
    >
      <View class="absolute inset-0" style={brackets.style} accessibilityElementsHidden>
        <View class="absolute left-0 top-0 size-8 rounded-tl-(--radius) border-l-4 border-t-4 border-scan-frame" />
        <View class="absolute right-0 top-0 size-8 rounded-tr-(--radius) border-r-4 border-t-4 border-scan-frame" />
        <View class="absolute bottom-0 left-0 size-8 rounded-bl-(--radius) border-b-4 border-l-4 border-scan-frame" />
        <View class="absolute bottom-0 right-0 size-8 rounded-br-(--radius) border-b-4 border-r-4 border-scan-frame" />
      </View>
      <View class="absolute inset-x-0 top-full items-center pt-4" style={hint.style}>
        <Text class="text-center text-base font-medium text-on-camera">Point at a QR code or barcode</Text>
      </View>
    </ScanArea>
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
