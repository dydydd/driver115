import json, sys, time
from creds import cookie
from p115client import P115Client
c = P115Client(cookie())
cids=["0","3154624669068296027","3149624531602112203","3552836230884361766","3552830941447587546","3457285939569622183"]
t=time.perf_counter(); total=0
for i,cid in enumerate(cids):
    r=c.fs_files({"cid":cid,"show_dir":1,"limit":1000,"offset":0,"o":"user_ptime","asc":0})
    n=len(r.get("data") or []); total+=n
    print(f"  {i+1} {cid} -> {n} 项 ({(time.perf_counter()-t)*1000:.0f}ms)", file=sys.stderr)
    if i+1<len(cids): time.sleep(0.4)
print(json.dumps({"label":"serial_list_6_dirs","items":total,"total_ms":round((time.perf_counter()-t)*1000,1)}))
