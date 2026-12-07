"""启动 + 单次列目录 (冷进程, 含 import 与 TLS 握手)。"""
import time, sys, json
t0 = time.perf_counter()
from creds import cookie
from p115client import P115Client
c = P115Client(cookie())
r = c.fs_files({"cid":"0","show_dir":1,"limit":1000,"offset":0,"o":"user_ptime","asc":0})
print(json.dumps({"items":len(r.get("data") or []),"e2e_ms":round((time.perf_counter()-t0)*1000,1)}))
