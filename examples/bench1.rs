//! 单次请求对照: 完全复刻 p115client 的调用形状, 用来隔离"代码路径差异"与"语言差异"。
//!
//! `cargo run --release --example bench1 -- <config.yaml> list1 [N]`
//! `cargo run --release --example bench1 -- <config.yaml> dl1 <pickcode> [N]`
//!
//! - list1: 只打 webapi(不试 proapi), 与 p115client fs_files 一致
//! - dl1:   一次 sealed POST /files/download, 与 p115client download_url(app="web") 一致

use std::time::Instant;

use driver115::{cipher, driver, Client};
use serde_json::Value;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36 115Browser/27.0.2.8";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let config = args.next().expect("usage: bench1 <config.yaml> <mode> ...");
    let mode = args.next().expect("usage: bench1 <config.yaml> <mode> ...");
    let client = Client::from_yaml(&config)?;
    let ck = driver::cookie(&client).map_err(|e| format!("cookie: {e}"))?;

    match mode.as_str() {
        "list1" => {
            let n: usize = args.next().unwrap_or("1".into()).parse()?;
            let mut xs = Vec::new();
            let mut count = 0;
            for _ in 0..n {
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
                let body = resp.text().await?;
                let v: Value = serde_json::from_str(&body)?;
                count = v.get("data").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
                xs.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            emit("list_webapi_only", count, xs);
        }
        "dl1" => {
            let pickcode = args.next().expect("需要 pickcode");
            let n: usize = args.next().unwrap_or("1".into()).parse()?;
            let mut xs = Vec::new();
            for _ in 0..n {
                let body = serde_json::to_string(&serde_json::json!({ "pickcode": pickcode }))?;
                let sealed = cipher::rsa_encrypt(body.as_bytes());
                let t = Instant::now();
                let resp = client
                    .http
                    .post("https://webapi.115.com/files/download")
                    .header("Cookie", &ck)
                    .header("Referer", "https://115.com/")
                    .header("User-Agent", "")
                    .form(&[("data", sealed)])
                    .send()
                    .await?;
                let text = resp.text().await?;
                let v: Value = serde_json::from_str(&text)?;
                let url = v
                    .get("data")
                    .and_then(Value::as_str)
                    .map(|s| cipher::rsa_decrypt(s))
                    .transpose()?;
                let len = url.map(|b| b.len()).unwrap_or(0);
                xs.push(t.elapsed().as_secs_f64() * 1000.0);
                eprintln!("  decoded_plain_len={len}");
            }
            emit("dl_webapi_sealed_post", 0, xs);
        }
        other => return Err(format!("未知模式 {other}").into()),
    }
    Ok(())
}

fn emit(label: &str, count: usize, mut xs: Vec<f64>) {
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mean: f64 = xs.iter().sum::<f64>() / xs.len() as f64;
    println!(
        "{{\"label\":\"{label}\",\"items\":{count},\"n\":{},\"min_ms\":{:.3},\"mean_ms\":{:.3},\"p50_ms\":{:.3},\"max_ms\":{:.3}}}",
        xs.len(),
        xs[0],
        mean,
        xs[xs.len() / 2],
        xs[xs.len() - 1]
    );
}
