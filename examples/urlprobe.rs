//! 直接打印 download_url 返回链接的 f 值和全部参数。
use driver115::{driver, Client};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut a = std::env::args().skip(1);
    let config = a.next().unwrap();
    let pickcode = a.next().unwrap();
    let client = Client::from_yaml(&config)?;
    let url = driver::download_url(&client, &pickcode, None).await?;
    println!("url = {url}");
    // 解出 query
    if let Some(q) = url.split('?').nth(1) {
        for kv in q.split('&') {
            let mut it = kv.splitn(2, '=');
            let k = it.next().unwrap_or("");
            let v = it.next().unwrap_or("");
            if k == "d" { continue; }
            println!("  {k} = {v}");
        }
    }
    Ok(())
}
