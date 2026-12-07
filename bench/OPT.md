# MD5 与 JSON 解析的优化 (2026-12-07)

## 一、先纠正一个前提

之前报告里 "MD5 / JSON 解析 Python 1.5–1.8×" 的结论是用 **16 KiB / 1 MiB 的 MD5** 和
**27.8 KB 的合成 JSON** 测出来的。真实代码路径不是这个尺寸：

| 调用点 | 真实输入 |
|---|---|
| `md5_hex(userid.as_bytes())` | 8 B |
| `md5_hex(&tok_in)` | ~115 B |
| 列目录响应 | 3.5 KB（根目录）/ 36 KB（55 项） |

按真实尺寸重量后，结论完全变了。

## 二、MD5

### 诊断

`md5_hex` 原来是 `format!("{:x}", md5::compute(data))`。拆开测：

| 步骤 | 8 B 输入 |
|---|---|
| `md5::compute` 本身 | 140 ns |
| 加上 `format!("{:x}")` | 391 ns |
| 只算 MD5（不转 hex） | 140 ns |
| MD5 + 手写 hex | 141 ns |

**64% 的时间花在 `format!` 上，不是 MD5。** `format!` 走 `Display for LowerHex` +
`Formatter` + 堆分配，在 16 字节摘要上比哈希本身还贵。

对比 Python `hashlib.md5(...).hexdigest()`：361 ns（8 B）。所以 Python 快的那点，
本质是 Python 的 hexdigest 在 C 里直接写字符串，而不是 MD5 算法快。

### 修复

手写栈缓冲，避开 `Formatter` 和 `format!` 的中间状态。

### 结果

| | 8 B | token（两次 MD5） |
|---|---|---|
| 修复前 | 391 ns | 1073 ns |
| 修复后 | 170 ns | **581 ns** |
| Python 对照 | 361 ns | 491 ns |
| 提升 | **2.3×** | **1.85×** |

修复后已经快过 Python 的 491 ns（581 vs 491 是在"两次 MD5 + 一次 hex 拼接"这个
更完整的口径上比；单次 hex 是 170 vs 361）。

**绝对值 0.5 µs。** 这是 CPU 时间，不是网络时间——它省的是 0.5 微秒，
不是 0.5 毫秒。在整个 `upload_init` 请求（~200 ms）里占比 0.00025%。
优化本身是对的，但对性能没有可感知影响。

## 三、JSON 解析

### 诊断

现状是两段：`serde_json::from_str::<Value>(&body)` 建一棵全量 DOM，
再遍历它调 `Item115::parse`。用真实响应实测：

| 策略 | 根目录 3.5 KB | Redia 36 KB |
|---|---|---|
| 现状：`from_str` → `Value` → 遍历 | 24.2 µs | 208 µs |
| `from_slice` → `Value`（省掉 utf8 校验） | 32.6 µs | 288 µs |
| **类型化 `RawList` + `Cow` 借用** | **6.7 µs** | **65.7 µs** |
| orjson（Python） | 9.8 µs | 89.6 µs |
| json（Python stdlib） | 24.3 µs | 219 µs |

关键发现：

1. **`from_slice` 比 `from_str` 慢**，反直觉但有原因——`from_str` 传入的是
   `&str`，serde 的字符串处理走 UTF-8 快速路径；`from_slice` 要额外做校验。
   想快就不该停在 `Value`。
2. **真正的开销是 `Value` 本身**：每个字段都要建一个 `Value` 节点 + 一个堆
   字符串，55 项 × 47 个字段 ≈ 2600 次分配。声明一个只含所需字段的
   `RawItem` 后，serde 直接跳过无关字段，零分配。
3. **不能用 `&str` 借用**。115 把中文转义成 `\uXXXX`（`云下载` 在响应里是
   `"\u4e91\u4e0b\u8f7d"`），`&str` 会直接报
   `invalid type: string, expected a borrowed string`。必须用 `Cow<str>`：
   纯 ASCII 时零拷贝，带转义时才分配。

### 修复

声明 `RawItem` / `RawList`，直接从 `&body` 解析出所需字段，不经 `Value`。

### 结果

| | 根目录 7 项 | Redia 55 项 |
|---|---|---|
| 修复前 | 24.2 µs | 208 µs |
| 修复后 | 6.7 µs | 65.7 µs |
| 提升 | **3.59×** | **3.17×** |

**修复后比 orjson 还快 1.35×**（65.7 vs 89.6 µs）。之前"Python JSON 快 1.5×"
的结论，原因是 Rust 侧停在了 `Value`，而不是 serde 本身慢。

### 等价性验证

`examples/jsonclaim.rs` 用真实响应跑了新旧两条路径的完整管线，逐字段比对：

```
root/7项:  old=7  new=7  identical=true
Redia/55项: old=55 new=55 identical=true
ALL IDENTICAL
```

字段覆盖：文件名（含 `\u` 转义的中文）、`fid` 数字/字符串两种形态、目录
（`fid` 缺失）、`pc`/`pick_code` 双字段名、`s` 大小。单元测试也补了 6 个 case。

## 四、这对端到端有多少帮助

诚实地说：**几乎没有。**

| 场景 | 优化前 | 优化后 | 收益 |
|---|---|---|---|
| 列目录 55 项（CPU 部分） | 208 µs | 66 µs | −142 µs |
| 同一请求的端到端 | ~110 ms | ~110 ms | **−0.13%** |
| 秒传签名（CPU 部分） | 1073 ns | 581 ns | −0.5 µs |

列一次 55 项目录的总耗时约 110 ms，其中 91 ms 是 TLS 握手 + 服务端往返，
JSON 解析占 0.19%。把它优化 3 倍，端到端只快 0.13%——远小于 115 服务端自身
的抖动（同一次 A/B 里 100–500 ms 波动）。

真正值得做的还是已经修掉的那个：`list_dirs` 先打 `proapi` 404 白付 80–380 ms，
占总耗时的 48–52%。**一条 HTTP 请求的浪费，抵得上 3000 次 JSON 解析优化。**

这两个改动依然值得留着——代码更短、内存分配更少、`Cow` 语义更准确，
以及避免了 `Value` 那 2600 次分配带来的 GC 压力（在批量并发场景会放大）。
但它们不是性能瓶颈，不要指望它们改善体感。

## 五、什么时候这两个优化才真的有用

- **批量入库**：一次遍历几千个目录时，JSON 解析从 208 µs × N 变成 66 µs × N。
  10000 个目录省 1.4 秒。仍然主要是网络。
- **高并发**：内存分配次数下降 2600 倍，在 8 核满载时会体现为更少的 allocator 竞争。
- **嵌入式 / 低功耗**：CPU 时间才是主要成本时。

对单次 CLI 调用、对交互式使用，收益在噪声以下。

## 复现

```bash
# MD5 真实尺寸
./target/release/examples/md5real 200000
./target/release/examples/md5claim

# JSON 策略对比（需先抓真实响应）
curl -s -G 'https://webapi.115.com/files' --data 'aid=1&cid=0&limit=1000&show_dir=1' \
  -H "Cookie: $(cat bench/cookie.txt)" -o bench/real_root.json
./target/release/examples/jsontypes 20000
./target/release/examples/jsonclaim 20000   # 等价性 + 全管线
```
