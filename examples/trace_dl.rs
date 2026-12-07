//! 拆解 download_url 的耗时: proapi 封包(主) / GET webapi(兜底)。
//! `cargo run --release --example trace_dl -- <config.yaml> <pickcode> [N]`
use std::time::Instant;
use driver115::{cipher, driver, Client};
use serde_json::Value;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36 115Browser/27.0.2.8";

fn ms(t: Instant) -> f64 { t.elapsed().as_secs_f64() * 1000.0 }

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut a = std::env::args().skip(1);
    let config = a.next().unwrap();
    let pickcode = a.next().unwrap();
    let pickcode = pickcode.as_str();
    let n: usize = a.next().unwrap_or("3".into()).parse()?;
    let client = Client::from_yaml(&config)?;
    let ck = driver::cookie(&client).map_err(|e| format!("cookie: {e}"))?;

    for i in 0..n {
        println!("--- iter {}/{} ---", i + 1, n);

        // 主路径: proapi 封包
        let t = Instant::now();
        let plain = serde_json::to_string(&serde_json::json!({"pickcode": pickcode}))?;
        let sealed = cipher::rsa_encrypt(plain.as_bytes());
        let enc = ms(t);

        let t = Instant::now();
        let r = client.http.post("https://proapi.115.com/app/chrome/downurl")
            .header("Cookie", &ck).header("User-Agent", UA).header("Referer", "https://115.com/")
            .form(&[("data", sealed)]).send().await;
        let net = ms(t);
        match r {
            Ok(resp) => {
                let text = resp.text().await.unwrap_or_default();
                let t = Instant::now();
                let v: Value = serde_json::from_str(&text)?;
                let dec = v.get("data").and_then(Value::as_str)
                    .and_then(|s| cipher::rsa_decrypt(s).ok())
                    .map(|b| b.len()).unwrap_or(0);
                let decms = ms(t);
                println!("  [主] proapi 封包 {net:>7.1}ms  RSAenc {enc:.2}ms  RSAdec {decms:.2}ms  plain={dec}");
            }
            Err(e) => println!("  [主] proapi 失败({e}), 会回退 GET"),
        }

        // 兜底路径单独计时(只作对照, 不参与 download_url)
        let t = Instant::now();
        let r = client.http.get("https://webapi.115.com/files/download")
            .header("Cookie", &ck).header("User-Agent", UA).header("Referer", "https://115.com/")
            .query(&[("pickcode", pickcode)]).send().await;
        let getms = ms(t);
        if let Ok(resp) = r {
            let body = resp.text().await.unwrap_or_default();
            let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let state = v.get("state").and_then(Value::as_bool);
            let code = v.get("msg_code").map(|x| x.to_string()).unwrap_or_default();
            println!("  [兜底] GET webapi  {getms:>7.1}ms  state={state:?} msg_code={code}");
        }

        // 实际拿到什么
        let t = Instant::now();
        match driver::download_url(&client, pickcode, None).await {
            Ok(u) => {
                let f = u.split("f=").nth(1).and_then(|s| s.split('&').next()).unwrap_or("?");
                println!("  [总计] download_url {:.1}ms  f={f}  url_len={}", ms(t), u.len());
            }
            Err(e) => println!("  [总计] 失败: {e}"),
        }

        if i + 1 < n { tokio::time::sleep(std::time::Duration::from_millis(1800)).await; }
    }
    Ok(())
}
