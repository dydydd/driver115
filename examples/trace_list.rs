//! 归因: 把一次"列根目录"拆成 启动 / 会话 / proapi 探测 / webapi 请求 / 解析。
//!
//! `cargo run --release --example trace_list -- <config.yaml> [N]`

use std::time::Instant;

use driver115::{driver, Client};
use serde_json::Value;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36 115Browser/27.0.2.8";

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let config = args.next().expect("usage: trace_list <config.yaml> [N]");
    let n: usize = args.next().unwrap_or("3".into()).parse()?;

    let t0 = Instant::now();
    let client = Client::from_yaml(&config)?;
    let boot = ms(t0);
    let ck = driver::cookie(&client).map_err(|e| format!("cookie: {e}"))?;

    for i in 0..n {
        println!("--- iter {}/{} ---", i + 1, n);

        // phase 1: proapi (driver115 实际会先打这个)
        let t = Instant::now();
        let r1 = client
            .http
            .get("https://proapi.115.com/files")
            .header("Cookie", &ck)
            .header("User-Agent", UA)
            .header("Referer", "https://115.com/")
            .query(&[("aid", "1"), ("cid", "0"), ("limit", "1000")])
            .send()
            .await;
        let (status, proapi_ms) = match r1 {
            Ok(r) => (r.status().as_u16(), ms(t)),
            Err(_) => (0, ms(t)),
        };

        // phase 2: webapi
        let t = Instant::now();
        let resp = client
            .http
            .get("https://webapi.115.com/files")
            .header("Cookie", &ck)
            .header("User-Agent", UA)
            .header("Referer", "https://115.com/")
            .query(&[
                ("aid", "1"),
                ("cid", "0"),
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
            .await?;
        let net_ms = ms(t);

        let t = Instant::now();
        let body = resp.text().await?;
        let body_ms = ms(t);

        let t = Instant::now();
        let v: Value = serde_json::from_str(&body)?;
        let parse_ms = ms(t);
        let items = v.get("data").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);

        println!(
            "  proapi_404={status} {proapi_ms:>7.1}ms | webapi_net={net_ms:>7.1}ms | body={body_ms:>5.1}ms | parse={parse_ms:>5.2}ms | items={items}"
        );
        if i + 1 < n {
            tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
        }
    }

    println!("\n启动+读配置 {boot:.1}ms (一次性)");
    Ok(())
}
