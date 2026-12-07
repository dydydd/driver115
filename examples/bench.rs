//! 基准测试: 与 p115client(Python) 对比。
//!
//! 用法:
//!   bench <config.yaml> list [N] [gap_ms]
//!   bench <config.yaml> files <cid> [N] [gap_ms]
//!   bench <config.yaml> dl <pickcode> [N] [gap_ms]
//!   bench <config.yaml> crypto [N]        # 纯本地 CPU: RSA 封包 + JSON 解析

use std::time::Instant;

use driver115::{cipher, driver, Client};
use serde_json::Value;

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx]
}

fn report(label: &str, mut samples: Vec<f64>) {
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = samples.len();
    let total: f64 = samples.iter().sum();
    let mean = total / n as f64;
    let var = samples.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n as f64;
    println!(
        "{{\"label\":\"{label}\",\"n\":{n},\"min_ms\":{:.3},\"mean_ms\":{:.3},\"p50_ms\":{:.3},\"p95_ms\":{:.3},\"max_ms\":{:.3},\"sd_ms\":{:.3},\"total_ms\":{:.3}}}",
        samples[0],
        mean,
        percentile(&samples, 0.5),
        percentile(&samples, 0.95),
        samples[n - 1],
        var.sqrt(),
        total
    );
}

fn sleep_ms(ms: u64) {
    if ms > 0 {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let config = args.next().expect("usage: bench <config.yaml> <mode> ...");
    let mode = args.next().expect("usage: bench <config.yaml> <mode> ...");
    let client = Client::from_yaml(&config)?;

    match mode.as_str() {
        "list" => {
            let n: usize = args.next().unwrap_or("5".into()).parse()?;
            let gap: u64 = args.next().unwrap_or("800".into()).parse()?;
            let mut samples = Vec::new();
            let mut count = 0usize;
            for i in 0..n {
                let t = Instant::now();
                let dirs = driver::list_dirs(&client, "0").await?;
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                count = dirs.len();
                samples.push(ms);
                eprintln!("  iter {}/{}: {:.1} ms, {} 项", i + 1, n, ms, dirs.len());
                if i + 1 < n {
                    sleep_ms(gap);
                }
            }
            report(&format!("list_dirs(0) items={count}"), samples);
        }
        "files" => {
            let cid = args.next().expect("需要 cid");
            let n: usize = args.next().unwrap_or("5".into()).parse()?;
            let gap: u64 = args.next().unwrap_or("800".into()).parse()?;
            let mut samples = Vec::new();
            let mut count = 0usize;
            for i in 0..n {
                let t = Instant::now();
                let items = driver::list_files(&client, &cid).await?;
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                count = items.len();
                samples.push(ms);
                eprintln!("  iter {}/{}: {:.1} ms, {} 项", i + 1, n, ms, items.len());
                if i + 1 < n {
                    sleep_ms(gap);
                }
            }
            report(&format!("list_files({cid}) items={count}"), samples);
        }
        "dl" => {
            let pickcode = args.next().expect("需要 pickcode");
            let n: usize = args.next().unwrap_or("3".into()).parse()?;
            let gap: u64 = args.next().unwrap_or("1500".into()).parse()?;
            let mut samples = Vec::new();
            for i in 0..n {
                let t = Instant::now();
                let url = driver::download_url(&client, &pickcode, None).await?;
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                samples.push(ms);
                eprintln!(
                    "  iter {}/{}: {:.1} ms, url_len={}",
                    i + 1,
                    n,
                    ms,
                    url.len()
                );
                if i + 1 < n {
                    sleep_ms(gap);
                }
            }
            report("download_url(pickcode)", samples);
        }
        "crypto" => {
            let n: usize = args.next().unwrap_or("200".into()).parse()?;
            let plain = br#"{"pickcode":"abcdefghijklmnop"}"#;

            // 预热
            let _ = cipher::rsa_encrypt(plain);

            let mut s1 = Vec::new();
            for _ in 0..n {
                let t = Instant::now();
                let _ = cipher::rsa_encrypt(plain);
                s1.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            report(&format!("crypto::rsa_encrypt x{n}"), s1);

            // JSON 解析: 一份接近真实列目录响应的 200 项 data 数组
            let mut data = Vec::new();
            for i in 0..200 {
                data.push(serde_json::json!({
                    "n": format!("文件_{i}.mkv"),
                    "fid": format!("{}", 3000000000000000000u64 + i as u64),
                    "cid": "0",
                    "pc": format!("{:016x}", i),
                    "s": 1048576 * (i as u64 + 1),
                    "t": "2024-01-01 00:00:00",
                    "u": "10000000",
                }));
            }
            let payload = serde_json::json!({
                "state": true,
                "errno": 0,
                "count": data.len(),
                "data": data,
            })
            .to_string();
            let mut s2 = Vec::new();
            for _ in 0..n {
                let t = Instant::now();
                let v: Value = serde_json::from_str(&payload)?;
                std::hint::black_box(&v);
                s2.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            report(&format!("serde_json parse 200 items x{n}"), s2);
            println!("{{\"label\":\"payload_bytes\",\"n\":1,\"min_ms\":0,\"mean_ms\":0,\"p50_ms\":0,\"p95_ms\":0,\"max_ms\":0,\"sd_ms\":0,\"total_ms\":{}}}", payload.len());
        }
        other => return Err(format!("未知模式 {other}").into()),
    }
    Ok(())
}
