import type { BarcodeFormat, DetectedBarcode, Rect } from "nsh-scanner";

/** What the user reads for each format the demo scans (and the others the scanner knows). */
export const formatNames: Record<BarcodeFormat, string> = {
  aztec: "Aztec",
  code_128: "Code 128",
  code_39: "Code 39",
  code_93: "Code 93",
  codabar: "Codabar",
  data_matrix: "Data Matrix",
  ean_13: "EAN-13",
  ean_8: "EAN-8",
  itf: "ITF",
  pdf417: "PDF417",
  qr_code: "QR code",
  upc_a: "UPC-A",
  upc_e: "UPC-E",
};

/** The formats the demo reads. Each costs time on every frame. */
export const scanFormats: BarcodeFormat[] = ["qr_code", "ean_13", "ean_8", "upc_a", "upc_e", "code_128"];

const matrixFormats: BarcodeFormat[] = ["qr_code", "aztec", "data_matrix", "pdf417"];

/** The glyph for a code: a square pattern for 2D formats, bars for linear ones. */
export function symbolIcon(format: BarcodeFormat) {
  return matrixFormats.includes(format) ? "qr-code" : "barcode";
}

/** Whether `value` is a web link `openUrl` should offer to open. */
export function isWebUrl(value: string) {
  return /^https?:\/\/\S+$/i.test(value);
}

/** Identifies a code across frames and in lists. */
export function codeKey(code: DetectedBarcode) {
  return `${code.format}:${code.rawValue}`;
}

/** The zooms the demo offers, as far as the camera goes (`onReady`'s `maxZoom`): 1× and up to 2× and 4×. */
export function zoomStops(maxZoom: number) {
  return [1, 2, 4].filter((zoom) => zoom <= maxZoom);
}

/** The room of a code's marker: its touch target (points). */
export const MARKER_TARGET = 48;

/** The least distance between the centers of two code markers (points): their targets, 8 between. */
export const MARKER_SPACING = MARKER_TARGET + 8;

/** Where a code's marker goes, in the scanner view's points: its center. */
export interface MarkerSpot {
  code: DetectedBarcode;
  x: number;
  y: number;
}

/**
 * Where the marker of each code goes: at the code's center, pushed apart from the others until no two are closer
 * than `MARKER_SPACING`; in reading order (by row, then left to right), the order a screen reader takes them in.
 */
export function markerSpots(codes: DetectedBarcode[]): MarkerSpot[] {
  const spots = codes.map((code) => ({
    code,
    x: code.boundingBox.x + code.boundingBox.width / 2,
    y: code.boundingBox.y + code.boundingBox.height / 2,
  }));
  // A few codes at most: each pass moves every close pair apart along the line between them (sideways if they meet),
  // half a point past the spacing, so the passes end.
  for (let pass = 0; pass < 32; pass++) {
    let moved = false;
    for (let i = 0; i < spots.length; i++) {
      for (let j = i + 1; j < spots.length; j++) {
        const [a, b] = [spots[i], spots[j]];
        const distance = Math.hypot(b.x - a.x, b.y - a.y);
        if (distance >= MARKER_SPACING) continue;
        const [ux, uy] = distance > 0 ? [(b.x - a.x) / distance, (b.y - a.y) / distance] : [1, 0];
        const push = (MARKER_SPACING - distance) / 2 + 0.25;
        a.x -= ux * push;
        a.y -= uy * push;
        b.x += ux * push;
        b.y += uy * push;
        moved = true;
      }
    }
    if (!moved) break;
  }
  // Markers less than half a marker apart in height share a row.
  return spots.sort((a, b) => (Math.abs(a.y - b.y) < MARKER_SPACING / 2 ? a.x - b.x : a.y - b.y));
}

/** The most characters of a code's text its marker's label says. */
const LABEL_TEXT = 40;

/** What a screen reader says of a code's marker: its format and the start of its text. */
export function codeLabel(code: DetectedBarcode) {
  const text = code.rawValue.length > LABEL_TEXT ? `${code.rawValue.slice(0, LABEL_TEXT - 1)}…` : code.rawValue;
  return `${formatNames[code.format]}, ${text}`;
}

/** The smallest a highlight is drawn: a linear code's box has no height to see (points). */
const MIN_HIGHLIGHT = 28;

/** Where to draw a code's highlight: its bounding box, at least `MIN_HIGHLIGHT` each way around its center. */
export function highlightBox(code: DetectedBarcode): Rect {
  const { x, y, width, height } = code.boundingBox;
  const w = Math.max(width, MIN_HIGHLIGHT);
  const h = Math.max(height, MIN_HIGHLIGHT);
  return { x: x + (width - w) / 2, y: y + (height - h) / 2, width: w, height: h };
}
