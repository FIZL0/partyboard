"""RMS per second of a 16-bit PCM wav (QEMU's wav audio driver may leave the header sizes at 0)."""
import struct
import sys
import math

data = open(sys.argv[1], 'rb').read()
if data[:4] == b'RIFF':
    ch, rate, bits = struct.unpack('<HIxxxxxxH', data[22:36])
    pcm = data[44:]
else:  # raw S16LE: wavrms.py FILE RATE CHANNELS
    ch, rate, bits = int(sys.argv[3]), int(sys.argv[2]), 16
    pcm = data
step = rate * ch * (bits // 8)
print(f'channels={ch} rate={rate} bits={bits} seconds={len(pcm) / step:.1f}')
for s in range(len(pcm) // step):
    chunk = pcm[s * step:(s + 1) * step]
    n = len(chunk) // 2
    vals = struct.unpack(f'<{n}h', chunk[:n * 2])
    rms = math.sqrt(sum(v * v for v in vals) / n)
    peak = max(abs(v) for v in vals)
    print(f'{s:4d}s rms={rms:8.1f} peak={peak:6d}')
