import struct, zlib, os

def png_rgba(w, h, r, g, b, a=255):
    raw = b''
    for y in range(h):
        raw += b'\x00'
        for x in range(w):
            raw += bytes([r, g, b, a])
    ihdr = struct.pack('>IIBBBBB', w, h, 8, 6, 0, 0, 0)
    idat = zlib.compress(raw)
    def chunk(t, d):
        crc_data = t + d
        c = struct.pack('>I', len(d)) + crc_data
        return c + struct.pack('>I', zlib.crc32(crc_data) & 0xffffffff)
    sig = b'\x89PNG\r\n\x1a\n'
    return sig + chunk(b'IHDR', ihdr) + chunk(b'IDAT', idat) + chunk(b'IEND', b'')

d = '/home/darkshadow/Documents/Projects/mirror-clone/crates/desktop/icons'
os.makedirs(d, exist_ok=True)
for n, s in [('icon.png', 32), ('32x32.png', 32), ('128x128.png', 128), ('128x128@2x.png', 256)]:
    with open(os.path.join(d, n), 'wb') as f:
        f.write(png_rgba(s, s, 59, 130, 246))
    print(f'created {n} ({s}x{s}) rgba')
