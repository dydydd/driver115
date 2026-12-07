#!/usr/bin/env python
"""p115client 基准, 与 examples/bench.rs 同口径。

用法:
  python bench.py list [N] [gap_ms]
  python bench.py files <cid> [N] [gap_ms]
  python bench.py dl <pickcode> [N] [gap_ms]
  python bench.py crypto [N]
"""
import json
import statistics
import sys
import time
from pathlib import Path

from creds import cookie
from p115client import P115Client

HERE = Path(__file__).parent
COOKIE = cookie()


def report(label, samples):
    s = sorted(samples)
    n = len(s)
    mean = statistics.fmean(s)
    sd = statistics.pstdev(s) if n > 1 else 0.0

    def pct(p):
        return s[round((n - 1) * p)]

    print(json.dumps({
        "label": label, "n": n,
        "min_ms": round(s[0], 3), "mean_ms": round(mean, 3),
        "p50_ms": round(pct(0.5), 3), "p95_ms": round(pct(0.95), 3),
        "max_ms": round(s[-1], 3), "sd_ms": round(sd, 3),
        "total_ms": round(sum(s), 3),
    }, ensure_ascii=False))


def main():
    mode = sys.argv[1]
    client = P115Client(COOKIE)

    if mode == "list":
        n = int(sys.argv[2]) if len(sys.argv) > 2 else 5
        gap = int(sys.argv[3]) if len(sys.argv) > 3 else 800
        samples, count = [], 0
        for i in range(n):
            t = time.perf_counter()
            r = client.fs_files({"cid": "0", "show_dir": 1, "limit": 1000,
                                 "offset": 0, "o": "user_ptime", "asc": 0})
            ms = (time.perf_counter() - t) * 1000
            count = len(r.get("data") or [])
            samples.append(ms)
            print(f"  iter {i+1}/{n}: {ms:.1f} ms, {count} 项", file=sys.stderr)
            if i + 1 < n:
                time.sleep(gap / 1000)
        report(f"list_dirs(0) items={count}", samples)

    elif mode == "files":
        cid = sys.argv[2]
        n = int(sys.argv[3]) if len(sys.argv) > 3 else 5
        gap = int(sys.argv[4]) if len(sys.argv) > 4 else 800
        samples, count = [], 0
        for i in range(n):
            t = time.perf_counter()
            r = client.fs_files({"cid": cid, "show_dir": 1, "limit": 1000,
                                 "offset": 0, "o": "user_ptime", "asc": 0})
            ms = (time.perf_counter() - t) * 1000
            count = len(r.get("data") or [])
            samples.append(ms)
            print(f"  iter {i+1}/{n}: {ms:.1f} ms, {count} 项", file=sys.stderr)
            if i + 1 < n:
                time.sleep(gap / 1000)
        report(f"list_files({cid}) items={count}", samples)

    elif mode == "dl":
        pickcode = sys.argv[2]
        n = int(sys.argv[3]) if len(sys.argv) > 3 else 3
        gap = int(sys.argv[4]) if len(sys.argv) > 4 else 1500
        samples = []
        for i in range(n):
            t = time.perf_counter()
            url = client.download_url(pickcode, app="web")
            ms = (time.perf_counter() - t) * 1000
            samples.append(ms)
            print(f"  iter {i+1}/{n}: {ms:.1f} ms, url_len={len(str(url))}", file=sys.stderr)
            if i + 1 < n:
                time.sleep(gap / 1000)
        report("download_url(pickcode)", samples)

    elif mode == "crypto":
        import p115cipher
        from p115cipher import rsa_encrypt

        n = int(sys.argv[2]) if len(sys.argv) > 2 else 200
        plain = b'{"pickcode":"abcdefghijklmnop"}'
        rsa_encrypt(plain)  # warmup

        s1 = []
        for _ in range(n):
            t = time.perf_counter()
            rsa_encrypt(plain)
            s1.append((time.perf_counter() - t) * 1000)
        report(f"crypto::rsa_encrypt x{n}", s1)

        import orjson
        data = [{
            "n": f"文件_{i}.mkv",
            "fid": str(3000000000000000000 + i),
            "cid": "0",
            "pc": f"{i:016x}",
            "s": 1048576 * (i + 1),
            "t": "2024-01-01 00:00:00",
            "u": "10000000",
        } for i in range(200)]
        payload = orjson.dumps({"state": True, "errno": 0,
                                "count": len(data), "data": data})

        s2 = []
        for _ in range(n):
            t = time.perf_counter()
            v = orjson.loads(payload)
            s2.append((time.perf_counter() - t) * 1000)
        report(f"orjson parse 200 items x{n}", s2)

        s3 = []
        text = payload.decode()
        for _ in range(n):
            t = time.perf_counter()
            v = json.loads(text)
            s3.append((time.perf_counter() - t) * 1000)
        report(f"json.loads parse 200 items x{n}", s3)
        print(json.dumps({"label": "payload_bytes", "n": 1, "min_ms": 0, "mean_ms": 0,
                          "p50_ms": 0, "p95_ms": 0, "max_ms": 0, "sd_ms": 0,
                          "total_ms": len(payload)}, ensure_ascii=False))
    else:
        raise SystemExit(f"未知模式 {mode}")


if __name__ == "__main__":
    main()
