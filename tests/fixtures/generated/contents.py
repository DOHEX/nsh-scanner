"""Makes the content and Code 39 fixtures of `tests/decode.rs` with libzint.

The other images here were made by `qrencode -s 6 -m 4` and
`zint --scale=6` (`--scale=3` for PDF417), as `GENERATED` in
`tests/decode.rs` lists them. These need segments, character sets and headers that
are easier to ask for from libzint's Python bindings, pinned so the images
come out the same:

    uv run --no-project --with zint-bindings==1.2.2 python -I \
        tests/fixtures/generated/contents.py

It writes the images beside itself, or into the directory given.
"""

import pathlib
import sys

import zint

Z, M = zint.Symbology, zint.InputMode

# A DER header, a NUL, bytes over 127, a GS and a DEL: no character set
# reads them as text (`BINARY` in tests/decode.rs).
BINARY = bytes(
    [0x00, 0xFF, 0x80, 0x30, 0x82, 0x01, 0x0A, 0x02, 0x82, 0x01, 0x01, 0x00, 0xC3, 0x28, 0x1D, 0x7F]
)
# (01) a GTIN, (10) a batch of varying length, (17) an expiry date.
GS1 = "[01]09501101530003[10]AB12[17]250101"


def make(out, name, symbology, data, mode=M.DATA, eci=0, scale=6, structapp=None):
    s = zint.Symbol()
    s.symbology = symbology
    s.input_mode = mode
    s.eci = eci
    s.scale = scale
    if symbology in (Z.QRCODE, Z.DATAMATRIX, Z.AZTEC, Z.PDF417):
        s.border_width = 2 if symbology == Z.PDF417 else 4
        s.whitespace_width = 0
    else:
        s.whitespace_width = 10
        s.show_text = False
    if structapp:
        s.structapp = zint.StructApp(*structapp)
    s.outfile = str(out / f"{name}.png")
    s.encode(data)
    s.print()


def main():
    out = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else pathlib.Path(__file__).parent)
    out.mkdir(parents=True, exist_ok=True)
    # Bytes in byte mode, no ECI.
    make(out, "qr_code_binary", Z.QRCODE, BINARY)
    # UTF-8, which zint puts in alphanumeric, numeric and byte segments.
    make(out, "qr_code_mixed", Z.QRCODE, "ORDER 1234567890123456 ü€".encode())
    # Shift_JIS, in Kanji mode.
    make(out, "qr_code_shift_jis", Z.QRCODE, "こんにちは世界".encode("shift_jis"))
    # UTF-8, declared (ECI 26).
    make(out, "qr_code_utf8_eci", Z.QRCODE, "你好 ✓", mode=M.UNICODE, eci=26)
    # GS1, FNC1 first.
    make(out, "qr_code_gs1", Z.QRCODE, GS1, mode=M.GS1)
    # Structured Append: the second of three, parity 90.
    make(out, "qr_code_part_2_of_3", Z.QRCODE, b"part two", structapp=(2, 3, b"90"))
    make(out, "data_matrix_binary", Z.DATAMATRIX, BINARY)
    make(out, "data_matrix_gs1", Z.DATAMATRIX, GS1, mode=M.GS1)
    make(out, "aztec_binary", Z.AZTEC, BINARY)
    make(out, "pdf417_binary", Z.PDF417, BINARY, scale=3)
    make(out, "code_128_gs1", Z.GS1_128, GS1, mode=M.GS1, scale=3)
    for start in range(0, 128, 32):
        make(out, f"code_39_ascii_{start}", Z.EXCODE39, bytes(range(start, start + 32)), scale=1)
    make(out, "code_39_price", Z.CODE39, b"$10", scale=2)
    make(out, "code_39_percent", Z.CODE39, b"50%", scale=2)


if __name__ == "__main__":
    main()
