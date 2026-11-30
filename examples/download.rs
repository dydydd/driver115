//! 按路径取直链: `cargo run --example download -- config.yaml "/媒体库/电影/片.mkv"`
use driver115::{driver, Client};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let config = args.next().expect("usage: download <config.yaml> <path> [ua]");
    let path = args.next().expect("usage: download <config.yaml> <path> [ua]");
    let ua = args.next();
    let client = Client::from_yaml(&config)?;

    let item = driver::resolve_path(&client, &path).await?;
    println!("{}  {}  {} 字节", item.id, item.name, item.size);
    let pickcode = item.pickcode.ok_or("目录没有 pickcode")?;
    let url = driver::download_url(&client, &pickcode, ua.as_deref()).await?;
    println!("{url}");
    Ok(())
}
