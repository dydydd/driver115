//! 115 网盘直连客户端(只用 cookie, 不依赖 Python 的 p115client)。
//!
//! 列目录接口历史上换过域名, 这里 proapi 优先、webapi 兜底,
//! 失败时把 state/errno/错误信息原样带回, 方便定位是 cookie 过期还是网络问题。
//!
//! 模块划分: `account` 账号/空间/配额, `share` 分享, `offline` 离线与云下载,
//! `manage` 回收站/文件操作/播放/签到, `qr` 扫码登录, `upload` 上传与秒传。

use serde_json::{json, Value};
use tracing::warn;

use crate::client::Client;

pub mod account;
pub mod manage;
pub mod offline;
pub mod qr;
pub mod share;
pub mod upload;

pub use account::*;
pub use manage::*;
pub use offline::*;
pub use qr::*;
pub use share::*;
pub use upload::*;

pub(crate) const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36 115Browser/27.0.2.8";

pub struct Dir115 {
    pub id: String,
    pub name: String,
}

/// 取 115 账号 cookie。优先 `settings_115[0]`, 支持 cookie/cookies 两种字段名。
pub fn cookie(st: &Client) -> Result<String, String> {
    let seq = st
        .cfg
        .get("settings_115")
        .and_then(|v| v.as_sequence().cloned())
        .unwrap_or_default();
    // 统一成 owned 值, 避免 &yaml / &json 混用
    let first: serde_yaml::Value = match seq.first() {
        Some(v) => v.clone(),
        None => match st.cfg.get("settings_115") {
            Some(v) if v.is_mapping() => v,
            _ => return Err("未配置 115 账号".into()),
        },
    };
    if let Some(status) = first.get("status") {
        if status.as_bool() == Some(false) {
            return Err("115 账号已停用(status=false)".into());
        }
    }
    let c = first
        .get("cookies")
        .or_else(|| first.get("cookie"))
        .or_else(|| first.get("cookie_str"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if c.is_empty() {
        return Err("115 cookie 为空".into());
    }
    Ok(c)
}

fn parse_list(v: &Value) -> Result<Vec<Dir115>, String> {
    let state = v.get("state");
    if state.and_then(|x| x.as_bool()) == Some(false) {
        let errno = v
            .get("errno")
            .or_else(|| v.get("error"))
            .map(|x| x.to_string())
            .unwrap_or_default();
        let msg = v
            .get("error")
            .or_else(|| v.get("message"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        return Err(format!("115 返回失败 state=false errno={errno} msg={msg}"));
    }
    let arr = v
        .get("data")
        .and_then(|d| {
            if d.is_array() {
                Some(d.clone())
            } else {
                d.get("data").or_else(|| d.get("list")).cloned()
            }
        })
        .unwrap_or_else(|| json!([]));
    let mut out = Vec::new();
    if let Some(list) = arr.as_array() {
        for it in list {
            // 只取目录: 有 cid 且没有 fid
            let cid = it.get("cid").or_else(|| it.get("id")).and_then(|x| {
                if x.is_string() {
                    x.as_str().map(|s| s.to_string())
                } else {
                    x.as_i64().map(|n| n.to_string())
                }
            });
            let Some(cid) = cid else { continue };
            let is_dir = it
                .get("is_dir")
                .and_then(|x| x.as_bool())
                .or_else(|| it.get("cid").map(|c| !c.is_null()))
                .unwrap_or(false);
            if !is_dir {
                continue;
            }
            let name = it
                .get("n")
                .or_else(|| it.get("name"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            out.push(Dir115 { id: cid, name });
        }
    }
    Ok(out)
}

/// 列某个目录的直接子目录。`cid="0"` 是根。
pub async fn list_dirs(st: &Client, cid: &str) -> Result<Vec<Dir115>, String> {
    let ck = cookie(st)?;
    let mut last_err = String::from("no attempt");
    for base in ["https://proapi.115.com", "https://webapi.115.com"] {
        let url = format!("{base}/files");
        let resp = st
            .http
            .get(&url)
            .header("Cookie", &ck)
            .header("User-Agent", UA)
            .header("Referer", "https://115.com/")
            .header("Accept", "application/json, text/plain, */*")
            .query(&[
                ("aid", "1"),
                ("cid", cid),
                ("o", "user_ptime"),
                ("asc", "0"),
                ("offset", "0"),
                ("show_dir", "1"),
                ("limit", "1000"),
                ("snap", "0"),
                ("natsort", "1"),
                ("format", "json"),
                ("cur", "0"),
            ])
            .send()
            .await;
        match resp {
            Ok(r) => {
                let status = r.status();
                let body = r.text().await.unwrap_or_default();
                if !status.is_success() {
                    last_err = format!("{base} HTTP {status}: {}", &body[..body.len().min(120)]);
                    continue;
                }
                let v: Value = match serde_json::from_str(&body) {
                    Ok(v) => v,
                    Err(e) => {
                        last_err = format!("{base} 返回非 JSON({e}): {}", &body[..body.len().min(120)]);
                        continue;
                    }
                };
                match parse_list(&v) {
                    Ok(list) => return Ok(list),
                    Err(e) => {
                        last_err = format!("{base}: {e}");
                        continue;
                    }
                }
            }
            Err(e) => {
                warn!("115 请求 {base} 失败: {e}");
                last_err = format!("{base}: {e}");
            }
        }
    }
    Err(last_err)
}

/// 登录态自检: 能列出根目录即视为有效; 同时给出 cookie 里的 uid
pub async fn check(st: &Client) -> Value {
    let ck = cookie(st).unwrap_or_default();
    let uid = user_id_from_cookie(&ck);
    match list_dirs(st, "0").await {
        Ok(list) => json!({"ok": true, "uid": uid, "root_dirs": list.len(),
            "sample": list.iter().take(5).map(|d| json!({"id": d.id, "name": d.name})).collect::<Vec<_>>()}),
        Err(e) => json!({"ok": false, "uid": uid, "message": e}),
    }
}

/// 从各种错误结构里抠出人能看懂的 message
pub(crate) fn err_msg(v: &Value) -> String {
    ["error_msg", "error", "message", "errmsg"]
        .iter()
        .find_map(|k| v.get(*k).and_then(|x| x.as_str()).filter(|s| !s.is_empty()))
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            let s: String = v.to_string().chars().take(160).collect();
            format!("未知错误: {s}")
        })
}

pub(crate) fn loose_i64(v: &Value) -> i64 {
    if let Some(n) = v.as_i64() {
        return n;
    }
    if let Some(f) = v.as_f64() {
        return f as i64;
    }
    v.as_str()
        .and_then(|s| {
            let t = s.trim();
            t.parse::<i64>().ok().or_else(|| t.parse::<f64>().ok().map(|f| f as i64))
        })
        .unwrap_or(0)
}

pub(crate) fn space_str(n: i64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.2} {}", U[i])
    }
}

/// 统一的 webapi GET: 带 cookie / UA / Referer, 并校验 state
pub(crate) async fn webapi_get(
    st: &Client,
    url: &str,
    query: &[(&str, String)],
) -> Result<Value, String> {
    let ck = cookie(st)?;
    let r = st
        .http
        .get(url)
        .header("Cookie", &ck)
        .header("User-Agent", UA)
        .header("Referer", "https://115.com/")
        .header("Accept", "application/json, text/plain, */*")
        .query(query)
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;
    let status = r.status();
    let body = r.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("HTTP {status}: {}", &body[..body.len().min(160)]));
    }
    let v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("非 JSON({e}): {}", &body[..body.len().min(160)]))?;
    let ok = match v.get("state") {
        Some(Value::Bool(b)) => *b,
        Some(other) => other.as_i64().map(|n| n != 0).unwrap_or(true),
        None => v
            .get("errno")
            .and_then(|x| x.as_i64())
            .map(|n| n == 0)
            .or_else(|| v.get("code").and_then(|x| x.as_i64()).map(|n| n == 0))
            .unwrap_or(true),
    };
    if !ok {
        return Err(format!("{url} 失败: {}", err_msg(&v)));
    }
    Ok(v)
}

/// 通用 POST(form) 并校验 state, 供下面这些接口复用
pub(crate) async fn webapi_post(
    st: &Client,
    url: &str,
    form: &[(String, String)],
) -> Result<Value, String> {
    let ck = cookie(st)?;
    let r = st
        .http
        .post(url)
        .header("Cookie", &ck)
        .header("User-Agent", UA)
        .header("Referer", "https://115.com/")
        .header("Accept", "application/json, text/plain, */*")
        .form(form)
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;
    let status = r.status();
    let body = r.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("HTTP {status}: {}", &body[..body.len().min(160)]));
    }
    let v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("非 JSON({e}): {}", &body[..body.len().min(160)]))?;
    let ok = match v.get("state") {
        Some(Value::Bool(b)) => *b,
        Some(other) => other.as_i64().map(|n| n != 0).unwrap_or(true),
        None => v
            .get("errno")
            .and_then(|x| x.as_i64())
            .map(|n| n == 0)
            .or_else(|| v.get("code").and_then(|x| x.as_i64()).map(|n| n == 0))
            .unwrap_or(true),
    };
    if !ok {
        return Err(format!("{url} 失败: {}", err_msg(&v)));
    }
    Ok(v)
}

// ---------- 回收站 ----------

/// 115 里的一个条目: 目录或文件。
#[derive(Debug, Clone, serde::Serialize)]
pub struct Item115 {
    pub id: String,
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// 文件的 pickcode; 目录没有。
    pub pickcode: Option<String>,
}

impl Item115 {
    fn parse(entry: &Value) -> Option<Self> {
        let name = entry.get("n").or_else(|| entry.get("name"))?.as_str()?.to_string();
        let text = |key: &str| {
            entry.get(key).and_then(|v| match v {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => n.as_i64().map(|n| n.to_string()),
                _ => None,
            })
        };
        let fid = text("fid");
        let cid = text("cid");
        let is_dir = fid.is_none() || fid.as_deref() == Some("0");
        let id = if is_dir { cid.or_else(|| text("id"))? } else { fid? };
        let size = entry.get("s").and_then(Value::as_u64).unwrap_or(0);
        let pickcode = entry
            .get("pc")
            .or_else(|| entry.get("pick_code"))
            .and_then(Value::as_str)
            .map(str::to_string);
        Some(Self { id, name, is_dir, size, pickcode })
    }
}

/// 列某个目录里的全部条目(目录在前、文件也在), `cid="0"` 是根。
///
/// 与 [`list_dirs`] 的区别: 这里要的是文件, 因为播放要的是 pickcode。
pub async fn list_files(st: &Client, cid: &str) -> Result<Vec<Item115>, String> {
    let ck = cookie(st)?;
    let mut out = Vec::new();
    let mut offset = 0usize;
    loop {
        let mut last_err = String::from("no attempt");
        let mut page: Option<(Vec<Item115>, usize)> = None;
        for base in ["https://webapi.115.com", "https://proapi.115.com"] {
            let resp = st
                .http
                .get(format!("{base}/files"))
                .header("Cookie", &ck)
                .header("User-Agent", UA)
                .header("Referer", "https://115.com/")
                .header("Accept", "application/json, text/plain, */*")
                .query(&[
                    ("aid", "1"),
                    ("cid", cid),
                    ("o", "user_ptime"),
                    ("asc", "0"),
                    ("offset", &offset.to_string()),
                    ("show_dir", "1"),
                    ("limit", "1000"),
                    ("snap", "0"),
                    ("natsort", "1"),
                    ("format", "json"),
                    ("cur", "0"),
                ])
                .send()
                .await;
            let body = match resp {
                Ok(r) => r.text().await.unwrap_or_default(),
                Err(e) => {
                    last_err = format!("{base}: {e}");
                    continue;
                }
            };
            let v: Value = match serde_json::from_str(&body) {
                Ok(v) => v,
                Err(e) => {
                    last_err = format!("{base} 返回非 JSON({e}): {}", head(&body));
                    continue;
                }
            };
            if v.get("state").and_then(Value::as_bool) == Some(false) {
                last_err = format!("{base}: 115 拒绝列目录: {}", head(&body));
                continue;
            }
            let data = v.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
            let items: Vec<Item115> = data.iter().filter_map(Item115::parse).collect();
            let total = v.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
            page = Some((items, total));
            break;
        }
        let Some((items, total)) = page else {
            return Err(last_err);
        };
        let received = items.len();
        out.extend(items);
        offset += received;
        if offset >= total {
            break;
        }
    }
    Ok(out)
}

/// 按路径找一个条目, `/` 分段, 例如 `/媒体库/电影/片.mkv`。
pub async fn resolve_path(st: &Client, path: &str) -> Result<Item115, String> {
    let mut parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err("路径是空的".into());
    }
    let name = parts.pop().unwrap_or_default();
    let mut cid = "0".to_string();
    for part in parts {
        let items = list_files(st, &cid).await?;
        cid = items
            .iter()
            .find(|item| item.is_dir && item.name == part)
            .map(|item| item.id.clone())
            .ok_or_else(|| format!("115 里没有目录 {part:?} (在 {cid} 下)"))?;
    }
    let items = list_files(st, &cid).await?;
    items
        .into_iter()
        .find(|item| item.name == name)
        .ok_or_else(|| format!("115 里没有 {name:?}"))
}

/// 取一个文件的下载直链。
///
/// 115 把直链绑在请求它的 User-Agent 上 (`f=1`), 所以换链时用的 UA 必须和真正
/// 下载时一致; 传 `None` 用客户端自己的 UA。链接还会过期, 别缓存太久。
pub async fn download_url(st: &Client, pickcode: &str, ua: Option<&str>) -> Result<String, String> {
    let ck = cookie(st)?;
    let ua = ua.unwrap_or(UA);

    // 网页接口: 不用封包, 多数文件够用。
    let resp = st
        .http
        .get("https://webapi.115.com/files/download")
        .header("Cookie", &ck)
        .header("User-Agent", ua)
        .header("Referer", "https://115.com/")
        .query(&[("pickcode", pickcode)])
        .send()
        .await;
    if let Ok(r) = resp {
        let body = r.text().await.unwrap_or_default();
        if let Ok(v) = serde_json::from_str::<Value>(&body) {
            if v.get("state").and_then(Value::as_bool) != Some(false) {
                if let Some(url) = find_url(&v) {
                    return Ok(url);
                }
            }
        }
    }

    // 客户端接口: 同样的请求, 请求体封起来。
    let body = serde_json::to_string(&json!({ "pickcode": pickcode })).map_err(|e| e.to_string())?;
    let sealed = crate::cipher::rsa_encrypt(body.as_bytes());
    let resp = st
        .http
        .post("https://proapi.115.com/app/chrome/downurl")
        .header("Cookie", &ck)
        .header("User-Agent", ua)
        .header("Referer", "https://115.com/")
        .form(&[("data", sealed)])
        .send()
        .await
        .map_err(|e| format!("115 downurl 请求失败: {e}"))?;
    let body = resp.text().await.unwrap_or_default();
    let v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("115 downurl 返回非 JSON({e}): {}", head(&body)))?;
    if let Some(sealed) = v.get("data").and_then(Value::as_str) {
        let plain = crate::cipher::rsa_decrypt(sealed)?;
        let opened: Value = serde_json::from_slice(&plain)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&plain).into_owned()));
        return find_url(&opened)
            .ok_or_else(|| format!("115 downurl 里没有直链: {}", head(&String::from_utf8_lossy(&plain))));
    }
    find_url(&v).ok_or_else(|| format!("115 downurl 拒绝了: {}", head(&body)))
}

/// 从各种形状的答案里挖出那个 http 地址。
fn find_url(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if text.starts_with("http://") || text.starts_with("https://") => {
            Some(text.clone())
        }
        Value::Array(items) => items.iter().find_map(find_url),
        Value::Object(map) => {
            for key in ["file_url", "url", "download_url"] {
                if let Some(found) = map.get(key).and_then(find_url) {
                    return Some(found);
                }
            }
            map.values().find_map(find_url)
        }
        _ => None,
    }
}

fn head(text: &str) -> String {
    text.chars().take(200).collect::<String>().replace('\n', " ")
}

#[cfg(test)]
mod download_tests {
    use super::*;

    #[test]
    fn 条目按字段解析() {
        let file: Value = serde_json::from_str(
            r#"{"n":"片.mkv","fid":123,"cid":"456","pc":"abcdef","s":7044813244}"#,
        )
        .unwrap();
        let item = Item115::parse(&file).unwrap();
        assert!(!item.is_dir);
        assert_eq!(item.id, "123");
        assert_eq!(item.name, "片.mkv");
        assert_eq!(item.pickcode.as_deref(), Some("abcdef"));
        assert_eq!(item.size, 7044813244);

        let dir: Value =
            serde_json::from_str(r#"{"n":"电影","cid":"789","fid":0}"#).unwrap();
        let item = Item115::parse(&dir).unwrap();
        assert!(item.is_dir);
        assert_eq!(item.id, "789");
        assert!(item.pickcode.is_none());
    }

    #[test]
    fn 直链从各种形状里挖出来() {
        let flat: Value = serde_json::from_str(r#"{"file_url":"https://cdn/x.mkv"}"#).unwrap();
        assert_eq!(find_url(&flat).as_deref(), Some("https://cdn/x.mkv"));
        let nested: Value = serde_json::from_str(
            r#"{"123":{"file_name":"x.mkv","url":{"url":"https://cdn/y.mkv?t=1"}}}"#,
        )
        .unwrap();
        assert_eq!(find_url(&nested).as_deref(), Some("https://cdn/y.mkv?t=1"));
        assert!(find_url(&json!({"state": false})).is_none());
    }
}
