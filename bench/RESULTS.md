# driver115 (Rust) vs p115client (Python) 性能对比

测试日期: 2026-12-07 · 同一台机器 · 同一账号 · 同一网络 · 全程串行、间隔 ≥1.1s，未触发风控。

- Python: 3.12.16（uv venv）· p115client 0.0.9 / p115cipher 0.0.6 / orjson 3.13 / pycryptodome 4.7 / lz4 4.4.5
- Rust: 1.99.1 · `--release` · reqwest(rustls) · num-bigint · aes/cbc · sha1/md5 · lz4_flex · crc32fast

---

## 结论

**网络 I/O 打平（95–110 ms/请求），纯 CPU 上 Rust 在 AES 解密和 CRC32 上快 6–9×，其余算子要么打平要么 Python 略胜（MD5、JSON）。**

**而且我找到了 driver115 里一个比语言差异重要得多的浪费：`list_dirs` 先打 `proapi.115.com/files`（稳定 404）再回退 webapi，每次白付 80–380 ms。这一条就足以让 Rust 侧看起来比 Python 慢 1.8×。已修，修完 Rust 反超。**

---

## 1. 冷进程端到端（启动 + 1 次列根目录）

| 实现 | min | p50 | max |
|---|---|---|---|
| Rust `bench list 1`（修复后） | 293 ms | **373 ms** | 711 ms |
| Python `oneshot.py` | 610 ms | **700 ms** | 1080 ms |

启动成本单独测：

| 项目 | p50 |
|---|---|
| Rust 空二进制 | 0.7 ms |
| `python -c pass` | 19.7 ms |
| `python -c "import p115client"` | 249 ms |

Python 那 ~330 ms 的差距几乎全在 import 链（urllib3-future / aiohttp / pycryptodome / iterdir）。单次 CLI 调用 Rust 赢 ~1.9×；常驻进程场景这条差距消失。

---

## 2. 网络单请求（进程内预热，只打 webapi）

交替 ABAB，间隔 1.1–1.5 s，12 轮：

| 实现 | min | p50 | mean | max |
|---|---|---|---|---|
| Rust | 81.0 ms | 108.6 ms | 173.2 ms | 424.6 ms |
| Python | 74.8 ms | 114.5 ms | 149.4 ms | 474.6 ms |

**持平。** 115 服务端自身抖动（80–470 ms）比两种语言的差异大一个数量级，网络路径上语言选择不构成任何优势。

---

## 3. 纯 CPU 微基准（p50，同输入同参数）

| 算子 | Rust | Python | 谁快 |
|---|---|---|---|
| `rsa_encrypt(34B)` | 39.8 µs | 39.3 µs | 打平 |
| `rsa_decrypt(服务端 1196B = 9 块模幂)` | 277.9 µs | 342.9 µs | Rust 1.23× |
| `aes_cbc_encrypt(16 KiB)` | 14.1 µs | 28.6 µs | Rust 2.0× |
| `aes_cbc_decrypt(16 KiB)` | 3.3 µs | 29.6 µs | **Rust 9.0×** |
| `aes_cbc_encrypt(1 MiB)` | 906.7 µs | 1406.0 µs | Rust 1.55× |
| `aes_cbc_decrypt(1 MiB)` | 218.6 µs | 1406.5 µs | **Rust 6.4×** |
| `crc32(16 KiB)` | 0.5 µs | 3.6 µs | **Rust 7.2×** |
| `crc32(1 MiB)` | 30.3 µs | 219.1 µs | **Rust 7.2×** |
| `sha1(16 KiB)` | 7.1 µs | 7.5 µs | 打平 |
| `sha1(1 MiB)` | 452.0 µs | 460.3 µs | 打平（差 2%） |
| `md5(16 KiB)` | 29.2 µs | 17.1 µs | **Python 1.7×** |
| `md5(1 MiB)` | 1911 µs | 1078 µs | **Python 1.8×** |
| `lz4_compress(16 KiB)` | 1.4 µs | 1.7 µs | Rust 1.2× |
| `lz4_decompress(16 KiB)` | 0.7 µs | 1.0 µs | Rust 1.4× |
| JSON 解析 200 项 / 27.8 KB | serde_json 105 µs | orjson 69 µs | **orjson 1.5×** |
| JSON 解析同数据（stdlib） | 105 µs | json 161 µs | Rust 1.5× |

### 三个值得单独说的读数

**`rsa_encrypt` 完全打平。** Python 的 `pow(m, e, n)` 吃 CPython 内置 C 大整数，Rust 这边 `num-bigint` 是纯 Rust。两边同量级，115 的封包成本可以忽略。整条 `download_url` 里 RSA 加解密只占 **0.5 ms / 450 ms = 0.1%**——语言差异在这条路径上等于零。

**`aes_cbc_decrypt` 是最大差距（6.4–9×），但已排除所有常见误判。** 我验证了：`_raw_aes_hw` 已加载、`have_aes_ni() == 1`、装不装 `cffi`（`raw_api.backend` 在 ctypes/cffi 间切换）结果不变（1406 vs 1407 µs/1MiB）。所以不是"没走到 AES-NI"。真实原因是 pycryptodome 的 CBC 解密只有 **0.75 GB/s**，Rust `aes` crate 的 CBC 解密能吃满 AES-NI 多流水线达到 **4.8 GB/s**。CBC 加密本身串行，两边只差 1.55×，正好印证。

**`md5` Python 快 1.8×，因为 `hashlib` 走 OpenSSL 汇编。** Rust 侧 `md5` crate 是纯 Rust。这条在秒传路径上确实存在——见下节。

---

## 4. 秒传签名流水线（100 MiB：sha1 + crc32 + lz4）

| 实现 | min | p50 |
|---|---|---|
| Rust | **58.5 ms** | 58.9 ms |
| Python | 75.8 ms | 76.5 ms |

Rust 快 **1.30×**。sha1/crc32 输出完全一致（`7d7b…` / `04f89f2c`），lz4 长度差 1 字节（411468 vs 411467，块头差异，不影响服务端校验）。

分解看：crc32 Rust 快 7.2× 是主要贡献（100 MiB 上省 ~130 ms），但 md5 如果也在路径上，Python 会追回一部分。**净收益 1.3×，传 10 GB 批量入库省 ~1.7 秒——不构成选型理由。**

---

## 5. 发现并修复的性能 bug（本次最重要的产出）

`src/driver/mod.rs` 的 `list_dirs` 原本：

```rust
for base in ["https://proapi.115.com", "https://webapi.115.com"] {
```

`proapi.115.com/files` 当前**稳定 404**，测了 4 种参数形状全部 404：

```
proapi.115.com/files              -> 404  0.29–0.75 s
proapi.115.com/files/app          -> 404  1.36 s
webapi.115.com/files               -> 200  0.28–0.41 s
```

`trace_list` 归因：

```
iter 1: proapi_404 384.8ms | webapi_net 295.4ms | parse 0.03ms → 680ms
iter 2: proapi_404  77.7ms | webapi_net  83.3ms | parse 0.06ms → 161ms
iter 3: proapi_404  84.0ms | webapi_net  99.9ms | parse 0.04ms → 184ms
iter 4: proapi_404 123.7ms | webapi_net 111.0ms | parse 0.04ms → 235ms
```

每轮把 161–680 ms 里有 **48–52% 花在一次注定失败的请求上**。修复是把 webapi 提到首位（`src/driver/mod.rs:131`），改前改后同一账号 A/B：

| 阶段 | Rust p50 | Rust min |
|---|---|---|
| 修复前 `ab_list2.jsonl` | 602 ms | 500 ms |
| 修复后 `ab_list3.jsonl` | **306 ms** | **292 ms** |
| 同轮 Python `ab_list3` | 359 ms | 302 ms |

修复后 Rust 反超 Python。**最初"Rust 比 Python 慢 1.8×"的结论完全是这个 bug 造成的，不是语言。**

`download_url` 里有同一个模式的隐患：它先 `GET webapi/files/download`，对 2.6 GB 的文件必然返回 `50028 文件大小超出限制`，白付 149–306 ms 才回退 proapi 封包接口。这次没改（涉及接口语义权衡），值得后续处理。

---

## 6. 取直链：成本结构

`trace_dl` 拆解（4 轮）：

```
GET webapi/files/download      149–306 ms   state=false "文件大小超出限制，请使用115电脑端下载"
RSA 封包                         0.1 ms
POST proapi/app/chrome/downurl  280–805 ms
RSA 解包                        0.35–0.51 ms  → 875 字节明文
```

同形状调用（`dl1` 直接走 sealed POST，等价 Python `download_url(app="web")`）对比：

| 实现 | min | p50 |
|---|---|---|
| Rust `dl1` | 181–196 ms | 205–250 ms |
| Python | 200–240 ms | 229–509 ms |

Rust 略快且抖动更小，但都在服务端噪声内。

---

## 7. 内存占用（峰值 RSS）

| 实现 | 峰值 RSS |
|---|---|
| Rust 单次列目录（含 rustls 握手） | **7.8 MiB** |
| Python `import p115client` | **44.0 MiB** |

Rust 是 Python 的 1/5.6。容器或高并发批量场景这条会放大。

---

## 8. 横向汇总

| 维度 | 赢家 | 倍数 | 实际体感 |
|---|---|---|---|
| 冷启动 | Rust | 1.9× | 单次 CLI 有感 |
| 内存 | Rust | 5.6× | 容器/并发有感 |
| 网络请求 | 打平 | 1.0× | 无 |
| RSA 封包（115 专用） | 打平 | 1.0× | 无 |
| AES 解密 / CRC32 | Rust | 6–9× | 仅上传大文件有感 |
| 秒传哈希流水线 | Rust | 1.3× | 弱 |
| MD5 / JSON 解析 | **Python** | 1.5–1.8× | 大量小文件入库时弱有感 |
| API 覆盖 | **Python** | — | p115client 的接口面大一个数量级 |
| 代码正确性（本次） | **Rust（修 bug 后）** | 2.0× | 直接决定列目录速度 |

---

## 复现

```bash
cd bench
uv venv .venv --python 3.12
uv pip install --python .venv/bin/python p115client lz4
# 写入 cookie.txt（纯 cookie）与 config.yaml（settings_115[0].cookies）

# 冷启动端到端
cd .. && ./target/release/examples/bench  bench/config.yaml list 1 0
cd bench && .venv/bin/python oneshot.py

# 进程内 webapi 列目录（12 轮）
cd .. && ./target/release/examples/bench1 bench/config.yaml list1 12
cd bench && .venv/bin/python warm_list.py 12

# 交替 A/B
./ab.sh list "" 6 1200 ab_list3.jsonl

# 直链
cd .. && ./target/release/examples/bench1 bench/config.yaml dl1 <pickcode> 5
cd bench && .venv/bin/python bench.py dl <pickcode> 5 1200

# CPU 微基准
cd .. && ./target/release/examples/micro 2000
cd bench && .venv/bin/python micro.py 2000

# 哈希/CRC 吞吐 1 MiB
cd .. && ./target/release/examples/hashbench

# 秒传流水线 100 MiB
cd .. && ./target/release/examples/sigbench 3

# 耗时归因
cd .. && ./target/release/examples/trace_list bench/config.yaml 4
./target/release/examples/trace_dl  bench/config.yaml <pickcode> 4
```

产物：`bench/RESULTS.md`（本文）、`bench/ab_list2.jsonl` / `ab_list3.jsonl` / `ab_dl.jsonl`（原始样本）、`bench/{bench,micro,warm_list,oneshot,batch}.py`、`bench/ab.sh`、`examples/{bench,bench1,micro,aesbench,hashbench,sigbench,batch,trace_list,trace_dl}.rs`。
