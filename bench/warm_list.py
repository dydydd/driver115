"""同一进程、同一连接内做 N 次 list, 排除 TLS 握手与解释器启动。"""
import sys, time, statistics, json
import p115client
from creds import cookie
from p115client import P115Client
from p115client.client import P115Client as C

c = P115Client(cookie())
n = int(sys.argv[1]) if len(sys.argv)>1 else 8

def one():
    return c.fs_files({"cid":"0","show_dir":1,"limit":1000,"offset":0,"o":"user_ptime","asc":0})

one()
xs=[]
for _ in range(n):
    t=time.perf_counter(); r=one(); xs.append((time.perf_counter()-t)*1000)
    time.sleep(0.8)
xs_s=sorted(xs)
print(json.dumps({"label":"list_webapi_only_python","items":len(r.get("data") or []),
  "n":n,"min_ms":round(xs_s[0],1),"mean_ms":round(statistics.fmean(xs),1),
  "p50_ms":round(statistics.median(xs),1),"max_ms":round(xs_s[-1],1)},ensure_ascii=False))
