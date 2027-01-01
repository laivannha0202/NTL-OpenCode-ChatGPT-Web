#!/usr/bin/env python3
"""Generate the synthetic PDF V6.2.1 evaluation set without OCR or external resources."""
import argparse
import hashlib
import json
import os
import zlib
from pathlib import Path

DIGITS = {
    '0': (7, 5, 5, 5, 7), '1': (2, 6, 2, 2, 7), '2': (7, 1, 7, 4, 7), '3': (7, 1, 7, 1, 7),
    '4': (5, 5, 7, 1, 1), '5': (7, 4, 7, 1, 7), '6': (7, 4, 7, 5, 7), '7': (7, 1, 1, 1, 1),
    '8': (7, 5, 7, 5, 7), '9': (7, 5, 7, 1, 7),
}
COLORS = {'red': (225, 30, 30), 'blue': (30, 70, 225), 'green': (20, 150, 45), 'yellow': (240, 205, 20)}


def stream(properties, blob):
    return f'<< {properties} /Length {len(blob)} >>\nstream\n'.encode() + blob + b'\nendstream'


def pdf(pages):
    objects = [b'<< /Type /Catalog /Pages 2 0 R >>', b'']

    def add(blob):
        objects.append(blob)
        return f'{len(objects)} 0 R'

    kids = []
    for dim, extra, contents, image in pages:
        w, h = dim
        refs = '<< /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>'
        if image is not None:
            img = stream(f'/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB '
                         '/BitsPerComponent 8 /Filter /FlateDecode', zlib.compress(image, 9))
            refs += f' /XObject << /P {add(img)} >>'
        refs += ' >>'
        content_ref = add(stream('', contents))
        kids.append(add(f'<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] {extra} '
                        f'/Resources {refs} /Contents {content_ref} >>'.encode()))
    objects[1] = f'<< /Type /Pages /Kids [{" ".join(kids)}] /Count {len(kids)} >>'.encode()
    result = bytearray(b'%PDF-1.4\n%\xe2\xe3\xcf\xd3\n')
    offsets = []
    for i, obj in enumerate(objects, 1):
        offsets.append(len(result))
        result += f'{i} 0 obj\n'.encode() + obj + b'\nendobj\n'
    start = len(result)
    result += f'xref\n0 {len(objects) + 1}\n0000000000 65535 f \n'.encode()
    result += b''.join(f'{offset:010} 00000 n \n'.encode() for offset in offsets)
    result += f'trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n'.encode()
    return result


def raster(code, color, tiny=False):
    w, h = 612, 792
    image = bytearray(b'\xff' * (3 * w * h))

    def rectangle(x, y, width, height, rgb):
        for row in range(y, y + height):
            begin = 3 * (row * w + x)
            image[begin:begin + 3 * width] = bytes(rgb) * width

    # C has both features just inside the CropBox; after rotation they sit near the bottom right.
    x, y, scale = (581, 13, 2) if tiny else (130, 300, 22)
    for digit in code:
        for row, mask in enumerate(DIGITS[digit]):
            for col in range(3):
                if mask & (4 >> col):
                    rectangle(x + col * scale, y + row * scale, scale, scale, (5, 5, 5))
        x += 4 * scale
    if tiny:
        rectangle(582, 28, 19, 16, COLORS[color])
    else:
        rectangle(370, 300, 118, 118, COLORS[color])
    extra = '/Rotate 90 /CropBox [9 10 605 785]' if tiny else ''
    return (w, h), extra, f'q {w} 0 0 {h} 0 0 cm /P Do Q'.encode(), image


def fixtures():
    facts = {'a': [('73', 'red')], 'b': [('28', 'blue'), ('94', 'green')], 'c': [('56', 'yellow')]}
    for name, pages in facts.items():
        yield name, 'vision', pdf([raster(code, color, name == 'c') for code, color in pages]), [
            {'page': i, 'code': code, 'marker': color} for i, (code, color) in enumerate(pages, 1)
        ]
    text = ((300, 220), '', b'BT /F1 22 Tf 35 100 Td (ZT4P) Tj ET', None)
    blank = ((300, 220), '', b'', None)
    yield 'text-layer', 'text', pdf([text]), [{'page': 1, 'code': 'ZT4P'}]
    yield 'blank', 'vision', pdf([blank]), [{'page': 1, 'blank': True}]
    yield 'damaged', 'reject', b'%PDF-1.4\n1 0 obj\n<<\n', 'BAD_FILE'
    yield 'too-long', 'reject', pdf([blank] * 11), 'LIMIT'
    # Reference a frozen, genuinely password-protected build of blank.pdf, created once with Ghostscript.
    archive = Path(__file__).resolve().parents[1] / 'tests' / 'fixtures' / 'pdf-v621' / 'locked.pdf'
    yield 'locked', 'reject', archive.read_bytes(), 'PDF_ENCRYPTED'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('output', type=Path, help='new directory for the generated fixtures and public checksums')
    parser.add_argument('oracle', type=Path, help='write the private oracle outside the fixture and shared directories')
    args = parser.parse_args()
    if args.oracle.resolve().is_relative_to(args.output.resolve()):
        parser.error('keep the oracle outside the fixture directory')
    args.output.mkdir(mode=0o700)
    public, private = {}, {}
    for name, kind, blob, answer in fixtures():
        filename = f'{name}.pdf'
        (args.output / filename).write_bytes(blob)
        public[name] = {'file': filename, 'sha256': hashlib.sha256(blob).hexdigest(), 'kind': kind}
        private[name] = {**public[name], 'answer': answer}
    with os.fdopen(os.open(args.oracle, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), 'w', encoding='utf-8') as file:
        json.dump(private, file, indent=2)
        file.write('\n')
    (args.output / 'manifest.json').write_text(json.dumps({
        'id': 'ntl-pdf-v621-1', 'fixtures': public, 'live_plan': {'auto': ['a', 'b', 'c'], 'think': ['c']}
    }, indent=2) + '\n', encoding='utf-8')


if __name__ == '__main__':
    main()
