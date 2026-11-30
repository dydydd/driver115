//! 打印登录账号的 uid 与用户信息。
//!
//! cargo run --example user_info -- /path/to/config.yaml

use driver115::{driver, Client};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cfg = std::env::args().nth(1).unwrap_or_else(|| "config.yaml".into());
    let st = Client::from_yaml(&cfg)?;

    let ck = driver::cookie(&st).unwrap_or_default();
    println!("cookie 长度        = {}", ck.len());
    println!("cookie 里的 UID    = {:?}", driver::uid_from_cookie(&ck));
    println!("数字 user_id       = {:?}", driver::user_id_from_cookie(&ck));

    match driver::user_info(&st).await {
        Ok(v) => {
            println!("接口 uid           = {:?}", v.get("uid"));
            println!("昵称               = {:?}", v.pointer("/data/user_name"));
            println!("{}", serde_json::to_string_pretty(&v)?);
        }
        Err(e) => println!("user_info 失败: {e}"),
    }
    Ok(())
}
