#!/usr/bin/env python3
"""微基准: 与 examples/micro.rs 同口径, 只测 CPU。"""
import json
import statistics
import sys
import time

import p115cipher as pc
from p115cipher import rsa_encrypt, rsa_decrypt
from p115cipher.util import aes_cbc_encrypt, aes_cbc_decrypt
from binascii import crc32


def bench(label, fn, n):
    fn()
    xs = []
    for _ in range(n):
        t = time.perf_counter()
        fn()
        xs.append((time.perf_counter() - t) * 1e6)
    xs.sort()
    print(json.dumps({
        "label": label, "n": n,
        "p50_us": round(statistics.median(xs), 1),
        "mean_us": round(statistics.fmean(xs), 1),
        "min_us": round(xs[0], 1), "max_us": round(xs[-1], 1),
    }, ensure_ascii=False))


def main():
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 2000
    plain = b'{"pickcode":"abcdefghijklmnopqrst"}'
    bench("rsa_encrypt(34B)", lambda: rsa_encrypt(plain), n)

    sealed = open("sealed.json").read().strip()
    bench("rsa_decrypt(server 1196B)", lambda: rsa_decrypt(sealed), n)

    data = bytes(range(256)) * 64
    ct = aes_cbc_encrypt(data, pc.AES_KEY, pc.AES_IV)
    bench("aes_cbc_encrypt(16KiB)", lambda: aes_cbc_encrypt(data, pc.AES_KEY, pc.AES_IV), n // 4)
    bench("aes_cbc_decrypt(16KiB)", lambda: aes_cbc_decrypt(ct, pc.AES_KEY, pc.AES_IV), n // 4)

    bench("crc32(16KiB)", lambda: crc32(data), n)

    import lz4.block
    comp = lz4.block.compress(data, store_size=False)
    bench("lz4_compress(16KiB)", lambda: lz4.block.compress(data, store_size=False), n // 4)
    bench("lz4_decompress(16KiB)",
          lambda: lz4.block.decompress(comp, uncompressed_size=len(data)), n // 4)

    from hashlib import sha1, md5
    bench("sha1(16KiB)", lambda: sha1(data).digest(), n)
    bench("md5(16KiB)", lambda: md5(data).digest(), n // 2)


if __name__ == "__main__":
    main()
