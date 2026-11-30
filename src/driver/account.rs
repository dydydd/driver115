//! 账号: 用户信息、空间容量、VIP、配额。

use serde_json::{json, Value};

use crate::client::Client;
use super::{cookie, loose_i64, space_str, webapi_get, UA};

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
