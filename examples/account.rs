//! 空间 / VIP / 配额 / 云下载任务一览。
//!
//! cargo run --example account -- /path/to/config.yaml

use driver115::{driver, Client};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cfg = std::env::args().nth(1).unwrap_or_else(|| "config.yaml".into());
    let st = Client::from_yaml(&cfg)?;

    match driver::index_info(&st, 0).await {
        Ok(v) => {
            println!("uid        = {}", v["uid"]);
            println!("昵称       = {}", v["user_name"]);
            println!(
                "VIP        = {}  到期={}  剩余{}天  mask={}",
                v["vip"]["is_vip"], v["vip"]["expire_text"], v["vip"]["days_left"], v["vip"]["level_mask"]
            );
            println!("总空间     = {}", v["space"]["all_total"]["text"]);
            println!(
                "已用       = {}  ({:.2}%)",
                v["space"]["all_use"]["text"],
                v["space"]["used_percent"].as_f64().unwrap_or(0.0)
            );
            println!("剩余       = {}", v["space"]["all_remain"]["text"]);
        }
        Err(e) => println!("index_info 失败: {e}"),
    }

    match driver::user_space_info(&st).await {
        Ok(v) => println!("\nspace_info = {}", head(&v, 300)),
        Err(e) => println!("\nspace_info 失败: {e}"),
    }

    match driver::offline_quota(&st).await {
        Ok(v) => println!("\n离线配额   = {}", head(&v, 400)),
        Err(e) => println!("\n离线配额 失败: {e}"),
    }

    match driver::offline_count(&st).await {
        Ok(v) => println!("\n任务计数   = {}", head(&v, 300)),
        Err(e) => println!("\n任务计数 失败: {e}"),
    }

    match driver::offline_list(&st, 1, 10, 0).await {
        Ok(v) => println!("\n任务列表   = {}", head(&v, 500)),
        Err(e) => println!("\n任务列表 失败: {e}"),
    }

    match driver::dl_quota(&st).await {
        Ok(v) => println!("\n下载流量配额 = {}", head(&v, 300)),
        Err(e) => println!("\n下载流量配额 失败: {e}"),
    }

    match driver::vip_limit(&st, 2).await {
        Ok(v) => println!("\nVIP 限制   = {}", head(&v, 300)),
        Err(e) => println!("\nVIP 限制 失败: {e}"),
    }
    Ok(())
}

fn head(v: &serde_json::Value, n: usize) -> String {
    let s = serde_json::to_string(v).unwrap_or_default();
    s.chars().take(n).collect()
}
