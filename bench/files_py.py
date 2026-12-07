import json, sys, time, statistics
from creds import cookie
from p115client import P115Client
c = P115Client(cookie())
cid = sys.argv[1]; n = int(sys.argv[2]) if len(sys.argv)>2 else 4
def one():
    return c.fs_files({"cid":cid,"show_dir":1,"limit":1000,"offset":0,"o":"user_ptime","asc":0})
one(); xs=[]
for _ in range(n):
    t=time.perf_counter(); r=one(); xs.append((time.perf_counter()-t)*1000); time.sleep(1.2)
xs.sort()
print(json.dumps({"label":f"list_files({cid})","items":len(r.get('data') or []),"n":n,
  "min_ms":round(xs[0],1),"p50_ms":round(statistics.median(xs),1),"max_ms":round(xs[-1],1)},ensure_ascii=False))
