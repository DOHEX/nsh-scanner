import type { BarcodeFormat, DetectedBarcode, Rect } from "nsh-scanner";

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

export const scanFormats: BarcodeFormat[] = ["qr_code", "ean_13", "ean_8", "upc_a", "upc_e", "code_128"];

const matrixFormats: BarcodeFormat[] = ["qr_code", "aztec", "data_matrix", "pdf417"];

export function symbolIcon(format: BarcodeFormat) {
  return matrixFormats.includes(format) ? "qr-code" : "barcode";
}

export function isWebUrl(value: string) {
  return /^https?:\/\/\S+$/i.test(value);
}

export function codeKey(code: DetectedBarcode) {
  return `${code.format}:${code.bytes.join(",")}`;
}

export function zoomStops(maxZoom: number) {
  return [1, 2, 4].filter((zoom) => zoom <= maxZoom);
}

export const MARKER_TARGET = 48;

export const MARKER_SPACING = MARKER_TARGET + 8;

export interface MarkerSpot {
  code: DetectedBarcode;
  x: number;
  y: number;
}

export function markerSpots(codes: DetectedBarcode[]): MarkerSpot[] {
  const spots = codes.map((code) => ({
    code,
    x: code.boundingBox.x + code.boundingBox.width / 2,
    y: code.boundingBox.y + code.boundingBox.height / 2,
  }));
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
  return spots.sort((a, b) => (Math.abs(a.y - b.y) < MARKER_SPACING / 2 ? a.x - b.x : a.y - b.y));
}

const LABEL_TEXT = 40;

export function codeLabel(code: DetectedBarcode) {
  const text = code.rawValue.length > LABEL_TEXT ? `${code.rawValue.slice(0, LABEL_TEXT - 1)}…` : code.rawValue;
  return `${formatNames[code.format]}, ${text}`;
}

const MIN_HIGHLIGHT = 28;

export function highlightBox(code: DetectedBarcode): Rect {
  const { x, y, width, height } = code.boundingBox;
  const w = Math.max(width, MIN_HIGHLIGHT);
  const h = Math.max(height, MIN_HIGHLIGHT);
  return { x: x + (width - w) / 2, y: y + (height - h) / 2, width: w, height: h };
}
