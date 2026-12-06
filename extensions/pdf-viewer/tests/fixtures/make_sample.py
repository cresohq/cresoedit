#!/usr/bin/env python3
"""Writes sample.pdf: three small pages with text, one with /Rotate 90, one with a CropBox."""
import sys

def stream(text_ops: str) -> bytes:
    data = text_ops.encode("latin-1")
    return b"<< /Length %d >>\nstream\n" % len(data) + data + b"\nendstream"

objects = {
    1: b"<< /Type /Catalog /Pages 2 0 R >>",
    2: b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>",
    3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F1 9 0 R >> >> /Contents 6 0 R >>",
    4: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Rotate 90 /Resources << /Font << /F1 9 0 R >> >> /Contents 7 0 R >>",
    5: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /CropBox [50 50 250 150] /Resources << /Font << /F1 9 0 R >> >> /Contents 8 0 R >>",
    6: stream("BT /F1 12 Tf 10 70 Td (Hello PDF world) Tj 0 -20 Td (Second line hello) Tj ET"),
    7: stream("BT /F1 12 Tf 10 70 Td (Rotated page) Tj ET"),
    8: stream("BT /F1 12 Tf 60 120 Td (Cropped text) Tj ET"),
    9: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
}

out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
offsets = {}
for number in sorted(objects):
    offsets[number] = len(out)
    out += b"%d 0 obj\n" % number + objects[number] + b"\nendobj\n"
xref = len(out)
out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
for number in sorted(objects):
    out += b"%010d 00000 n \n" % offsets[number]
out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, xref)
with open(sys.argv[1] if len(sys.argv) > 1 else "sample.pdf", "wb") as handle:
    handle.write(out)
