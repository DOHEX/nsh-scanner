import { expect, open, test } from "nsh/test";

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

test("the scan frame is a square in portrait and wide in landscape, with room for the hint", async () => {
  const app = await open("./App.tsx", { platform: "android", modules: camera("granted"), width: 400, height: 890 });
  await app.waitFor("Point at a QR code or barcode");
  // Portrait: a square across most of the width, centered.
  const portrait = app.layout("id:scan-frame")!;
  expect(portrait.width).toBe(400 * 0.72);
  expect(portrait.height).toBe(portrait.width);
  expect(Math.abs(portrait.x + portrait.width / 2 - 200)).toBeLessThan(0.5);
  expect(Math.abs(portrait.y + portrait.height / 2 - 445)).toBeLessThan(0.5);
  // Turned: as tall as the room less the hint's room above and below, half again as wide.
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
