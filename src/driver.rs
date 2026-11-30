//! 115 网盘直连客户端(只用 cookie, 不依赖 Python 的 p115client)。
//!
//! 列目录接口历史上换过域名, 这里 proapi 优先、webapi 兜底,
//! 失败时把 state/errno/错误信息原样带回, 方便定位是 cookie 过期还是网络问题。

use serde_json::{json, Value};
use tracing::warn;

use crate::client::Client;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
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

/// 从 cookie 串里取 UID 原始值(115 的 UID 形如 `1234567_A1_xxxxx`)
pub fn uid_from_cookie(cookie: &str) -> Option<String> {
    cookie
        .split(';')
        .filter_map(|p| p.trim().strip_prefix("UID="))
        .map(|s| s.trim().to_string())
        .find(|s| !s.is_empty())
}

/// 从 cookie 串里取纯数字 user id(115 的 uid 签名/展示都用这个数字前缀)
pub fn user_id_from_cookie(cookie: &str) -> Option<String> {
    let raw = uid_from_cookie(cookie)?;
    let id: String = raw.chars().take_while(|c| c.is_ascii_digit()).collect();
    if id.is_empty() { None } else { Some(id) }
}

/// 用户信息: 昵称 / VIP / 空间容量等。
///
/// 115 的 `webapi.115.com/user/info` 把 id 放在 `data.user_id` 里, 而前端常读
/// `uid` / `data.uid`, 所以这里统一补齐: 顶层 `uid` 与 `data.uid` 一定存在,
/// 值优先取接口返回的 user_id, 取不到就用 cookie 里的 UID 数字前缀。
pub async fn user_info(st: &Client) -> Result<Value, String> {
    let ck = cookie(st)?;
    let r = st
        .http
        .get("https://webapi.115.com/user/info")
        .header("Cookie", &ck)
        .header("User-Agent", UA)
        .header("Referer", "https://115.com/")
        .header("Accept", "application/json, text/plain, */*")
        .send()
        .await
        .map_err(|e| format!("user/info 请求失败: {e}"))?;
    let body = r.text().await.unwrap_or_default();
    let mut v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("user/info 非 JSON({e}): {}", &body[..body.len().min(140)]))?;

    let cookie_uid = user_id_from_cookie(&ck);
    let api_uid = v
        .pointer("/data/user_id")
        .and_then(|x| {
            if let Some(n) = x.as_u64() {
                Some(n.to_string())
            } else {
                x.as_str().map(|s| s.to_string())
            }
        });
    let uid = api_uid.or(cookie_uid);
    if let Some(obj) = v.as_object_mut() {
        if let Some(u) = &uid {
            obj.insert("uid".to_string(), json!(u));
            if let Some(data) = obj.get_mut("data").and_then(|d| d.as_object_mut()) {
                data.entry("uid".to_string()).or_insert_with(|| json!(u));
            }
        }
    }
    Ok(v)
}

// ===================== 分享: 解析 / 快照 / 转存 =====================

// ===================== 空间 / VIP / 配额 =====================

/// 从各种错误结构里抠出人能看懂的 message
fn err_msg(v: &Value) -> String {
    ["error_msg", "error", "message", "errmsg"]
        .iter()
        .find_map(|k| v.get(*k).and_then(|x| x.as_str()).filter(|s| !s.is_empty()))
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            let s: String = v.to_string().chars().take(160).collect();
            format!("未知错误: {s}")
        })
}

fn loose_i64(v: &Value) -> i64 {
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

/// 115 的空间字段形如 `{"size": "12345", "size_format": "12.06KB"}`
fn space_field(v: &Value) -> Value {
    let bytes = loose_i64(v.get("size").unwrap_or(&Value::Null));
    let text = v
        .get("size_format")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| space_str(bytes));
    json!({"bytes": bytes, "text": text})
}

/// 账号/空间概览: GET `webapi.115.com/files/index_info`
///
/// `count_space_nums`: 0 = 各类文件数量统计, 1 = 登录设备列表。
/// 返回值把 115 的 `space_info.all_total/all_use/all_remain` 归一化成
/// `{bytes, text}`, 并合并 `user/info` 的昵称与 VIP 信息(取不到就为 null)。
pub async fn index_info(st: &Client, count_space_nums: u8) -> Result<Value, String> {
    let ck = cookie(st)?;
    let v = webapi_get(
        st,
        "https://webapi.115.com/files/index_info",
        &[("count_space_nums", count_space_nums.to_string())],
    )
    .await?;

    let d = v.get("data").cloned().unwrap_or_else(|| json!({}));
    let sp = d.get("space_info").cloned().unwrap_or_else(|| json!({}));
    let field = |k: &str| {
        sp.get(k)
            .or_else(|| d.get(k))
            .cloned()
            .unwrap_or(Value::Null)
    };
    let total = space_field(&field("all_total"));
    let used = space_field(&field("all_use"));
    let remain = space_field(&field("all_remain"));
    let total_b = loose_i64(total.get("bytes").unwrap_or(&Value::Null));
    let used_b = loose_i64(used.get("bytes").unwrap_or(&Value::Null));
    let used_p = if total_b > 0 {
        (used_b as f64) * 10000.0 / (total_b as f64) / 100.0
    } else {
        0.0
    };

    let ui = user_info(st).await.unwrap_or(Value::Null);
    let uid = ui
        .get("uid")
        .cloned()
        .filter(|x| !x.is_null())
        .or_else(|| user_id_from_cookie(&ck).map(|s| json!(s)))
        .unwrap_or(Value::Null);
    let user_name = ui
        .pointer("/data/user_name")
        .cloned()
        .unwrap_or(Value::Null);

    Ok(json!({
        "uid": uid,
        "user_id": uid,
        "user_name": user_name,
        "vip": vip_summary(&ui),
        "space": {
            "all_total": total,
            "all_use": used,
            "all_remain": remain,
            "used_percent": (used_p * 100.0).round() / 100.0,
        },
        "count": d.get("count").cloned().unwrap_or(Value::Null),
        "devices": d.get("devices").cloned().unwrap_or(Value::Null),
        "raw": v,
    }))
}

/// 从 `user/info` 的响应里挑出 VIP 字段(115 各端字段名不完全一致, 全部保留在 raw)
fn vip_summary(ui: &Value) -> Value {
    let d = ui.get("data").cloned().unwrap_or_else(|| json!({}));
    let is_vip = d
        .get("vip")
        .and_then(|x| {
            if let Some(b) = x.as_bool() {
                Some(b)
            } else if let Some(n) = x.as_i64() {
                Some(n > 0)
            } else {
                x.get("level").and_then(|l| l.as_i64()).map(|l| l > 0)
            }
        })
        .or_else(|| d.get("is_vip").and_then(|x| x.as_bool()));
    let level = d
        .get("vip_level")
        .cloned()
        .or_else(|| d.get("vip").and_then(|v| v.get("level").cloned()))
        .unwrap_or(Value::Null);
    let expire = d
        .get("vip_expire")
        .cloned()
        .or_else(|| d.get("vip").and_then(|v| v.get("expire").cloned()))
        .unwrap_or(Value::Null);
    json!({
        "is_vip": is_vip,
        "level": level,
        "expire": expire,
        "raw": {
            "vip": d.get("vip").cloned().unwrap_or(Value::Null),
            "vip_info": d.get("vip_info").cloned().unwrap_or(Value::Null),
            "is_vip": d.get("is_vip").cloned().unwrap_or(Value::Null),
            "vip_level": d.get("vip_level").cloned().unwrap_or(Value::Null),
            "vip_expire": d.get("vip_expire").cloned().unwrap_or(Value::Null),
        },
    })
}

/// 统一的 webapi GET: 带 cookie / UA / Referer, 并校验 state
async fn webapi_get(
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

/// 存储空间统计(简略): GET `proapi.115.com/android/user/space_info`
pub async fn user_space_info(st: &Client) -> Result<Value, String> {
    webapi_get(st, "https://proapi.115.com/android/user/space_info", &[]).await
}

/// 上传配额: GET `uplb.115.com/3.0/getuploadquota.php`
pub async fn upload_quota(st: &Client) -> Result<Value, String> {
    webapi_get(st, "https://uplb.115.com/3.0/getuploadquota.php", &[]).await
}

/// 免登录下载流量配额(分享直链的每日消耗额度): GET `webapi.115.com/user/notlogin_dl_quota`
pub async fn dl_quota(st: &Client) -> Result<Value, String> {
    webapi_get(st, "https://webapi.115.com/user/notlogin_dl_quota", &[]).await
}

/// VIP 限制查询: GET `webapi.115.com/user/vip_limit?feature=N`
///
/// `feature=2` 是 115 网页端默认查询的那一档(离线/转存相关限制)。
pub async fn vip_limit(st: &Client, feature: u32) -> Result<Value, String> {
    webapi_get(
        st,
        "https://webapi.115.com/user/vip_limit",
        &[("feature", feature.to_string())],
    )
    .await
}

#[cfg(test)]
mod uid_tests {
    use super::*;

    #[test]
    fn parses_uid_from_cookie() {
        let ck = "UID=1234567_A1_abcdef; CID=xyz; SEID=s1; KID=k1";
        assert_eq!(uid_from_cookie(ck).as_deref(), Some("1234567_A1_abcdef"));
        assert_eq!(user_id_from_cookie(ck).as_deref(), Some("1234567"));
    }

    #[test]
    fn missing_uid_is_none() {
        assert_eq!(uid_from_cookie("CID=1; SEID=2"), None);
        assert_eq!(user_id_from_cookie("UID=; CID=1"), None);
        assert_eq!(user_id_from_cookie("UID=abc; CID=1"), None);
    }
}

/// 从分享链接里解析 (share_code, receive_code)
/// 支持 https://115.com/s/xxxx?password=yyyy 、 https://115cdn.com/s/xxxx 、
/// 以及直接给 share_code 的形式
pub fn parse_share(url: &str) -> Result<(String, String), String> {
    let raw = url.trim();
    if raw.is_empty() {
        return Err("分享链接为空".into());
    }
    // 纯 code
    if !raw.contains('/') && !raw.contains('?') {
        return Ok((raw.to_string(), String::new()));
    }
    let mut code = String::new();
    for marker in ["/s/", "share_code=", "/share/"] {
        if let Some(pos) = raw.find(marker) {
            let rest = &raw[pos + marker.len()..];
            let end = rest
                .find(|c: char| c == '?' || c == '&' || c == '/' || c == '#')
                .unwrap_or(rest.len());
            code = rest[..end].to_string();
            if !code.is_empty() {
                break;
            }
        }
    }
    if code.is_empty() {
        return Err(format!("无法从链接解析 share_code: {raw}"));
    }
    let mut pw = String::new();
    for marker in ["password=", "pwd=", "receive_code=", "code="] {
        if let Some(pos) = raw.find(marker) {
            let rest = &raw[pos + marker.len()..];
            let end = rest.find(|c: char| c == '&' || c == '#').unwrap_or(rest.len());
            pw = rest[..end].to_string();
            if !pw.is_empty() {
                break;
            }
        }
    }
    Ok((code, pw))
}

fn space_str(n: i64) -> String {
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

/// 分享快照: 返回 {count, total_size, files:[...]}
pub async fn share_snap(
    st: &Client,
    share_code: &str,
    receive_code: &str,
) -> Result<Value, String> {
    let ck = cookie(st)?;
    // webapi 是权威端点(proapi 没有 /share/snap, 会 404 盖掉真实原因)
    let mut last = String::from("no attempt");
    for base in ["https://webapi.115.com"] {
        let url = format!("{base}/share/snap");
        let r = st
            .http
            .get(&url)
            .header("Cookie", &ck)
            .header("User-Agent", UA)
            .header("Referer", "https://115.com/")
            .query(&[
                ("share_code", share_code),
                ("receive_code", receive_code),
                ("offset", "0"),
                ("limit", "100"),
                ("asc", "1"),
            ])
            .send()
            .await;
        match r {
            Ok(resp) => {
                let status = resp.status();
                let body = resp.text().await.unwrap_or_default();
                if !status.is_success() {
                    last = format!("{base} HTTP {status}");
                    continue;
                }
                let v: Value = match serde_json::from_str(&body) {
                    Ok(v) => v,
                    Err(e) => {
                        last = format!("{base} 非JSON({e})");
                        continue;
                    }
                };
                if v.get("state").and_then(|x| x.as_bool()) == Some(false) {
                    let em = v
                        .get("error_msg")
                        .or_else(|| v.get("error"))
                        .and_then(|x| x.as_str())
                        .unwrap_or("");
                    // 需要提取码
                    if em.contains("提取码") || em.contains("password") {
                        return Err(format!("需要提取码或提取码错误: {em}"));
                    }
                    if em.contains("参数错误") {
                        return Err(format!(
                            "分享码或提取码不正确(115: {em}) share_code={share_code} receive_code={receive_code:?}"
                        ));
                    }
                    return Err(format!("115: {em}"));
                }
                let d = v.get("data").cloned().unwrap_or_else(|| json!({}));
                let list = d.get("list").and_then(|x| x.as_array()).cloned().unwrap_or_default();
                let total: i64 = list
                    .iter()
                    .map(|x| x.get("s").and_then(|s| s.as_i64()).unwrap_or(0))
                    .sum();
                let files: Vec<Value> = list
                    .iter()
                    .take(200)
                    .map(|x| {
                        json!({
                            "id": x.get("fid").or_else(|| x.get("cid")).cloned().unwrap_or(Value::Null),
                            "name": x.get("n").cloned().unwrap_or(json!("")),
                            "size": x.get("s").and_then(|s| s.as_i64()).unwrap_or(0),
                            "is_dir": x.get("cid").map(|c| !c.is_null()).unwrap_or(false),
                        })
                    })
                    .collect();
                return Ok(json!({
                    "share_code": share_code,
                    "receive_code": receive_code,
                    "count": list.len(),
                    "total_size": total,
                    "total_size_text": space_str(total),
                    "files": files,
                }));
            }
            Err(e) => last = format!("{base}: {e}"),
        }
    }
    Err(last)
}

/// 转存分享到指定目录
pub async fn share_receive(
    st: &Client,
    share_code: &str,
    receive_code: &str,
    file_ids: &str,
    to_cid: &str,
) -> Result<Value, String> {
    let ck = cookie(st)?;
    let url = "https://webapi.115.com/share/receive";
    let r = st
        .http
        .post(url)
        .header("Cookie", &ck)
        .header("User-Agent", UA)
        .header("Referer", "https://115.com/")
        .form(&[
            ("share_code", share_code),
            ("receive_code", receive_code),
            ("file_id", file_ids),
            ("cid", to_cid),
        ])
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;
    let status = r.status();
    let body = r.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("HTTP {status}: {}", &body[..body.len().min(160)]));
    }
    let v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("返回非 JSON({e}): {}", &body[..body.len().min(160)]))?;
    if v.get("state").and_then(|x| x.as_bool()) == Some(false) {
        let em = v
            .get("error_msg")
            .or_else(|| v.get("error"))
            .and_then(|x| x.as_str())
            .unwrap_or("未知错误");
        return Err(format!("转存失败: {em}"));
    }
    Ok(json!({"share_code": share_code, "to_cid": to_cid,
        "raw": v.get("data").cloned().unwrap_or(Value::Null)}))
}

/// 离线下载(磁力/ED2K/HTTP)。
///
/// 实测: `webapi.115.com/offine/task` 已废弃(返回"服务器开小差了"),
/// `webapi.115.com/offline/task` 直接 404,
/// 真正可用的是老练接口 `115.com/web/lixian/?ct=lixian&ac=add_task_url`。
pub async fn offline_add(st: &Client, url: &str, to_cid: &str) -> Result<Value, String> {
    let ck = cookie(st)?;
    let u = url.trim();
    if u.is_empty() {
        return Err("缺少 url".into());
    }
    let cid = if to_cid.trim().is_empty() { "0" } else { to_cid };
    let full = "https://115.com/web/lixian/?ct=lixian&ac=add_task_url";
    let r = st
        .http
        .post(full)
        .header("Cookie", &ck)
        .header("User-Agent", UA)
        .header("Referer", "https://115.com/")
        .header("Accept", "application/json, text/plain, */*")
        .form(&[("url", u), ("wp_path_id", cid)])
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;
    let status = r.status();
    let body = r.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("HTTP {status}: {}", &body[..body.len().min(160)]));
    }
    let v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("返回非 JSON({e}): {}", &body[..body.len().min(160)]))?;
    if v.get("state").and_then(|x| x.as_bool()) != Some(true) {
        let em = v
            .get("error")
            .or_else(|| v.get("error_msg"))
            .or_else(|| v.get("message"))
            .and_then(|x| x.as_str())
            .unwrap_or("未知错误");
        return Err(format!("提交离线任务失败: {em}"));
    }
    Ok(json!({
        "url": u,
        "to_cid": cid,
        "info_hash": v.get("info_hash").cloned().unwrap_or(Value::Null),
        "name": v.get("name").cloned().unwrap_or(Value::Null),
    }))
}

/// 离线任务列表
pub async fn offline_tasks(st: &Client) -> Result<Vec<Value>, String> {
    let ck = cookie(st)?;
    let r = st
        .http
        .get("https://115.com/web/lixian/?ct=lixian&ac=task_lists")
        .header("Cookie", &ck)
        .header("User-Agent", UA)
        .header("Referer", "https://115.com/")
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;
    let body = r.text().await.unwrap_or_default();
    let v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("返回非 JSON({e}): {}", &body[..body.len().min(140)]))?;
    let arr = v.get("tasks").and_then(|t| t.as_array()).cloned().unwrap_or_default();
    let out = arr
        .iter()
        .map(|t| {
            let pct = t.get("percentDone").and_then(|x| x.as_f64()).unwrap_or(0.0);
            json!({
                "info_hash": t.get("info_hash").cloned().unwrap_or(Value::Null),
                "name": t.get("name").cloned().unwrap_or(json!("")),
                "size": t.get("size").cloned().unwrap_or(json!(0)),
                "status": t.get("status").cloned().unwrap_or(Value::Null),
                "percent": pct,
                "done": pct >= 100.0,
                "add_time": t.get("add_time").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    Ok(out)
}

/// 删除离线任务(按 info_hash, 逗号分隔可删多个)
pub async fn offline_delete(st: &Client, hashes: &str) -> Result<Value, String> {
    let ck = cookie(st)?;
    let h = hashes.trim();
    if h.is_empty() {
        return Err("缺少 info_hash".into());
    }
    let r = st
        .http
        .post("https://115.com/web/lixian/?ct=lixian&ac=task_del")
        .header("Cookie", &ck)
        .header("User-Agent", UA)
        .header("Referer", "https://115.com/")
        .form(&[("hash[0]", h), ("flag", "0")])
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;
    let body = r.text().await.unwrap_or_default();
    let v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("返回非 JSON({e}): {}", &body[..body.len().min(140)]))?;
    if v.get("state").and_then(|x| x.as_bool()) == Some(false) {
        let em = v.get("error").and_then(|x| x.as_str()).unwrap_or("未知错误");
        return Err(format!("删除失败: {em}"));
    }
    Ok(json!({"deleted": h, "raw": v}))
}

/// 移动文件/文件夹: 从 pid 移到 target_cid
pub async fn move_files(
    st: &Client,
    file_ids: &str,
    from_pid: &str,
    to_cid: &str,
) -> Result<Value, String> {
    let ck = cookie(st)?;
    let ids: Vec<&str> = file_ids.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if ids.is_empty() {
        return Err("缺少 fid".into());
    }
    // 115 的批量参数是 fid[0]=..&fid[1]=..
    let mut form: Vec<(String, String)> = Vec::new();
    for (i, id) in ids.iter().enumerate() {
        form.push((format!("fid[{i}]"), (*id).to_string()));
    }
    form.push(("pid".into(), if from_pid.trim().is_empty() { "0".into() } else { from_pid.into() }));
    form.push(("cid".into(), if to_cid.trim().is_empty() { "0".into() } else { to_cid.into() }));
    let r = st
        .http
        .post("https://webapi.115.com/files/move")
        .header("Cookie", &ck)
        .header("User-Agent", UA)
        .header("Referer", "https://115.com/")
        .form(&form)
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;
    let body = r.text().await.unwrap_or_default();
    let v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("返回非 JSON({e}): {}", &body[..body.len().min(140)]))?;
    if v.get("state").and_then(|x| x.as_bool()) == Some(false) {
        let em = v
            .get("error")
            .or_else(|| v.get("error_msg"))
            .and_then(|x| x.as_str())
            .unwrap_or("未知错误");
        return Err(format!("移动失败: {em}"));
    }
    Ok(json!({"moved": ids.len(), "from_pid": from_pid, "to_cid": to_cid}))
}

/// 批量删除(进回收站)
pub async fn delete_files(st: &Client, file_ids: &str) -> Result<usize, String> {
    let ck = cookie(st)?;
    let ids: Vec<&str> = file_ids.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if ids.is_empty() {
        return Err("缺少 fid".into());
    }
    let mut form: Vec<(String, String)> = Vec::new();
    for (i, id) in ids.iter().enumerate() {
        form.push((format!("fid[{i}]"), (*id).to_string()));
    }
    let r = st
        .http
        .post("https://webapi.115.com/rb/delete")
        .header("Cookie", &ck)
        .header("User-Agent", UA)
        .header("Referer", "https://115.com/")
        .form(&form)
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;
    let body = r.text().await.unwrap_or_default();
    let v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("返回非 JSON({e}): {}", &body[..body.len().min(140)]))?;
    if v.get("state").and_then(|x| x.as_bool()) == Some(false) {
        let em = v.get("error").and_then(|x| x.as_str()).unwrap_or("未知错误");
        return Err(format!("删除失败: {em}"));
    }
    Ok(ids.len())
}

/// 网盘内文件搜索
pub async fn search(
    st: &Client,
    keyword: &str,
    cid: &str,
    limit: usize,
    offset: usize,
) -> Result<(i64, Vec<Value>), String> {
    let ck = cookie(st)?;
    let kw = keyword.trim();
    if kw.is_empty() {
        return Err("缺少搜索关键词".into());
    }
    let cid = if cid.trim().is_empty() { "0" } else { cid.trim() };
    let r = st
        .http
        .get("https://webapi.115.com/files/search")
        .header("Cookie", &ck)
        .header("User-Agent", UA)
        .header("Referer", "https://115.com/")
        .query(&[
            ("search_value", kw),
            ("cid", cid),
            ("limit", &limit.to_string()),
            ("offset", &offset.to_string()),
            ("format", "json"),
            ("aid", "1"),
            ("show_dir", "1"),
        ])
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;
    let status = r.status();
    let body = r.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("HTTP {status}: {}", &body[..body.len().min(140)]));
    }
    let v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("返回非 JSON({e}): {}", &body[..body.len().min(140)]))?;
    if v.get("state").and_then(|x| x.as_bool()) == Some(false) {
        let em = v.get("error").and_then(|x| x.as_str()).unwrap_or("未知错误");
        return Err(format!("搜索失败: {em}"));
    }
    let count = v.get("count").and_then(|x| x.as_i64()).unwrap_or(0);
    let arr = v.get("data").and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let items = arr
        .iter()
        .map(|it| {
            // 115 搜索结果: 目录只有 cid; 文件有 fid, cid 是它所在的父目录
            let has_fid = it.get("fid").map(|x| !x.is_null()).unwrap_or(false);
            let is_dir = !has_fid && it.get("cid").map(|x| !x.is_null()).unwrap_or(false);
            let id = it
                .get("fid")
                .filter(|x| !x.is_null())
                .or_else(|| it.get("cid"))
                .and_then(|x| {
                    if x.is_string() { x.as_str().map(|s| s.to_string()) } else { x.as_i64().map(|n| n.to_string()) }
                })
                .unwrap_or_default();
            json!({
                "id": id,
                "name": it.get("n").cloned().unwrap_or(json!("")),
                "is_dir": is_dir,
                "size": it
                    .get("s")
                    .map(|x| {
                        if let Some(n) = x.as_i64() {
                            n
                        } else if let Some(s) = x.as_str() {
                            s.parse::<i64>().unwrap_or(0)
                        } else {
                            0
                        }
                    })
                    .unwrap_or(0),
                "parent_id": it.get("pid").cloned().unwrap_or(Value::Null),
                "pickcode": it.get("pc").cloned().unwrap_or(Value::Null),
                "sha1": it.get("sha").cloned().unwrap_or(Value::Null),
                "mtime": it.get("t").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    Ok((count, items))
}

// ===================== 扫码登录(多客户端) =====================
//
// 115 的扫码登录是 `/{api}/1.0/{client}/1.0/{tail}` 三段式, 中间那段就是"客户端"。
// 下面这些标识全部逐个实测过: token 能签发 uid/sign, 且 POST login/qrcode/ 能换出 cookie。
// 小程序对应 `wechatmini`, 115 浏览器对应 `browser`, PC 客户端对应 `pc`。
// 实测 UA 不参与服务端校验(同一 UA 打所有段都返回 200), 这里按客户端给近似 UA。

pub const QR_KINDS: &[&str] = &[
    "web",        // 115 网页版
    "browser",    // 115 浏览器
    "pc",         // PC 客户端(通用)
    "android",    // Android App
    "qandroid",   // Android HD / 平板
    "ios",        // iPhone
    "ipad",       // iPad
    "harmony",    // 鸿蒙
    "windows",    // Windows 桌面端
    "mac",        // macOS 桌面端
    "linux",      // Linux 桌面端
    "tv",         // 电视端
    "wechatmini", // 微信小程序
    "alipaymini", // 支付宝小程序
    "douyinmini", // 抖音小程序
];

/// 支持的全部扫码客户端标识
pub fn qr_clients() -> &'static [&'static str] {
    QR_KINDS
}

fn qr_kind(kind: &str) -> Result<&'static str, String> {
    let k = kind.trim().to_ascii_lowercase();
    QR_KINDS
        .iter()
        .copied()
        .find(|x| *x == k)
        .ok_or_else(|| format!("不支持的扫码客户端 `{kind}`; 可选: {}", QR_KINDS.join(", ")))
}

/// 按客户端给 UA(服务端不校验, 只求指纹一致)
fn qr_ua(kind: &str) -> &'static str {
    match kind {
        "android" | "qandroid" => {
            "Mozilla/5.0 115disk/36.2.28 115Browser/36.2.28 115wangpan_android/36.2.28"
        }
        "ios" | "ipad" => {
            "Mozilla/5.0 115disk/36.2.28 115Browser/36.2.28 115wangpan_ios/36.2.28"
        }
        "harmony" => {
            "Mozilla/5.0 115disk/36.2.28 115Browser/36.2.28 115wangpan_harmony/36.2.28"
        }
        "tv" => "Mozilla/5.0 115disk/36.2.28 115Browser/36.2.28 115wangpan_tv/36.2.28",
        "windows" | "mac" | "linux" => "Mozilla/5.0 115disk/36.2.28 115Browser/27.0.2.8",
        "wechatmini" => {
            "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) \
             AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148 \
             MicroMessenger/8.0.49 NetType/WIFI Language/zh_CN miniProgram"
        }
        "alipaymini" => {
            "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) \
             AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148 \
             AlipayDefined(nt:WIFI,ws:375|667|2.0) AliApp(AP/10.5.60.6000) \
             AlipayClient/10.5.60.6000 Language/zh-Hans useStatusBar/true miniProgram"
        }
        "douyinmini" => {
            "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) \
             AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148 \
             BytedanceWebview/d8a21c6 ToutiaoMicroApp/3.11.0 JsSdk/2.0 \
             NetType/WIFI Channel/App Store"
        }
        _ => {
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
             (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
        }
    }
}

fn qr_url(kind: &str, tail: &str) -> String {
    format!("https://qrcodeapi.115.com/api/1.0/{kind}/1.0/{tail}")
}

/// 1) 申请二维码(默认 web 客户端)
pub async fn qr_start(st: &Client) -> Result<Value, String> {
    qr_start_with(st, "web").await
}

/// 1) 申请二维码: 返回 client / uid / sign / 二维码 PNG(base64) / 扫码跳转链接
pub async fn qr_start_with(st: &Client, client: &str) -> Result<Value, String> {
    let kind = qr_kind(client)?;
    let (uid, sign, qrcode_url) = fetch_qr_token(st, kind).await?;
    let ua = qr_ua(kind);
    // 2) 取二维码图片
    let png = st
        .http
        .get(qr_url(kind, "qrcode"))
        .header("User-Agent", ua)
        .header("Referer", "https://115.com/")
        .query(&[("uid", uid.as_str())])
        .send()
        .await
        .map_err(|e| format!("取二维码失败: {e}"))?
        .bytes()
        .await
        .map_err(|e| format!("读二维码失败: {e}"))?;
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
    Ok(json!({
        "client": kind,
        "uid": uid,
        "sign": sign,
        "qrcode_url": qrcode_url,
        "image_base64": b64,
        "image_mime": "image/png",
        "image_bytes": png.len(),
        "hint": "用 115 App / 115 小程序扫码后调用 /qrlogin/poll 轮询",
    }))
}

async fn fetch_qr_token(st: &Client, kind: &str) -> Result<(String, String, String), String> {
    let r = st
        .http
        .get(qr_url(kind, "token"))
        .header("User-Agent", qr_ua(kind))
        .header("Referer", "https://115.com/")
        .send()
        .await
        .map_err(|e| format!("申请二维码失败: {e}"))?;
    let body = r.text().await.unwrap_or_default();
    let v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("返回非 JSON({e}): {}", &body[..body.len().min(140)]))?;
    let d = v.get("data").cloned().unwrap_or_else(|| json!({}));
    let uid = d.get("uid").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let sign = d.get("sign").and_then(|x| x.as_str()).unwrap_or("").to_string();
    // ipad / tv / windows / mac / linux 的 token 响应没有 qrcode 字段, 二维码图仍可正常取
    let qurl = d.get("qrcode").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if uid.is_empty() {
        return Err(format!("未取到 uid: {}", &body[..body.len().min(140)]));
    }
    Ok((uid, sign, qurl))
}

/// 3) 轮询扫码状态(默认 web 客户端)
pub async fn qr_poll(st: &Client, uid: &str, sign: &str) -> Result<Value, String> {
    qr_poll_with(st, uid, sign, "web").await
}

/// 3) 轮询扫码状态。确认后自动换取 cookie 并写回配置。
pub async fn qr_poll_with(
    st: &Client,
    uid: &str,
    sign: &str,
    client: &str,
) -> Result<Value, String> {
    if uid.trim().is_empty() {
        return Err("缺少 uid".into());
    }
    let kind = qr_kind(client)?;
    let ts = chrono::Utc::now().timestamp();
    let r = st
        .http
        .get(qr_url(kind, "status"))
        .header("User-Agent", qr_ua(kind))
        .header("Referer", "https://115.com/")
        .query(&[
            ("uid", uid),
            ("time", &ts.to_string()),
            ("sign", sign),
        ])
        .send()
        .await
        .map_err(|e| format!("轮询失败: {e}"))?;
    let body = r.text().await.unwrap_or_default();
    let v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("返回非 JSON({e}): {}", &body[..body.len().min(140)]))?;
    let state = v.get("state").and_then(|x| x.as_bool());
    let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(0);
    let msg = v.get("message").and_then(|x| x.as_str()).unwrap_or("");

    // 未确认: state=false 且 code 90038(请扫描) / 其他等待码
    let confirmed = state == Some(true) || (state.is_none() && code == 0 && v.get("data").is_some());
    if !confirmed {
        let phase = if code == 90038 { "waiting_scan" } else { "pending" };
        return Ok(json!({"client": kind, "phase": phase, "code": code, "message": msg,
            "confirmed": false, "raw": v}));
    }

    // 4) 已确认 -> 用 uid 换真正的登录 cookie
    let mut cookie = fetch_login_cookie(st, kind, uid).await;
    if cookie.is_err() {
        // 个别客户端确认后账号 uid 在 data.uid 里, 换个 account 再试一次
        if let Some(alt) = v.pointer("/data/uid").and_then(|x| x.as_str()) {
            if !alt.is_empty() && alt != uid {
                cookie = fetch_login_cookie(st, kind, alt).await;
            }
        }
    }
    let cookie_err = cookie.as_ref().err().cloned();
    let cookie = cookie.unwrap_or_default();
    let cookie_keys: Vec<String> = cookie
        .split(';')
        .filter_map(|p| p.split('=').next())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let saved = if cookie.is_empty() {
        false
    } else {
        save_cookie_to_config(st, &cookie)
    };
    Ok(json!({
        "client": kind,
        "phase": "confirmed",
        "confirmed": true,
        "code": code,
        "cookie_len": cookie.len(),
        "cookie_saved": saved,
        "cookie_keys": cookie_keys,
        "message": if saved {
            "登录成功, cookie 已写入配置".to_string()
        } else {
            cookie_err.unwrap_or_else(|| "已确认, 但换取 cookie 失败或未保存".into())
        },
        "raw": v,
    }))
}

/// 扫码确认后用 uid 换真正的登录 cookie。
///
/// 走 `POST passportapi.115.com/app/1.0/{kind}/1.0/login/qrcode/`, 表单
/// `account=<uid>&app=<kind>`; 登录凭据(UID/CID/SEID/KID)只在这个响应的
/// Set-Cookie 里下发。
///
/// 不要用 `GET .../check/sso`: 它只是"检测当前会话是否有效", 不带 cookie 打过去
/// 只会拿到网关的 `acw_tc`, 把那个当登录 cookie 保存下来是错的。
async fn fetch_login_cookie(st: &Client, kind: &str, uid: &str) -> Result<String, String> {
    let r = st
        .http
        .post(format!(
            "https://passportapi.115.com/app/1.0/{kind}/1.0/login/qrcode/"
        ))
        .header("User-Agent", qr_ua(kind))
        .header("Referer", "https://115.com/")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(format!("account={uid}&app={kind}"))
        .send()
        .await
        .map_err(|e| format!("扫码换 cookie 请求失败: {e}"))?;

    // 响应里混着网关 cookie(acw_tc / USERSESSIONID), 只挑登录凭据
    const LOGIN_KEYS: &[&str] = &["UID", "CID", "SEID", "KID"];
    let mut parts: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (k, v) in r.headers().iter() {
        if !k.as_str().eq_ignore_ascii_case("set-cookie") {
            continue;
        }
        let Ok(s) = v.to_str() else { continue };
        let kv = s.split(';').next().unwrap_or("").trim();
        let Some((name, _)) = kv.split_once('=') else {
            continue;
        };
        let name = name.trim();
        seen.push(name.to_string());
        if LOGIN_KEYS.iter().any(|x| x.eq_ignore_ascii_case(name)) {
            parts.push(kv.to_string());
        }
    }
    let has = |want: &str| {
        parts.iter().any(|p| {
            p.split_once('=')
                .map(|(n, _)| n.eq_ignore_ascii_case(want))
                .unwrap_or(false)
        })
    };
    if !(has("UID") && has("CID") && has("SEID")) {
        let body = r.text().await.unwrap_or_default();
        return Err(format!(
            "未换到登录 cookie(收到: [{}]); 响应: {}",
            seen.join(", "),
            &body[..body.len().min(160)]
        ));
    }
    Ok(parts.join("; "))
}

#[cfg(test)]
mod qr_tests {
    use super::*;

    /// 手动验证换 cookie 的判据: 假 uid 必须换不到登录凭据, 且网关 cookie 被过滤。
    /// cargo test --offline -- --ignored qr_login
    #[tokio::test]
    #[ignore]
    async fn qr_login_rejects_bogus_uid() {
        let st = Client::new("");
        let err = fetch_login_cookie(&st, "web", "deadbeef").await.unwrap_err();
        println!("{err}");
        assert!(err.contains("未换到登录 cookie"), "{err}");
        // 网关 cookie 不该出现在错误信息里的"登录凭据"部分
        assert!(!err.contains("UID=deadbeef"), "{err}");
    }
}

/// 把新 cookie 写回 settings_115[0].cookies
fn save_cookie_to_config(st: &Client, cookie: &str) -> bool {
    let mut seq = st
        .cfg
        .get("settings_115")
        .and_then(|v| v.as_sequence().cloned())
        .unwrap_or_default();
    if seq.is_empty() {
        let mut m = serde_yaml::Mapping::new();
        m.insert(serde_yaml::Value::String("name".into()), serde_yaml::Value::String("115".into()));
        m.insert(serde_yaml::Value::String("id".into()),
                 serde_yaml::Value::String(format!("qr{}", chrono::Utc::now().timestamp())));
        m.insert(serde_yaml::Value::String("status".into()), serde_yaml::Value::Bool(true));
        seq.push(serde_yaml::Value::Mapping(m));
    }
    let first = &mut seq[0];
    if let serde_yaml::Value::Mapping(m) = first {
        m.insert(serde_yaml::Value::String("cookies".into()),
                 serde_yaml::Value::String(cookie.to_string()));
        m.insert(serde_yaml::Value::String("status".into()), serde_yaml::Value::Bool(true));
    }
    let ok = st
        .cfg
        .update(|cfg| {
            if let serde_yaml::Value::Mapping(m) = cfg {
                m.insert(serde_yaml::Value::String("settings_115".into()),
                         serde_yaml::Value::Sequence(seq.clone()));
            }
        })
        .is_ok();
    ok
}

// ===================== 云下载(clouddownload) / 离线任务 =====================
//
// 老的 `115.com/web/lixian/?ct=lixian` 只够提交任务和粗列; 115 现在的云下载后台在
// `clouddownload.115.com/?ac=...`, 任务列表带分页与状态筛选, 还有计数、暂停/恢复/重试、
// 清空、配额、默认下载目录。下面这组对应后者; 老的 offline_add/offline_tasks/offline_delete
// 保留不动, 两套都能用。

async fn clouddownload_request(
    st: &Client,
    action: &str,
    method: &str,
    payload: &[(String, String)],
) -> Result<Value, String> {
    let ck = cookie(st)?;
    let mut q: Vec<(String, String)> = Vec::with_capacity(payload.len() + 1);
    q.push(("ac".to_string(), action.to_string()));
    q.extend(payload.iter().cloned());

    let url = "https://clouddownload.115.com/";
    let rb = if method.eq_ignore_ascii_case("POST") {
        st.http.post(url).form(&q)
    } else {
        st.http.get(url).query(&q)
    };
    let r = rb
        .header("Cookie", &ck)
        .header("User-Agent", UA)
        .header("Referer", "https://115.com/")
        .header("Accept", "application/json, text/plain, */*")
        .send()
        .await
        .map_err(|e| format!("云下载 {action} 请求失败: {e}"))?;
    let status = r.status();
    let body = r.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "云下载 {action} HTTP {status}: {}",
            &body[..body.len().min(160)]
        ));
    }
    let v: Value = serde_json::from_str(&body).map_err(|e| {
        format!(
            "云下载 {action} 非 JSON({e}): {}",
            &body[..body.len().min(160)]
        )
    })?;
    let ok = match v.get("state") {
        Some(Value::Bool(b)) => *b,
        Some(other) => other.as_i64().map(|n| n != 0).unwrap_or(true),
        None => v
            .get("errno")
            .and_then(|x| x.as_i64())
            .map(|n| n == 0)
            .unwrap_or(true),
    };
    if !ok {
        return Err(format!("云下载 {action} 失败: {}", err_msg(&v)));
    }
    Ok(v)
}

/// 云下载配额(简略 + 套餐明细): `?ac=get_quota_info` / `?ac=get_quota_package_array`
pub async fn offline_quota(st: &Client) -> Result<Value, String> {
    let quota = clouddownload_request(st, "get_quota_info", "GET", &[]).await?;
    let packages = clouddownload_request(st, "get_quota_package_array", "GET", &[])
        .await
        .unwrap_or(Value::Null);
    Ok(json!({"quota": quota, "packages": packages}))
}

/// 云下载任务列表: `GET ?ac=task_lists&page=&page_size=&stat=`
///
/// `stat`: <=0 全部, 1-9 已失败, 10-11 已完成, 12 进行中, >=13 同 10。
pub async fn offline_list(
    st: &Client,
    page: u32,
    page_size: u32,
    stat: i32,
) -> Result<Value, String> {
    clouddownload_request(
        st,
        "task_lists",
        "GET",
        &[
            ("page".to_string(), page.max(1).to_string()),
            ("page_size".to_string(), page_size.max(1).to_string()),
            ("stat".to_string(), stat.to_string()),
        ],
    )
    .await
}

/// 各类任务计数: `GET ?ac=task_count`
pub async fn offline_count(st: &Client) -> Result<Value, String> {
    clouddownload_request(st, "task_count", "GET", &[]).await
}

/// 添加云下载任务(磁力/ed2k/http): `POST ?ac=add_task_url`
pub async fn offline_task_add(
    st: &Client,
    url: &str,
    wp_path_id: &str,
    savepath: &str,
) -> Result<Value, String> {
    let u = url.trim();
    if u.is_empty() {
        return Err("缺少 url".into());
    }
    let mut p: Vec<(String, String)> = vec![("url".to_string(), u.to_string())];
    if !wp_path_id.trim().is_empty() {
        p.push(("wp_path_id".to_string(), wp_path_id.trim().to_string()));
    }
    if !savepath.trim().is_empty() {
        p.push(("savepath".to_string(), savepath.trim().to_string()));
    }
    clouddownload_request(st, "add_task_url", "POST", &p).await
}

/// 删除云下载任务: `POST ?ac=task_del`, 字段是 `hash[0..n]`
pub async fn offline_task_del(
    st: &Client,
    hashes: &[&str],
    del_source_file: bool,
) -> Result<Value, String> {
    let hs: Vec<&str> = hashes
        .iter()
        .map(|h| h.trim())
        .filter(|h| !h.is_empty())
        .collect();
    if hs.is_empty() {
        return Err("缺少 info_hash".into());
    }
    let mut p: Vec<(String, String)> = hs
        .iter()
        .enumerate()
        .map(|(i, h)| (format!("hash[{i}]"), h.to_string()))
        .collect();
    p.push((
        "flag".to_string(),
        if del_source_file { "1" } else { "0" }.to_string(),
    ));
    clouddownload_request(st, "task_del", "POST", &p).await
}

/// 清空云下载任务: `POST ?ac=task_clear`
///
/// `flag`: 0 已完成, 1 全部, 2 已失败, 3 进行中, 4 已完成+删源文件, 5 全部+删源文件。
pub async fn offline_clear(st: &Client, flag: u8) -> Result<Value, String> {
    if flag > 5 {
        return Err("flag 只能是 0-5".into());
    }
    clouddownload_request(
        st,
        "task_clear",
        "POST",
        &[("flag".to_string(), flag.to_string())],
    )
    .await
}

async fn offline_task_action(st: &Client, action: &str, info_hash: &str) -> Result<Value, String> {
    let h = info_hash.trim();
    if h.is_empty() {
        return Err("缺少 info_hash".into());
    }
    clouddownload_request(
        st,
        action,
        "POST",
        &[("info_hash".to_string(), h.to_string())],
    )
    .await
}

/// 暂停任务: `POST ?ac=pause_task`
pub async fn offline_pause(st: &Client, info_hash: &str) -> Result<Value, String> {
    offline_task_action(st, "pause_task", info_hash).await
}

/// 恢复任务: `POST ?ac=resume_task`
pub async fn offline_resume(st: &Client, info_hash: &str) -> Result<Value, String> {
    offline_task_action(st, "resume_task", info_hash).await
}

/// 重试任务: `POST ?ac=restart`
pub async fn offline_restart(st: &Client, info_hash: &str) -> Result<Value, String> {
    offline_task_action(st, "restart", info_hash).await
}

/// 云下载默认保存目录(可能有多个): `GET webapi.115.com/offine/downpath?limit=`
pub async fn offline_downpath(st: &Client, limit: u32) -> Result<Value, String> {
    webapi_get(
        st,
        "https://webapi.115.com/offine/downpath",
        &[("limit", limit.max(1).to_string())],
    )
    .await
}

/// 设置云下载默认保存目录: `POST webapi.115.com/offine/downpath`
pub async fn offline_downpath_set(st: &Client, file_id: &str) -> Result<Value, String> {
    let ck = cookie(st)?;
    let f = file_id.trim();
    if f.is_empty() {
        return Err("缺少 file_id".into());
    }
    let r = st
        .http
        .post("https://webapi.115.com/offine/downpath")
        .header("Cookie", &ck)
        .header("User-Agent", UA)
        .header("Referer", "https://115.com/")
        .form(&[("file_id", f)])
        .send()
        .await
        .map_err(|e| format!("设置下载目录请求失败: {e}"))?;
    let body = r.text().await.unwrap_or_default();
    let v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("非 JSON({e}): {}", &body[..body.len().min(160)]))?;
    if v.get("state").and_then(|x| x.as_bool()) == Some(false) {
        return Err(format!("设置下载目录失败: {}", err_msg(&v)));
    }
    Ok(v)
}

/// 云下载相关目录 id: `GET clouddownload.115.com/?ac=get_id&torrent=1`
///
/// 返回的 `cid` 是种子文件保存目录, `dest_cid` 是云下载目标目录; 目录不存在会自动创建。
pub async fn offline_cloud_id(st: &Client) -> Result<Value, String> {
    clouddownload_request(
        st,
        "get_id",
        "GET",
        &[("torrent".to_string(), "1".to_string())],
    )
    .await
}

// ===================== 上传初始化 / 秒传(sig + token + AES + LZ4) =====================
//
// 移植自 p115cipher: 所谓 ECDH 实际是**固定 key/iv 的 AES-128-CBC**,
// token 是 crc32 校验的定长结构; 响应要 AES 解密后再按 LZ4 块解压。

const AES_KEY: [u8; 16] = [
    0xfb, 0x1a, 0x19, 0xd6, 0x52, 0xf5, 0xaa, 0xf7, 0xbc, 0x65, 0x1d, 0x0f, 0x69, 0xbf, 0x42, 0x2f,
];
const AES_IV: [u8; 16] = [
    0x69, 0xbf, 0x42, 0x2f, 0x49, 0x96, 0x05, 0x50, 0xa0, 0xad, 0x44, 0xec, 0x34, 0x46, 0xcb, 0x4c,
];
const AES_PUBKEY: [u8; 30] = [
    0x1d, 0x03, 0x0e, 0x80, 0xa1, 0x78, 0xdc, 0xee, 0xce, 0xcd, 0xa3, 0x77, 0xde, 0x12, 0x8d,
    0x8e, 0xd9, 0xdd, 0xcf, 0x55, 0xae, 0x61, 0xed, 0x46, 0xea, 0x12, 0x1a, 0x1c, 0xfc, 0x81,
];
const CRC_SALT: &[u8] = b"^j>WD3Kr?J2gLFjD4W2y@";
const MD5_SALT: &[u8] = b"Qclm8MGWUv59TnrR0XPg";
const APP_VERSION: &str = "36.2.28";

fn hex_lower(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn sha1_hex(data: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    let mut h = Sha1::new();
    h.update(data);
    hex_lower(&h.finalize())
}

fn sha1_hex_upper(data: &[u8]) -> String {
    sha1_hex(data).to_uppercase()
}

fn md5_hex(data: &[u8]) -> String {
    let d = md5::compute(data);
    format!("{:x}", d)
}

/// 构造 k_ec 参数
fn make_k_ec(t: i64) -> String {
    use base64::Engine;
    let mut tok: Vec<u8> = Vec::with_capacity(48);
    tok.extend_from_slice(&AES_PUBKEY[..15]);
    tok.extend_from_slice(&[0x00, b's', 0x00, 0x00, 0x00]);
    tok.extend_from_slice(&(t as u32).to_le_bytes());
    tok.extend_from_slice(&AES_PUBKEY[15..]);
    tok.extend_from_slice(&[0x00, 0x01, 0x00, 0x00, 0x00]);
    let mut crc_in = CRC_SALT.to_vec();
    crc_in.extend_from_slice(&tok);
    let crc = crc32fast::hash(&crc_in);
    tok.extend_from_slice(&crc.to_le_bytes());
    base64::engine::general_purpose::STANDARD.encode(&tok)
}

/// AES-128-CBC 加密(带 PKCS7)
fn aes_encrypt(plain: &[u8]) -> Vec<u8> {
    use aes::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
    type Enc = cbc::Encryptor<aes::Aes128>;
    // 注意: encrypt_padded_mut 会自己按 PKCS7 补位, 这里只预留空间, 不能手动补
    let mut buf = plain.to_vec();
    buf.resize(plain.len() + 16, 0);
    match Enc::new(&AES_KEY.into(), &AES_IV.into()).encrypt_padded_mut::<Pkcs7>(&mut buf, plain.len()) {
        Ok(ct) => ct.to_vec(),
        Err(_) => Vec::new(),
    }
}

/// AES-128-CBC 解密。
///
/// 不用 `decrypt_padded_mut::<Pkcs7>`, 因为它对填充校验很严, 而 115 的响应
/// 尾部可能带非标准填充(参照样本: 140 字节里只有前 128 参与解密)。
/// 这里用 NoPadding 解密, 再手工判断并去掉合法的 PKCS7 尾巴。
fn aes_decrypt(cipher: &[u8]) -> Vec<u8> {
    use aes::cipher::{block_padding::NoPadding, BlockDecryptMut, KeyIvInit};
    type Dec = cbc::Decryptor<aes::Aes128>;
    let n = cipher.len() & !15;
    if n == 0 {
        return Vec::new();
    }
    let mut buf = cipher[..n].to_vec();
    let plain = match Dec::new(&AES_KEY.into(), &AES_IV.into())
        .decrypt_padded_mut::<NoPadding>(&mut buf)
    {
        Ok(p) => p.to_vec(),
        Err(_) => return Vec::new(),
    };
    // 手工去 PKCS7: 末字节在 1..=16 且尾部连续相同才去掉
    let len = plain.len();
    if len > 0 {
        let pad = plain[len - 1] as usize;
        if (1..=16).contains(&pad) && pad <= len {
            if plain[len - pad..].iter().all(|b| *b as usize == pad) {
                return plain[..len - pad].to_vec();
            }
        }
    }
    plain
}

/// 115 的 LZ4 块格式: 2 字节小端长度 + 该长度的一块, 每块解压上限 0x2000
fn lz4_decompress_blocks(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 2 < src.len() {
        let len = src[i] as usize | ((src[i + 1] as usize) << 8);
        if len == 0 {
            break;
        }
        let start = i + 2;
        let end = (start + len).min(src.len());
        if end <= start {
            break;
        }
        match lz4_flex::block::decompress(&src[start..end], 0x2000) {
            Ok(mut d) => out.append(&mut d),
            Err(_) => break,
        }
        i = start + len;
    }
    out
}

/// Python 版 urlencode(sorted(items)) 的等价实现
fn urlencode_sorted(pairs: &[(String, String)]) -> String {
    fn quote_plus(s: &str) -> String {
        let mut out = String::new();
        for b in s.as_bytes() {
            match *b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    out.push(*b as char)
                }
                b' ' => out.push('+'),
                _ => out.push_str(&format!("%{:02X}", b)),
            }
        }
        out
    }
    let mut v: Vec<&(String, String)> = pairs.iter().collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v.iter()
        .map(|(k, val)| format!("{}={}", quote_plus(k), quote_plus(val)))
        .collect::<Vec<_>>()
        .join("&")
}

/// 取 upload_key(userkey)
pub async fn upload_key(st: &Client) -> Result<(String, String), String> {
    let ck = cookie(st)?;
    // userid 在 cookie 的 UID 字段
    // 注意: cookie 里的 UID 形如 "22099546_H3_1795246867",
    // 而签名的 userid 必须是**纯数字前缀**(p115client 里会 int(userid))
    let raw_uid = ck
        .split(';')
        .filter_map(|p| {
            let p = p.trim();
            p.strip_prefix("UID=").map(|s| s.to_string())
        })
        .next()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "cookie 里没有 UID".to_string())?;
    let userid: String = raw_uid
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if userid.is_empty() {
        return Err(format!("UID 里取不到数字前缀: {raw_uid}"));
    }
    let r = st
        .http
        .get("https://proapi.115.com/android/2.0/user/upload_key")
        .header("Cookie", &ck)
        .header("User-Agent", UA)
        .send()
        .await
        .map_err(|e| format!("upload_key 请求失败: {e}"))?;
    let body = r.text().await.unwrap_or_default();
    let v: Value = serde_json::from_str(&body)
        .map_err(|e| format!("upload_key 非 JSON({e}): {}", &body[..body.len().min(120)]))?;
    let uk = v
        .get("data")
        .and_then(|d| d.get("userkey"))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    if uk.is_empty() {
        return Err(format!("未取到 userkey: {}", &body[..body.len().min(140)]));
    }
    Ok((userid, uk))
}

/// 上传初始化(可能秒传)。返回解密后的 115 原始响应。
pub async fn upload_init(
    st: &Client,
    sha1: &str,
    filename: &str,
    filesize: i64,
    target_cid: &str,
) -> Result<Value, String> {
    let ck = cookie(st)?;
    let sha1 = sha1.trim().to_ascii_lowercase();
    if sha1.len() != 40 {
        return Err("sha1 必须是 40 位十六进制".into());
    }
    let (userid, userkey) = upload_key(st).await?;
    let target = format!("U_1_{}", if target_cid.trim().is_empty() { "0" } else { target_cid });
    let t = chrono::Utc::now().timestamp();

    // sig = SHA1(userkey + hex(SHA1(userid+fileid+target+"0")) + "000000") 大写
    let inner = sha1_hex(format!("{userid}{sha1}{target}0").as_bytes());
    let mut sig_in = userkey.clone().into_bytes();
    sig_in.extend_from_slice(inner.as_bytes());
    sig_in.extend_from_slice(b"000000");
    let sig = sha1_hex_upper(&sig_in);

    // token = MD5(MD5_SALT + f"{fileid}{filesize}{sign_key}{sign_val}{userid}{t}"
    //              + hex(MD5(str(int(userid)))) + appversion)
    let mut tok_in = MD5_SALT.to_vec();
    tok_in.extend_from_slice(format!("{sha1}{filesize}{}{}{userid}{t}", "", "").as_bytes());
    tok_in.extend_from_slice(md5_hex(userid.as_bytes()).as_bytes());
    tok_in.extend_from_slice(APP_VERSION.as_bytes());
    let token = md5_hex(&tok_in);

    let pairs: Vec<(String, String)> = vec![
        ("appid".into(), "0".into()),
        ("target".into(), target.clone()),
        ("sign_key".into(), String::new()),
        ("sign_val".into(), String::new()),
        ("topupload".into(), "true".into()),
        ("appversion".into(), APP_VERSION.into()),
        ("fileid".into(), sha1.clone()),
        ("filename".into(), filename.to_string()),
        ("filesize".into(), filesize.to_string()),
        ("userid".into(), userid.clone()),
        ("userkey".into(), userkey.clone()),
        ("t".into(), t.to_string()),
        ("sig".into(), sig.clone()),
        ("token".into(), token.clone()),
    ];
    let enc_src = urlencode_sorted(&pairs);
    let data = aes_encrypt(enc_src.as_bytes());
    let k_ec = make_k_ec(t);

    let r = st
        .http
        .post("https://uplb.115.com/4.0/initupload.php")
        .header("Cookie", &ck)
        .header(
            "User-Agent",
            format!("Mozilla/5.0 115disk/{APP_VERSION} 115Browser/{APP_VERSION} 115wangpan_android/{APP_VERSION}"),
        )
        .header("Content-Type", "application/x-www-form-urlencoded")
        .query(&[("k_ec", k_ec.as_str())])
        // 115 期望 body 就是原始密文字节(不是 data= 形式的 urlencode)
        .body(data.clone())
        .send()
        .await
        .map_err(|e| format!("initupload 请求失败: {e}"))?;
    let status = r.status().as_u16();
    let hdr_ct = r
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let hdr_ce = r
        .headers()
        .get("content-encoding")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let raw = r.bytes().await.map_err(|e| format!("读响应失败: {e}"))?;
    if raw.is_empty() {
        return Err(format!("initupload 空响应(HTTP {status})"));
    }
    let raw_len = raw.len();
    let raw_head: String = raw[..raw_len.min(24)]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ");
    // 先试"明文 JSON"(出错时 115 可能直回 JSON)
    if let Ok(v0) = serde_json::from_slice::<Value>(&raw) {
        return Ok(json!({"http_status": status, "plain_json": true,
            "raw_len": raw_len, "raw_head": raw_head, "response": v0}));
    }
    // 诊断: 把各种可能的解码都试一遍, 找出能出 JSON 的那条
    let mut attempts: Vec<(&str, Vec<u8>)> = Vec::new();
    attempts.push(("raw", raw.to_vec()));
    attempts.push(("aes", aes_decrypt(&raw)));
    if raw.len() > 4 {
        attempts.push(("aes_skip4", aes_decrypt(&raw[4..])));
    }
    let mut found: Option<(&str, Value)> = None;
    for (name, bytes) in attempts.iter() {
        if bytes.is_empty() {
            continue;
        }
        // 直接 JSON?
        if let Ok(v) = serde_json::from_slice::<Value>(bytes) {
            found = Some((*name, v));
            break;
        }
        // LZ4 块?
        let lz = lz4_decompress_blocks(bytes);
        if !lz.is_empty() {
            if let Ok(v) = serde_json::from_slice::<Value>(&lz) {
                found = Some((*name, v));
                break;
            }
        }
    }
    if let Some((how, v)) = found {
        return Ok(json!({"http_status": status, "decoded_by": how,
            "raw_len": raw_len, "raw_head": raw_head, "response": v}));
    }
    let decrypted = aes_decrypt(&raw);
    let dec_len = decrypted.len();
    let plain = if decrypted.is_empty() { raw.to_vec() } else { decrypted };
    let json_bytes = lz4_decompress_blocks(&plain);
    let json_bytes = if json_bytes.is_empty() { plain } else { json_bytes };
    let text = String::from_utf8_lossy(&json_bytes).to_string();
    match serde_json::from_str::<Value>(&text) {
        Ok(v) => Ok(json!({
            "http_status": status,
            "userid": userid,
            "target": target,
            "sig_prefix": &sig[..8],
            "response": v,
            "response_bytes": json_bytes.len(),
        })),
        Err(_) => Err(format!(
            "解密后仍不是 JSON | http={status} ct={hdr_ct} ce={hdr_ce} raw_len={raw_len} dec_len={dec_len} | head={raw_head} | 前60: {}",
            String::from_utf8_lossy(&json_bytes[..json_bytes.len().min(60)])
        )),
    }
}


// ===================== 真实上传(3.0 凭证 + OSS POST + 115 回调登记) =====================

/// 上传一个内存里的文件到 115(新文件走普通上传; 已存在的 hash 会秒传失败)
///
/// 关键: 115 返回的 `callback` **本身就是 base64 字符串**, 必须原样透传给 OSS,
/// 再编码一次会被 OSS 拒(`callback configuration is not json format`)。
pub async fn upload_file(
    st: &Client,
    filename: &str,
    data: Vec<u8>,
    target_cid: &str,
) -> Result<Value, String> {
    let ck = cookie(st)?;
    let userid = ck
        .split(';')
        .filter_map(|p| p.trim().strip_prefix("UID=").map(|s| s.to_string()))
        .next()
        .and_then(|s| {
            let n: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
            if n.is_empty() { None } else { Some(n) }
        })
        .ok_or_else(|| "cookie 里没有可用的 UID".to_string())?;

    use sha1::{Digest, Sha1};
    let mut h = Sha1::new();
    h.update(&data);
    let sha1_hex = hex_lower(&h.finalize());
    let size = data.len();
    let target = format!("U_1_{}", if target_cid.trim().is_empty() { "0" } else { target_cid });

    // 1) 取 OSS 凭证
    let part = reqwest::multipart::Part::text(userid.clone());
    let form = reqwest::multipart::Form::new()
        .part("userid", part)
        .text("filename", filename.to_string())
        .text("sha1", sha1_hex.clone())
        .text("size", size.to_string())
        .text("target", target.clone());
    let r = st
        .http
        .post("https://uplb.115.com/3.0/sampleinitupload.php")
        .header("Cookie", &ck)
        .header("User-Agent", format!("Mozilla/5.0 115disk/{APP_VERSION}"))
        .header("Referer", "https://115.com/")
        .multipart(form)
        .send()
        .await
        .map_err(|e| format!("取上传凭证失败: {e}"))?;
    let init_body = r.text().await.unwrap_or_default();
    let init: Value = serde_json::from_str(&init_body)
        .map_err(|e| format!("凭证非 JSON({e}): {}", &init_body[..init_body.len().min(140)]))?;
    let g = |k: &str| -> String {
        init.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string()
    };
    let (object, accessid, host, policy, signature, callback) = (
        g("object"), g("accessid"), g("host"), g("policy"), g("signature"), g("callback"),
    );
    if object.is_empty() || accessid.is_empty() || host.is_empty() {
        return Err(format!(
            "凭证不完整(status={}): {}",
            init.get("status").and_then(|v| v.as_i64()).unwrap_or(-1),
            &init_body[..init_body.len().min(200)]
        ));
    }
    let host = if host.starts_with("http") { host } else { format!("https://{host}") };

    // 2) POST 到 OSS, callback 原样透传
    let mut form = reqwest::multipart::Form::new()
        .text("key", object.clone())
        .text("policy", policy)
        .text("OSSAccessKeyId", accessid)
        .text("signature", signature)
        .text("success_action_status", "200");
    if !callback.is_empty() {
        form = form.text("callback", callback);
    }
    let file_part = reqwest::multipart::Part::bytes(data)
        .file_name(filename.to_string())
        .mime_str("application/octet-stream")
        .map_err(|e| format!("构造文件分片失败: {e}"))?;
    form = form.part("file", file_part);
    let r2 = st
        .http
        .post(&host)
        .multipart(form)
        .send()
        .await
        .map_err(|e| format!("OSS 上传失败: {e}"))?;
    let status = r2.status().as_u16();
    let body = r2.text().await.unwrap_or_default();
    let v: Value = serde_json::from_str(&body).unwrap_or_else(|_| json!({"raw": body.clone()}));
    let ok = v.get("state").and_then(|x| x.as_bool()).unwrap_or(false) || status == 200;
    Ok(json!({
        "ok": ok,
        "http_status": status,
        "sha1": sha1_hex,
        "size": size,
        "object": object,
        "filename": filename,
        "target": target,
        "file_id": v.get("data").and_then(|d| d.get("file_id")).cloned().unwrap_or(Value::Null),
        "pick_code": v.get("data").and_then(|d| d.get("pick_code")).cloned().unwrap_or(Value::Null),
        "response": v,
    }))
}

// ---------------------------------------------------------------------------
// 列文件 / 按路径找文件 / 取下载直链
// ---------------------------------------------------------------------------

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
