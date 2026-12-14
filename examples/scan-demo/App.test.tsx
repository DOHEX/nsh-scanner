import { expect, open, test } from "nsh/test";
import { scanFrame } from "./src/scan";

const camera = (access: string) => ({
  "nsh-scanner": {
    "Scanner.available": true,
    "Scanner.access": access,
    "Scanner.requestAccess": "granted",
  },
});

test("a device with no camera says so", async () => {
  const app = await open("./App.tsx");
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

test("the scan frame is a square in portrait and wide in landscape, with room for the hint", () => {
  const none = { top: 0, right: 0, bottom: 0, left: 0 };
  // A phone's portrait view: a square across most of the width.
  const portrait = scanFrame({ width: 400, height: 890 }, { ...none, top: 40, bottom: 24 }).rect;
  expect(portrait.width).toBe(portrait.height);
  expect(portrait.width).toBe(400 * 0.72);
  // The same phone turned: most of the height, wider than tall, the hint still under it.
  const inset = { ...none, left: 40, right: 24 };
  const landscape = scanFrame({ width: 890, height: 400 }, inset).rect;
  expect(landscape.height).toBe(400 - 2 * 56);
  expect(landscape.width).toBe(landscape.height * 1.5);
  expect(400 - (landscape.y + landscape.height)).toBeGreaterThanOrEqual(56);
  // Centered in what the insets leave.
  const left = landscape.x - inset.left;
  const right = 890 - inset.right - (landscape.x + landscape.width);
  expect(Math.abs(left - right)).toBeLessThan(0.001);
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
