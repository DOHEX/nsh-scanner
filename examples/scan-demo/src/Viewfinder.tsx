import { announce, cleanup, createMotion, effect, safeArea, signal, Text, View, windowSize } from "nsh";
import { BackHandler, Haptics } from "nsh/mobile";
import { type DetectedBarcode, ScanArea, ScannerView } from "nsh-scanner";
import { ResultSheet } from "./ResultSheet";
import {
  codeKey,
  codeLabel,
  highlightBox,
  MARKER_TARGET,
  type MarkerSpot,
  markerSpots,
  scanFormats,
  zoomStops,
} from "./scan";
import { Button, duration, Icon, IconButton, IconToggle, motion, Segmented, toast, transition } from "./ui";

/**
 * How long the camera runs on after the first code is read before it holds its frame (ms): the other codes the user
 * is framing come in meanwhile, and the frame held is the newest with codes.
 */
const SETTLE = 300;

/** How long the highlights of a code just read show before the result sheet opens (ms). */
const HIGHLIGHT_HOLD = 500;

/** How long the codes the user turned down are not taken again (ms): the camera tells those still in view anew. */
const DECLINED_HOLD = 2000;

/** How far apart the markers of the codes to choose come in, in reading order (ms). */
const MARKER_STAGGER = 40;

type CameraProblem = "busy" | "failed";

const problems: Record<CameraProblem, { title: string; description: string }> = {
  busy: { title: "Camera is busy", description: "Another app is using the camera. Close it, then try again." },
  failed: { title: "Camera stopped", description: "Something went wrong with the camera. Try again." },
};

/**
 * The live camera with its scan frame. Reading a code holds the camera's frame a moment later (`SETTLE`) until the
 * result sheet closes, highlights the code in the held frame, then opens the sheet with it; several codes in the held
 * frame are marked for the user to choose one, or cancel, and closing the sheet of the code chosen brings the choice
 * back ("Scan Again" goes live). What is drawn over the held frame moves with it when the phone turns. The torch, the
 * zoom and the switch to the other camera show as the camera has them (`onReady`). The camera's failures show over it;
 * the ones only the screen can answer (access refused, no camera) go to `onDenied` and `onUnavailable`.
 */
export function Viewfinder(props: { onDenied: () => void; onUnavailable: () => void }) {
  const cameraOn = signal(true);
  /** The camera's picture showed: the scan frame comes in with it. */
  const ready = signal(false);
  const problem = signal<CameraProblem | null>(null);
  /** The torch is asked for; `canLight`: the camera running has one. */
  const light = signal(false);
  const canLight = signal(false);
  /** The zoom asked for, one of `zooms`: those the camera running goes to. */
  const zoom = signal(1);
  const zooms = signal([1]);
  /** The front camera is asked for; `hasFront`: the device may have one (until it says it has none). */
  const front = signal(false);
  const hasFront = signal(true);
  const sheetOpen = signal(false);
  /** The camera holds the frame a code was read in, from the read until the sheet closes. */
  const held = signal(false);
  /** The codes read, for the sheet when the held frame shows none (they moved out of the frame). */
  let read: DetectedBarcode[] = [];
  /** The camera runs on after a code was read, until it holds its frame. */
  let settle: number | undefined;
  cleanup(() => clearTimeout(settle));
  const hits = signal<DetectedBarcode[]>([]);
  const results = signal<DetectedBarcode[]>([]);
  const hitsLayer = createMotion();
  let reveal: number | undefined;
  cleanup(() => clearTimeout(reveal));
  /** The codes of the held frame the user chooses among; none while not choosing. */
  const picks = signal<DetectedBarcode[]>([]);
  const picker = createMotion();
  /** A choice was taken: its markers are leaving. */
  let settling = false;
  /** The markers leaving after a choice, until they are gone. */
  let leaving = Promise.resolve();
  /** The sheet shows a code chosen among several: closing it brings the choice back. */
  let chose = false;
  /** The codes of the held frame, where it shows them now, for the choice to come back with. */
  let heldCodes: DetectedBarcode[] = [];
  /** The codes the user turned down, by key, with when they may be taken again (ms since the epoch). */
  const declined = new Map<string, number>();
  const wanted = (codes: DetectedBarcode[]) => {
    const now = Date.now();
    return codes.filter((code) => (declined.get(codeKey(code)) ?? 0) <= now);
  };

  const showResults = async (codes: DetectedBarcode[]) => {
    reveal = undefined;
    results.set(codes);
    sheetOpen.set(true);
    await hitsLayer.play(motion.leave());
    hits.set([]);
    hitsLayer.reset();
  };

  const hold = () => {
    settle = undefined;
    held.set(true);
    Haptics.notification("success");
  };

  const onScan = (event: { codes: DetectedBarcode[] }) => {
    if (held()) return;
    const codes = wanted(event.codes);
    if (codes.length === 0) return;
    if (settle !== undefined) {
      read = [...read, ...codes];
      return;
    }
    read = codes;
    settle = setTimeout(hold, SETTLE);
  };

  // Highlighted where the held frame shows it; several are marked to choose from. A held frame showing none gets no
  // highlight (the codes read may have moved anywhere since): the sheet opens at once.
  const onPaused = (event: { codes: DetectedBarcode[] }) => {
    if (!held() || sheetOpen()) return;
    const codes = wanted(event.codes);
    heldCodes = codes;
    if (codes.length === 0) {
      void showResults(read);
      return;
    }
    if (codes.length > 1) {
      picks.set(codes);
      announce(`${codes.length} codes. Choose one.`);
      return;
    }
    hits.set(codes);
    reveal = setTimeout(() => void showResults(codes), HIGHLIGHT_HOLD);
  };

  // The phone turned while held: the frame turns with it, and what is drawn over it moves to its codes' new places.
  const onPausedLayout = (event: { codes: DetectedBarcode[] }) => {
    if (!held()) return;
    const codes = wanted(event.codes);
    heldCodes = codes;
    if (settling) return;
    if (picks().length > 0) picks.set(codes);
    else if (hits().length > 0) hits.set(codes);
  };

  // The sheet opens with the code chosen while the markers leave.
  const choose = (code: DetectedBarcode) => {
    if (settling) return;
    settling = true;
    chose = true;
    results.set([code]);
    sheetOpen.set(true);
    leaving = (async () => {
      await picker.play(motion.leave());
      picks.set([]);
      picker.reset();
      settling = false;
    })();
  };

  // Closing the sheet of a code chosen among several brings the choice back, over the same held frame; else the
  // camera goes on.
  const dismiss = async () => {
    sheetOpen.set(false);
    if (!chose) {
      held.set(false);
      return;
    }
    chose = false;
    await leaving;
    if (!held()) return;
    picks.set(heldCodes);
    announce(`${heldCodes.length} codes. Choose one.`);
  };

  const scanAgain = () => {
    chose = false;
    sheetOpen.set(false);
    held.set(false);
  };

  // The camera goes on once the markers left, with the codes turned down left alone a while.
  const cancel = async () => {
    if (settling) return;
    settling = true;
    const until = Date.now() + DECLINED_HOLD;
    for (const code of picks()) declined.set(codeKey(code), until);
    await picker.play(motion.leave());
    picks.set([]);
    picker.reset();
    settling = false;
    held.set(false);
  };

  // Android's back cancels a choice (the sheet, a modal, takes it first while open).
  BackHandler.on("press", () => {
    if (picks().length === 0) return false;
    void cancel();
    return true;
  });

  // Each camera start tells what this camera has; a zoom it does not go to falls back to the most it does.
  const onReady = (event: { torch: boolean; maxZoom: number }) => {
    const stops = zoomStops(event.maxZoom);
    canLight.set(event.torch);
    zooms.set(stops);
    zoom.set(Math.min(zoom(), stops[stops.length - 1]));
    ready.set(true);
  };

  // The other camera starts; the torch goes off with the camera it lit.
  const flip = () => {
    light.set(false);
    front.set(!front());
  };

  const onError = (event: { code: string }) => {
    clearTimeout(settle);
    settle = undefined;
    // No front camera: the back one starts again, and the switch goes.
    if (event.code === "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM" && front()) {
      front.set(false);
      hasFront.set(false);
      toast("This device has no front camera", "failed");
      return;
    }
    if (event.code === "EACCES") props.onDenied();
    else if (event.code === "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM") props.onUnavailable();
    else problem.set(event.code === "EBUSY" ? "busy" : "failed");
  };

  // The camera starts again when `active` goes from false to true.
  const retry = () => {
    problem.set(null);
    picks.set([]);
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
        torch={light()}
        zoom={zoom()}
        facing={front() ? "front" : "back"}
        accessibilityLabel="Camera viewfinder"
        onReady={onReady}
        onScan={onScan}
        onPaused={onPaused}
        onPausedLayout={onPausedLayout}
        onError={onError}
      >
        <Reticle ready={ready()} choosing={picks().length > 0} />
        <View class="pointer-events-none absolute inset-0" style={hitsLayer.style} accessibilityElementsHidden>
          <Each of={hits()} key={codeKey}>
            {(code) => <Highlight code={code} />}
          </Each>
        </View>
        <If when={picks().length > 0}>
          <View class="absolute inset-0" style={picker.style}>
            <Each of={markerSpots(picks())} key={(spot) => codeKey(spot.code)}>
              {(spot, index) => (
                <Marker spot={spot()} delay={index() * MARKER_STAGGER} onPress={() => choose(spot().code)} />
              )}
            </Each>
            <CancelChoice delay={(picks().length - 1) * MARKER_STAGGER} onPress={() => void cancel()} />
          </View>
        </If>
      </ScannerView>
      <If when={ready() && !problem()}>
        <CameraControls
          hidden={held()}
          light={canLight() ? light() : null}
          onLight={(on) => light.set(on)}
          zooms={zooms()}
          zoom={zoom()}
          onZoom={(next) => zoom.set(next)}
          front={hasFront() ? front() : null}
          onFlip={flip}
        />
      </If>
      <If when={problem()}>{(kind) => <Notice kind={kind()} onRetry={retry} />}</If>
      <ResultSheet open={sheetOpen()} codes={results()} onDismiss={() => void dismiss()} onScanAgain={scanAgain} />
    </View>
  );
}

/**
 * The scan frame: what the camera reads, with the scrim outside it, its corner brackets and the hint under it, which
 * come in once the camera's picture shows (`ready`); the part read is the frame's from the start. Portrait gets a
 * square across most of the width; landscape a frame as tall as the room and up to 1.5 times as wide, which barcodes
 * fill better.
 */
function Reticle(props: { ready: boolean; choosing: boolean }) {
  const scrim = createMotion();
  effect(() => {
    if (props.ready) void scrim.play(motion.fade());
  });
  return (
    <ScanArea
      testID="scan-frame"
      class="pointer-events-none aspect-square w-[72%] landscape:aspect-3/2 landscape:h-full landscape:max-w-[72%] landscape:w-auto"
      maskClass={props.ready ? "bg-scrim" : null}
      maskStyle={scrim.style}
    >
      <If when={props.ready}>
        <FrameMarks choosing={props.choosing} />
      </If>
    </ScanArea>
  );
}

/** The scan frame's corner brackets and the hint under it, arriving as they mount. */
function FrameMarks(props: { choosing: boolean }) {
  const brackets = createMotion({ enter: motion.settle() });
  const hint = createMotion({ enter: motion.rise(duration.fast) });
  // The hint says what to do now: its new text rises in.
  let first = true;
  effect(() => {
    void props.choosing;
    if (first) {
      first = false;
      return;
    }
    void hint.play(motion.relabel());
  });
  return (
    <View class="absolute inset-0">
      <View class="absolute inset-0" style={brackets.style} accessibilityElementsHidden>
        <View class="absolute left-0 top-0 size-8 rounded-tl-(--radius) border-l-4 border-t-4 border-scan-frame" />
        <View class="absolute right-0 top-0 size-8 rounded-tr-(--radius) border-r-4 border-t-4 border-scan-frame" />
        <View class="absolute bottom-0 left-0 size-8 rounded-bl-(--radius) border-b-4 border-l-4 border-scan-frame" />
        <View class="absolute bottom-0 right-0 size-8 rounded-br-(--radius) border-b-4 border-r-4 border-scan-frame" />
      </View>
      <View class="absolute inset-x-0 top-full items-center pt-4" style={hint.style}>
        <Text class="text-center text-base font-medium text-on-camera">
          {props.choosing ? "Choose a code" : "Point at a QR code or barcode"}
        </Text>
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

/** A code of the held frame to choose, marked at its center: the press opens it. */
function Marker(props: { spot: MarkerSpot; delay: number; onPress: () => void }) {
  const appear = createMotion({ enter: motion.pop(props.delay) });
  return (
    <View
      class="absolute items-center justify-center"
      style={{
        left: props.spot.x - MARKER_TARGET / 2,
        top: props.spot.y - MARKER_TARGET / 2,
        width: MARKER_TARGET,
        height: MARKER_TARGET,
        ...appear.style,
      }}
    >
      <IconButton
        icon="arrow-right"
        label={codeLabel(props.spot.code)}
        variant="detected"
        size="sm"
        onPress={props.onPress}
      />
    </View>
  );
}

/**
 * The camera's controls: in a row along the bottom in portrait, a column along the trailing edge in landscape, out of
 * the scan frame's way. The torch (`light`: on or off, `null` on a camera without one) leads, the zoom stops sit in
 * the middle when there are several, and the switch to the other camera (`front`: which one runs, `null` on a device
 * with no front camera) trails; each keeps its lane when another is missing. They arrive with the scan frame and step
 * aside while the frame is held (`hidden`), when nothing they change would show.
 */
function CameraControls(props: {
  hidden: boolean;
  light: boolean | null;
  onLight: (on: boolean) => void;
  zooms: number[];
  zoom: number;
  onZoom: (zoom: number) => void;
  front: boolean | null;
  onFlip: () => void;
}) {
  const arrive = createMotion({ enter: motion.rise(duration.fast) });
  return (
    <View
      class="pointer-events-none absolute inset-x-0 bottom-0 items-center justify-center pb-[calc(env(safe-area-inset-bottom)+24px)] landscape:left-auto landscape:top-0 landscape:pb-[env(safe-area-inset-bottom)] landscape:pr-[calc(env(safe-area-inset-right)+24px)]"
      style={arrive.style}
    >
      <View
        class={`flex-row items-center gap-4 transition landscape:flex-col ${props.hidden ? "" : "pointer-events-auto"}`}
        style={{ opacity: props.hidden ? 0 : 1, ...transition("base", props.hidden ? "in" : "out") }}
        accessibilityElementsHidden={props.hidden}
      >
        <View class="size-12">
          <If when={props.light !== null}>
            <IconToggle
              icon={props.light ? "flashlight" : "flashlight-off"}
              label="Flashlight"
              pressed={props.light === true}
              onChange={props.onLight}
            />
          </If>
        </View>
        <If when={props.zooms.length > 1}>
          <Segmented
            label="Zoom"
            segments={props.zooms.map((zoom) => ({ value: zoom, label: `${zoom}×`, accessibilityLabel: `${zoom}× zoom` }))}
            value={props.zoom}
            onChange={props.onZoom}
            vertical={windowSize().width > windowSize().height}
          />
        </If>
        <View class="size-12">
          <If when={props.front !== null}>
            <IconButton
              icon="switch-camera"
              label={props.front ? "Use back camera" : "Use front camera"}
              onPress={props.onFlip}
            />
          </If>
        </View>
      </View>
    </View>
  );
}

/** Leaves the choice, in the view's top-left corner, above the scan frame. */
function CancelChoice(props: { delay: number; onPress: () => void }) {
  const appear = createMotion({ enter: motion.pop(props.delay) });
  return (
    <View
      class="absolute left-0 top-0 pl-6 pt-1"
      style={{ marginLeft: safeArea().left, marginTop: safeArea().top, ...appear.style }}
    >
      <IconButton icon="x" label="Cancel" onPress={props.onPress} />
    </View>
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
