# Recipes

Common screens built on `ScannerView`, in TSX. The [README](https://github.com/DOHEX/nsh-scanner/blob/main/README.md)
documents the API they use; [`examples/scan-demo`](https://github.com/DOHEX/nsh-scanner/tree/main/examples/scan-demo)
puts most of them together in one app.

### A scan frame with corner brackets

```tsx
<ScanArea class="pointer-events-none aspect-square w-[72%]" maskClass="bg-black/50">
  <View class="absolute left-0 top-0 size-8 rounded-tl-lg border-l-4 border-t-4 border-white" />
  <View class="absolute right-0 top-0 size-8 rounded-tr-lg border-r-4 border-t-4 border-white" />
  <View class="absolute bottom-0 left-0 size-8 rounded-bl-lg border-b-4 border-l-4 border-white" />
  <View class="absolute bottom-0 right-0 size-8 rounded-br-lg border-b-4 border-r-4 border-white" />
  <View class="absolute inset-x-0 top-full items-center pt-4">
    <Text class="text-white">Point at a QR code</Text>
  </View>
</ScanArea>
```

In a real app, use your theme's tokens instead of `black` and `white`.

### Show a result, then scan again

A code that stays in view is not reported again, so a dialog that just closes would never see the same code twice.
Pause instead: the frame holds while the dialog shows, and every code in view is new once you go on.

```tsx
const held = signal(false);

<ScannerView
  paused={held()}
  onScan={() => held.set(true)}
  onPaused={({ codes }) => showResults(codes, () => held.set(false))}
/>;
```

- Draw over the held frame from `onPaused`'s codes: `onScan`'s may be a frame or two older and have moved.
- If `onPaused` has no codes, there is nothing to draw over: show `onScan`'s codes without highlights.
- If the user rotates the phone while paused, `onPausedLayout` gives the same codes at their new places. Move your
  highlights there; don't open anything again.
- Pausing on the first `onScan` holds the moment the first code appeared. If the user may be framing several codes,
  pause a moment later (the demo waits 300 ms), and `onPaused` will report all of them.

### Accept only your own codes

Pairing with a device, joining a room: only codes your app made mean anything. Act on those and let the others pass;
the camera keeps reading, and each code is reported once while it stays in view, so a wrong one shows its hint once.

```tsx
const PREFIX = "myapp-pair:";
const hint = signal("Point at the pairing code");

<ScannerView
  class="flex-1"
  onScan={({ codes }) => {
    const pairing = codes.find((code) => code.rawValue.startsWith(PREFIX));
    if (pairing) pair(pairing.rawValue.slice(PREFIX.length));
    else hint.set("That's not a pairing code");
  }}
>
  <Text class="absolute bottom-8 self-center text-white">{hint()}</Text>
</ScannerView>;
```

- Narrow `formats` first: a format you don't read costs nothing.
- While `pair` runs, set `paused` (or `active={false}`) so a second read can't start it again.

### Zoom stops the camera has

`onReady` tells each camera's `maxZoom` at every start, and the front camera's is often 1. Offer the stops it reaches,
and bring the zoom back within them when the camera changes.

```tsx
const zoom = signal(1);
const stops = signal([1]);

<ScannerView
  class="flex-1"
  zoom={zoom()}
  onReady={({ maxZoom }) => {
    const reach = [1, 2, 4].filter((stop) => stop <= maxZoom);
    stops.set(reach);
    zoom.set(Math.min(zoom(), reach[reach.length - 1]));
  }}
>
  <If when={stops().length > 1}>
    <View class="absolute bottom-8 flex-row gap-2 self-center">
      <Each of={stops()}>
        {(stop) => (
          <Button onPress={() => zoom.set(stop())}>
            <Text class="text-white">{`${stop()}×`}</Text>
          </Button>
        )}
      </Each>
    </View>
  </If>
</ScannerView>;
```

The torch works the same way: a button only while `onReady`'s `torch` is true ([Camera controls](https://github.com/DOHEX/nsh-scanner/blob/main/README.md#camera-controls)).

### Tell the user what went wrong

Each error code needs its own answer. Only `EACCES` is the user's to fix, in the system settings; send nobody there
for the others.

```tsx
import { effect, lifecycle, signal, untracked } from "nsh";
import { AppSettings } from "nsh/mobile";
import { ScannerView, Scanner } from "nsh-scanner";

const messages: Record<string, string> = {
  EACCES: "Allow the camera for this app in Settings to scan.",
  EBUSY: "Another app is using the camera. Close it, then try again.",
  ERR_FEATURE_UNAVAILABLE_ON_PLATFORM: "This device has no camera to scan with.",
  ERR_PERMISSION_UNDECLARED: "This build of the app can't use the camera.",
};
// Only the settings or a new build fix these: no Try Again.
const final = ["EACCES", "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM", "ERR_PERMISSION_UNDECLARED"];

const problem = signal<string | null>(null);

// Back from Settings with the camera allowed: start again.
effect(() => {
  if (lifecycle() === "active" && untracked(problem) === "EACCES" && Scanner.access() === "granted") {
    problem.set(null);
  }
});

<ScannerView class="flex-1" active={problem() === null} onError={({ code }) => problem.set(code)}>
  <If when={problem()}>
    {(code) => (
      <View class="absolute inset-x-4 bottom-8 gap-3">
        <Text class="text-white">{messages[code()] ?? "The camera stopped. Try again."}</Text>
        <If when={code() === "EACCES"}>
          <Button onPress={() => void AppSettings.open()}>
            <Text class="text-white">Open Settings</Text>
          </Button>
        </If>
        <If when={!final.includes(code())}>
          <Button onPress={() => problem.set(null)}>
            <Text class="text-white">Try Again</Text>
          </Button>
        </If>
      </View>
    )}
  </If>
</ScannerView>;
```

- `active={problem() === null}` makes Try Again restart the camera: it starts when `active` turns true again.
- `EIO`, and codes later releases add, get the default message and Try Again.
- To ask before the camera ever starts, check `Scanner.access()` first, as
  [`examples/scan-demo`](https://github.com/DOHEX/nsh-scanner/tree/main/examples/scan-demo) does.
