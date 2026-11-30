//! 逐个客户端跑一遍扫码登录: 申请二维码 + 假 uid 轮询(验证 status 端点)。
//!
//! cargo run --example qr_clients

use driver115::{driver, Client};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let st = Client::new("");
    println!("{:<11} {:<6} {:<40} {:<8} {:<6} {}", "client", "uid", "sign", "png", "url", "poll");
    for kind in driver::qr_clients() {
        match driver::qr_start_with(&st, kind).await {
            Ok(v) => {
                let uid = v["uid"].as_str().unwrap_or("");
                let sign = v["sign"].as_str().unwrap_or("");
                let png = v["image_bytes"].as_u64().unwrap_or(0);
                let has_url = !v["qrcode_url"].as_str().unwrap_or("").is_empty();
                let poll = match driver::qr_poll_with(&st, "deadbeef", "x", kind).await {
                    Ok(p) => format!(
                        "{} code={}",
                        p["phase"].as_str().unwrap_or("?"),
                        p["code"].as_i64().unwrap_or(-1)
                    ),
                    Err(e) => format!("ERR {e}"),
                };
                println!(
                    "{:<11} {} {:<40} {:<8} {:<6} {}",
                    kind,
                    if uid.is_empty() { "MISSING" } else { &uid[..8] },
                    &sign[..sign.len().min(40)],
                    png,
                    if has_url { "有" } else { "无" },
                    poll
                );
            }
            Err(e) => println!("{:<11} ERR {e}", kind),
        }
    }
    Ok(())
}
