import type { BarcodeFormat, DetectedBarcode } from "nsh-scanner";
import { expect, test } from "nsh/test";
import { codeLabel, MARKER_SPACING, markerSpots } from "./scan";

/** A code `size` points square at (`x`, `y`). */
const code = (rawValue: string, x: number, y: number, size = 60, format: BarcodeFormat = "qr_code"): DetectedBarcode => ({
  rawValue,
  // The text's bytes: these are ASCII.
  bytes: Uint8Array.from(rawValue, (c) => c.charCodeAt(0)),
  format,
  gs1: false,
  boundingBox: { x, y, width: size, height: size },
  points: [],
});

const closest = (spots: { x: number; y: number }[]) => {
  let least = Infinity;
  for (let i = 0; i < spots.length; i++) {
    for (let j = i + 1; j < spots.length; j++) {
      least = Math.min(least, Math.hypot(spots[j].x - spots[i].x, spots[j].y - spots[i].y));
    }
  }
  return least;
};

test("codes apart are marked at their centers, in reading order", () => {
  const spots = markerSpots([code("lower", 40, 300), code("right", 220, 100), code("left", 40, 104)]);
  expect(spots.map((spot) => spot.code.rawValue)).toEqual(["left", "right", "lower"]);
  expect(spots.map((spot) => [spot.x, spot.y])).toEqual([
    [70, 134],
    [250, 130],
    [70, 330],
  ]);
});

test("markers of codes close together are pushed apart until their targets do not touch", () => {
  // Small codes side by side, and the most a frame reads (four 2D codes and a linear one) on top of each other.
  const side = markerSpots([code("a", 100, 100, 30), code("b", 120, 100, 30)]);
  expect(closest(side)).toBeGreaterThanOrEqual(MARKER_SPACING);
  // Pushed along the line between them, so they stay in their order and row.
  expect(side.map((spot) => spot.code.rawValue)).toEqual(["a", "b"]);
  expect(side[0].y).toBe(side[1].y);
  const stacked = markerSpots(["a", "b", "c", "d", "e"].map((value) => code(value, 200, 200)));
  expect(closest(stacked)).toBeGreaterThanOrEqual(MARKER_SPACING);
});

test("a marker's label says the format and the start of a long text", () => {
  expect(codeLabel(code("4006381333931", 0, 0, 60, "ean_13"))).toBe("EAN-13, 4006381333931");
  const label = codeLabel(code(`https://example.com/${"a".repeat(80)}`, 0, 0));
  expect(label).toBe(`QR code, https://example.com/${"a".repeat(19)}…`);
});
