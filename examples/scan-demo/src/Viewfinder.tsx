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

const SETTLE = 300;

const HIGHLIGHT_HOLD = 500;

const DECLINED_HOLD = 2000;

const MARKER_STAGGER = 40;

type CameraProblem = "busy" | "failed";

const problems: Record<CameraProblem, { title: string; description: string }> = {
  busy: { title: "Camera is busy", description: "Another app is using the camera. Close it, then try again." },
  failed: { title: "Camera stopped", description: "Something went wrong with the camera. Try again." },
};

export function Viewfinder(props: { onDenied: () => void; onUnavailable: () => void }) {
  const cameraOn = signal(true);
  const ready = signal(false);
  const problem = signal<CameraProblem | null>(null);
  const light = signal(false);
  const canLight = signal(false);
  const zoom = signal(1);
  const zooms = signal([1]);
  const front = signal(false);
  const canSwitch = signal(true);
  const sheetOpen = signal(false);
  const held = signal(false);
  let read: DetectedBarcode[] = [];
  let settle: number | undefined;
  cleanup(() => clearTimeout(settle));
  const hits = signal<DetectedBarcode[]>([]);
  const results = signal<DetectedBarcode[]>([]);
  const hitsLayer = createMotion();
  let reveal: number | undefined;
  cleanup(() => clearTimeout(reveal));
  const picks = signal<DetectedBarcode[]>([]);
  const picker = createMotion();
  let settling = false;
  let leaving = Promise.resolve();
  let chose = false;
  let heldCodes: DetectedBarcode[] = [];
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

  const onPausedLayout = (event: { codes: DetectedBarcode[] }) => {
    if (!held()) return;
    const codes = wanted(event.codes);
    heldCodes = codes;
    if (settling) return;
    if (picks().length > 0) picks.set(codes);
    else if (hits().length > 0) hits.set(codes);
  };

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

  BackHandler.on("press", () => {
    if (picks().length === 0) return false;
    void cancel();
    return true;
  });

  const onReady = (event: { torch: boolean; maxZoom: number }) => {
    const stops = zoomStops(event.maxZoom);
    canLight.set(event.torch);
    zooms.set(stops);
    zoom.set(Math.min(zoom(), stops[stops.length - 1]));
    ready.set(true);
  };

  const cancelPendingScan = () => {
    clearTimeout(settle);
    settle = undefined;
    read = [];
  };

  const flip = () => {
    cancelPendingScan();
    light.set(false);
    front.set(!front());
  };

  const onError = (event: { code: string }) => {
    if (event.code === "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM" && canSwitch() && (!ready() || front())) {
      canSwitch.set(false);
      if (front()) toast("This device has no front camera", "failed");
      flip();
      return;
    }
    cancelPendingScan();
    if (event.code === "EACCES") props.onDenied();
    else if (event.code === "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM") props.onUnavailable();
    else problem.set(event.code === "EBUSY" ? "busy" : "failed");
  };

  const retry = () => {
    problem.set(null);
    picks.set([]);
    held.set(false);
    cameraOn.set(false);
    setTimeout(() => cameraOn.set(true), duration.instant);
  };

  return (
    <View class="flex-1 bg-camera">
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
          front={canSwitch() ? front() : null}
          onFlip={flip}
        />
      </If>
      <If when={problem()}>{(kind) => <Notice kind={kind()} onRetry={retry} />}</If>
      <ResultSheet open={sheetOpen()} codes={results()} onDismiss={() => void dismiss()} onScanAgain={scanAgain} />
    </View>
  );
}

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

function FrameMarks(props: { choosing: boolean }) {
  const brackets = createMotion({ enter: motion.settle() });
  const hint = createMotion({ enter: motion.rise(duration.fast) });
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
