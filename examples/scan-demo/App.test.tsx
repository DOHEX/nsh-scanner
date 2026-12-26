import type { DetectedBarcode } from "nsh-scanner";
import { type App, expect, open, test } from "nsh/test";
import { scanFormats } from "./src/scan";

const CAMERA = "nsh-scanner/camera";

const camera = (access: string) => ({
  "nsh-scanner": {
    "Scanner.available": true,
    "Scanner.access": access,
    "Scanner.requestAccess": "granted",
  },
});

const code = (rawValue: string, x: number, y: number): DetectedBarcode => ({
  rawValue,
  bytes: Uint8Array.from(rawValue, (c) => c.charCodeAt(0)),
  format: "qr_code",
  gs1: false,
  boundingBox: { x: x - 20, y: y - 20, width: 40, height: 40 },
  points: [],
});

const show = (app: App, codes: Partial<DetectedBarcode>[]) => app.fake(CAMERA, "show", [codes]);

const lens = async (app: App) =>
  ((await app.fake(CAMERA, "views")) as { paused: boolean; torch: boolean; zoom: number; facing: string }[])[0];

const held = async (app: App) => (await lens(app)).paused;

const on = (app: App, selector: string) => app.accessibility(selector)?.pressed === "true";

const middle = (app: App, selector: string) => {
  const box = app.layout(selector)!;
  return [box.x + box.width / 2, box.y + box.height / 2];
};

const pair = [code("https://nsh.dev/a", 95, 400), code("https://nsh.dev/b", 275, 400)];
const markerA = "label:QR code, https://nsh.dev/a";
const markerB = "label:QR code, https://nsh.dev/b";

test("a device with no camera says so", async () => {
  const app = await open("./App.tsx", { modules: { "nsh-scanner": { "Scanner.available": false } } });
  await app.waitFor("No camera to scan with");
  expect(app.shows("label:Camera viewfinder")).toBe(false);
});

test("allowing the camera starts scanning", async () => {
  const app = await open("./App.tsx", { platform: "android", modules: camera("notDetermined") });
  await app.waitFor("Scan with your camera");
  expect(app.shows("label:Camera viewfinder")).toBe(false);
  await app.press("Allow Camera");
  await app.waitFor("label:Camera viewfinder");
  await app.waitFor("Point at a QR code or barcode");
});

test("the scan frame is a square in portrait and wide in landscape, with room for the hint", async () => {
  const app = await open("./App.tsx", { platform: "android", modules: camera("granted"), width: 400, height: 890 });
  await app.waitFor("Point at a QR code or barcode");
  const portrait = app.layout("id:scan-frame")!;
  expect(portrait.width).toBe(400 * 0.72);
  expect(portrait.height).toBe(portrait.width);
  expect(Math.abs(portrait.x + portrait.width / 2 - 200)).toBeLessThan(0.5);
  expect(Math.abs(portrait.y + portrait.height / 2 - 445)).toBeLessThan(0.5);
  await app.setViewport(890, 400);
  await app.waitUntil(() => app.layout("id:scan-frame")!.width > app.layout("id:scan-frame")!.height);
  const landscape = app.layout("id:scan-frame")!;
  expect(landscape.height).toBe(400 - 2 * 56);
  expect(landscape.width).toBe(landscape.height * 1.5);
  expect(Math.abs(landscape.x + landscape.width / 2 - 445)).toBeLessThan(0.5);
});

test("a refused camera leads to Settings", async () => {
  let opened = 0;
  const app = await open("./App.tsx", {
    platform: "android",
    modules: {
      ...camera("denied"),
      "nsh/mobile": {
        "AppSettings.open": () => {
          opened += 1;
          return { opened: true };
        },
      },
    },
  });
  await app.waitFor("Camera access is off");
  await app.press("Open Settings");
  await app.waitUntil(() => opened === 1);
});

test("a code the camera reads holds the frame and opens its result; Scan Again scans on", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("Point at a QR code or barcode");
  await show(app, [{ rawValue: "https://nsh.dev" }]);
  await app.waitFor("Scanned code");
  expect(app.shows("text:https://nsh.dev")).toBe(true);
  expect(await app.fake(CAMERA, "views")).toEqual([
    { running: true, paused: true, formats: scanFormats, torch: false, zoom: 1, facing: "back", tapToFocus: true },
  ]);
  await show(app, []);
  await app.press("Scan Again");
  await app.waitFor("Scanned code", { state: "gone" });
  await app.wait(600);
  expect(await held(app)).toBe(false);
});

test("several codes are marked to choose one; closing its sheet brings the choice back", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("Point at a QR code or barcode");
  await show(app, pair);
  await app.waitFor("Choose a code");
  expect(middle(app, markerA)).toEqual([95, 400]);
  expect(middle(app, markerB)).toEqual([275, 400]);

  await app.press(markerB);
  await app.waitFor("Scanned code");
  expect(app.shows("text:https://nsh.dev/b")).toBe(true);
  expect(app.shows("text:https://nsh.dev/a")).toBe(false);
  await show(app, []);
  await app.back();
  await app.waitFor(markerA);
  expect(await held(app)).toBe(true);

  await app.press("label:Cancel");
  await app.waitFor(markerA, { state: "gone" });
  await app.waitFor("Point at a QR code or barcode");
  await show(app, pair);
  await app.wait(1000);
  expect(app.shows("Choose a code")).toBe(false);
  expect(await held(app)).toBe(false);
});

test("the markers move with their codes when the phone turns", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("Point at a QR code or barcode");
  await show(app, pair);
  await app.waitFor("Choose a code");
  await app.setViewport(844, 390);
  await app.fake(CAMERA, "layout", [[code("https://nsh.dev/a", 320, 195), code("https://nsh.dev/b", 520, 195)]]);
  await app.waitUntil(() => middle(app, markerA)[0] === 320);
  expect(middle(app, markerA)).toEqual([320, 195]);
  expect(middle(app, markerB)).toEqual([520, 195]);
});

test("the torch, the zoom and the front camera are a press away", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("label:Flashlight");
  expect(on(app, "label:Flashlight")).toBe(false);
  expect(on(app, "label:1× zoom")).toBe(true);
  await app.press("label:Flashlight");
  await app.waitUntil(() => on(app, "label:Flashlight"));
  await app.press("label:2× zoom");
  await app.waitUntil(() => on(app, "label:2× zoom"));
  expect(on(app, "label:1× zoom")).toBe(false);
  expect(await lens(app)).toMatchObject({ torch: true, zoom: 2, facing: "back" });
  await app.press("label:Use front camera");
  await app.waitFor("label:Flashlight", { state: "gone" });
  expect(await lens(app)).toMatchObject({ torch: false, zoom: 2, facing: "front" });
  await app.press("label:Use back camera");
  await app.waitFor("label:Flashlight");
  expect(on(app, "label:Flashlight")).toBe(false);
  expect(await lens(app)).toMatchObject({ torch: false, zoom: 2, facing: "back" });
});

test("switching cameras cancels a pending result from the previous camera", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("label:Use front camera");
  await show(app, [{ rawValue: "previous" }]);
  await show(app, []);
  await app.press("label:Use front camera");
  await app.waitFor("label:Use back camera");
  await app.wait(500);
  expect(await held(app)).toBe(false);
  await show(app, [{ rawValue: "current" }]);
  await app.waitFor("text:current");
  expect(app.shows("text:previous")).toBe(false);
});

test("a front-only device starts scanning without a camera switch", async () => {
  const app = await open("./App.tsx", { modules: camera("notDetermined") });
  await app.waitFor("Allow Camera");
  await app.fake(CAMERA, "device", [{ back: false }]);
  await app.press("Allow Camera");
  await app.waitFor("Point at a QR code or barcode");
  expect(await lens(app)).toMatchObject({ facing: "front", running: true });
  expect(app.shows("label:Use back camera")).toBe(false);
  expect(app.shows("label:Use front camera")).toBe(false);
  await show(app, [{ rawValue: "front-only" }]);
  await app.waitFor("Scanned code");
  expect(app.shows("text:front-only")).toBe(true);
});

test("if neither direction works the demo stops trying", async () => {
  const app = await open("./App.tsx", { modules: camera("notDetermined") });
  await app.waitFor("Allow Camera");
  await app.fake(CAMERA, "device", [{ back: false, front: false }]);
  await app.press("Allow Camera");
  await app.waitFor("No camera to scan with");
  expect(await app.fake(CAMERA, "views")).toEqual([]);
});

test("a camera with no torch, zoom or front camera shows no buttons for them", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("label:Use front camera");
  await app.fake(CAMERA, "device", [{ torch: false, maxZoom: 1, front: false }]);
  await app.press("label:Use front camera");
  await app.waitFor("This device has no front camera");
  await app.waitFor("label:Use front camera", { state: "gone" });
  await app.waitFor("label:Flashlight", { state: "gone" });
  expect(app.shows("label:1× zoom")).toBe(false);
  expect((await lens(app)).facing).toBe("back");
  await show(app, [{ rawValue: "https://nsh.dev" }]);
  await app.waitFor("Scanned code");
});

test("a camera another app took says so, and Try Again runs it again", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("Point at a QR code or barcode");
  await app.fake(CAMERA, "fail", ["EBUSY"]);
  await app.waitFor("Camera is busy");
  await app.press("Try Again");
  await app.waitFor("Camera is busy", { state: "gone" });
  await show(app, [{ rawValue: "https://nsh.dev" }]);
  await app.waitFor("Scanned code");
});
