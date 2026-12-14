import type { Edges } from "nsh";
import type { BarcodeFormat, DetectedBarcode, Rect, Region } from "nsh-scanner";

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

/** `known` with the codes of `more` it does not hold yet. */
export function withCodes(known: DetectedBarcode[], more: DetectedBarcode[]) {
  const keys = new Set(known.map(codeKey));
  return [...known, ...more.filter((code) => !keys.has(codeKey(code)))];
}

/** The scan frame's widest share of the room's width. */
const FRAME_OF_WIDTH = 0.72;
/** The room kept above and below the frame: the hint under it, and as much over it (points). */
const HINT_ROOM = 56;
/** The widest a frame gets for its height: landscape frames are wide, for barcodes. */
const FRAME_RATIO = 1.5;

export interface ScanFrame {
  /** The frame's square, in the view's points. */
  rect: Rect;
  /** The same as fractions of the view: what `ScannerView` reads. */
  region: Region;
}

/**
 * The frame centered in what the view has left of the system's insets: as tall as the room allows with
 * the hint under it, and as wide as `FRAME_OF_WIDTH` of the room. Portrait gets a square; landscape a wide
 * frame up to `FRAME_RATIO`, which barcodes fill better.
 */
export function scanFrame(view: { width: number; height: number }, inset: Edges): ScanFrame {
  const room = {
    width: view.width - inset.left - inset.right,
    height: view.height - inset.top - inset.bottom,
  };
  const height = Math.max(0, Math.min(room.height - 2 * HINT_ROOM, room.width * FRAME_OF_WIDTH));
  const width = Math.min(room.width * FRAME_OF_WIDTH, height * FRAME_RATIO);
  const x = inset.left + (room.width - width) / 2;
  const y = inset.top + (room.height - height) / 2;
  return {
    rect: { x, y, width, height },
    region: { x: x / view.width, y: y / view.height, width: width / view.width, height: height / view.height },
  };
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
