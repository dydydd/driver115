//! 串行列 6 个目录 (一次进程内), 模拟"展开一个目录树的第一层"。
use std::time::Instant;
use driver115::{driver, Client};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = std::env::args().nth(1).unwrap();
    let client = Client::from_yaml(&config)?;
    let cids = [
        "0",
        "3154624669068296027",
        "3149624531602112203",
        "3552836230884361766",
        "3552830941447587546",
        "3457285939569622183",
    ];
    let t = Instant::now();
    let mut total = 0usize;
    for (i, cid) in cids.iter().enumerate() {
        let items = driver::list_files(&client, cid).await?;
        total += items.len();
        eprintln!("  {} {cid} -> {} 项 ({:.0}ms)", i + 1, items.len(), t.elapsed().as_secs_f64() * 1000.0);
        if i + 1 < cids.len() {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        }
    }
    println!("{{\"label\":\"serial_list_6_dirs\",\"items\":{total},\"total_ms\":{:.1}}}", t.elapsed().as_secs_f64() * 1000.0);
    Ok(())
}
