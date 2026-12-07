//! 端到端验证: 拿链 -> 实取 4 KiB。
//!   dltest <config> <pickcode> [ua] [none|cookie]
use driver115::{driver, Client};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut a = std::env::args().skip(1);
    let config = a.next().unwrap();
    let pickcode = a.next().unwrap();
    let ua = a.next();
    let mode = a.next().unwrap_or_else(|| "none".into());

    let client = Client::from_yaml(&config)?;
    let (url, set_cookie) = driver::download_url_with_cookie(&client, &pickcode, ua.as_deref()).await?;
    let f = url.split("f=").nth(1).and_then(|s| s.split('&').next()).unwrap_or("?");
    println!("f={f}  set_cookie={:?}", set_cookie);

    let mut req = client.http.get(&url).header("Range", "bytes=0-4095");
    req = req.header("User-Agent", ua.as_deref().unwrap_or(""));
    if mode == "cookie" {
        // f=3 要的是完整登录 cookie(UID/CID/SEID/KID) + 响应里的 acw_tc
        let mut ck = driver::cookie(&client).unwrap_or_default();
        if let Some(sc) = &set_cookie {
            ck = format!("{ck}; {sc}");
        }
        req = req.header("Cookie", ck);
    }
    let resp = req.send().await?;
    let status = resp.status();
    let body = resp.bytes().await?;
    println!("  {} status={} bytes={} head={}", mode, status, body.len(),
        String::from_utf8_lossy(&body[..body.len().min(200)]).escape_debug());
    Ok(())
}
