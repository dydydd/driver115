#!/usr/bin/env bash
cd "$(dirname "$0")"
../target/release/examples/bench config.yaml files "$1" "${2:-4}" 1200 2>/dev/null | \
  python3 -c "import sys,json
d=json.load(sys.stdin)
print(json.dumps({'impl':'rust','cid':'$1','items':int(d['label'].split('items=')[1]),'n':d['n'],
 'min_ms':round(d['min_ms'],1),'p50_ms':round(d['p50_ms'],1),'max_ms':round(d['max_ms'],1)},ensure_ascii=False))"
