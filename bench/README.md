# bench — driver115 vs p115client 性能对比

这里的脚本只用于复现性能数据，不属于库本身。

## 准备凭据

凭据不会进仓库。两种方式任选：

**方式 1：文件**（最简单）

```bash
# cookie.txt: 一整行 cookie
# config.yaml: Rust 侧读的 115driver 风格配置
cp cookie.txt.example cookie.txt      # 填入真实 cookie
cp config.yaml.example config.yaml
```

**方式 2：环境变量**

```bash
export P115_COOKIE='UID=...; CID=...; SEID=...; KID=...'
```

## Python 环境

```bash
uv venv .venv --python 3.12
uv pip install --python .venv/bin/python p115client lz4 orjson
```

## 跑

```bash
# 冷启动端到端
../target/release/examples/bench1 config.yaml list1 1
.venv/bin/python oneshot.py

# 进程内 webapi 列目录(12 轮)
../target/release/examples/bench1 config.yaml list1 12
.venv/bin/python warm_list.py 12

# 交替 A/B (抵消服务端漂移)
./ab.sh list "" 6 1200 ab_list3.jsonl

# 直链
../target/release/examples/bench1 config.yaml dl1 <pickcode> 5
.venv/bin/python bench.py dl <pickcode> 5 1200

# 真实下载验证(两种 UA)
../target/release/examples/dltest config.yaml <pickcode> "" none
../target/release/examples/dltest config.yaml <pickcode> "<浏览器UA>" cookie

# CPU 微基准
../target/release/examples/micro 2000
.venv/bin/python micro.py 2000

# 秒传签名流水线 100 MiB
../target/release/examples/sigbench 3

# 耗时归因
../target/release/examples/trace_list config.yaml 4
../target/release/examples/trace_dl  config.yaml <pickcode> 4
```

## 报告

- `RESULTS.md` — Rust vs Python 完整对比
- `OPT.md` — MD5 / JSON 解析优化
- `DL.md` — download_url 修复始末
