# download_url: 修掉必然失败的 GET 往返

## 问题

原实现先 `GET https://webapi.115.com/files/download?pickcode=...`, 失败才走
`POST https://proapi.115.com/app/chrome/downurl`(RSA 封包)。

对 >200 MB 的文件, 那个 GET **必然**返回:

```
{"state":false,"msg":"文件大小超出限制，请使用115电脑端下载","msg_code":50028,...}
```

于是每次取链都白付一次往返。实测 (5 轮, 同一 pickcode):

| | min | p50 | max | sd |
|---|---|---|---|---|
| 旧逻辑 (GET 先) | 418 ms | **565 ms** | 2234 ms | 686 ms |
| 新逻辑 (proapi 先) | 405 ms | **493 ms** | 693 ms | 97 ms |

中位数省 13%, 但**尾部抖动从 2234 ms 降到 693 ms, 标准差 686→97** ——
这才是真实收益: 旧逻辑撞上 CDN 慢响应时, 那次注定失败的 GET 会拖到两秒多。

## 只调换顺序不够: f 参数

调换后必须先搞清一件事 —— 两条路径返回的链接约束不一样。实测结论:

**`f` 由请求时的 User-Agent 决定, 与用哪个接口无关。**

| 请求 UA | proapi 返回 | webapi GET 返回 |
|---|---|---|
| 空 | `f=1` | (对 >200MB 报 50028) |
| 浏览器 UA | `f=3` | `f=3` |

- `f=1`: 下载时带同一个 UA 即可。
- `f=3`: 除 UA 外**还要 Cookie**, 否则 CDN 回 403。

原实现默认用 `UA` 常量(浏览器串), 所以它一直发的都是 `f=3` 链接, 而调用方
拿到的说明只写了 "UA 必须一致"。这是原有的隐性坑。

## f=3 到底要哪个 cookie

这是整个排查里最绕的一段, 试过错的方向:

| 尝试 | 结果 |
|---|---|
| 只带 UA | 403 `no cookie` |
| UA + proapi 302 上的 `acw_tc` | 403 `no cookie value` |
| UA + 完整登录 cookie (UID/CID/SEID/KID) | 403 `no cookie value` |
| **UA + dl302 中转下发的 cookie** | **206 + 真实数据** |

关键在 `proapi` 先回 `302`, `Location` 指向 `dl.115cdn.net/files/dl302?t=...`。
访问那一跳会返回:

- 真正的封包数据(解开就是直链)
- `Set-Cookie: <32位hex>; path=/<文件目录哈希>; Max-Age=128464`(36 小时)

**这一枚 path 限定的 cookie 才是 `f=3` 下载时要带的东西。** 登录 cookie 反而无效,
因为 CDN 只认自己下发的那张票。

原实现用的是默认 client, `reqwest` 会自动跟掉那个 302, 于是这枚 cookie 直接丢了
—— 即使调用方知道要带 cookie 也无从获取。

## 改动

`src/driver/mod.rs`:

1. `download_url` 改成 proapi 优先, webapi GET 降为兜底。
2. 默认请求用**空 UA**, 于是拿到 `f=1` 的链 —— 调用方只需要 UA, 不需要管 cookie。
   显式传 `ua` 时才是 `f=3`, 行为与以前一致。
3. proapi 那一步改用 no-redirect client, 正确读出 302 的 `Location` 和 `Set-Cookie`。
4. 302 存在时跟进 `dl302`, 解开它的封包拿直链, 并把它下发的 cookie 一并返回。
5. 新增 `download_url_with_cookie(...) -> Result<(String, Option<String>)>`:
   把 cookie 交出来。`download_url` 变成它的薄封装, 保持旧签名与旧行为。

`collect_set_cookie` 从 "只认 `uid=` 前缀" 改成 "收集所有 `name=value`",
因为上游实际下发的是 `acw_tc` / path 限定票, 名字不固定。

## 验证

两条路径都做了真实下载(不是只看状态码):

| 场景 | 拿到的链 | 下载结果 |
|---|---|---|
| 默认(空 UA) | `f=1` | 206, 4096 字节, `ftypisom...moov` (真实 MP4) |
| 浏览器 UA + 返回的 cookie | `f=3` | 206, 4096 字节, 同上 |

2.6 GB 的文件两条路都能取到链(老逻辑对此只会拿到 50028)。

单测从 9 增至 11 个, 全过:

```
test driver::download_url_tests::收集所有_set_cookie ... ok
test driver::download_url_tests::直链字段兼容 ... ok
test result: ok. 11 passed; 0 failed; 1 ignored
```

## 需要的调用方注意

`download_url(client, pickcode, None)` 现在拿到的是 `f=1` 链, 只需 UA 一致。
若你显式传了浏览器 UA, 请改用 `download_url_with_cookie` 并把返回的第二个值
作为 `Cookie` 头带上, 否则下载会 403。

## 复现

```bash
# 两种 UA 的真实下载验证
./target/release/examples/dltest bench/config.yaml <pickcode> "" none
./target/release/examples/dltest bench/config.yaml <pickcode> "<浏览器UA>" cookie

# 性能
./target/release/examples/bench bench/config.yaml dl <pickcode> 5 1800
```
