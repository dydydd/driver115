//! 回收站 / 分享 / 文件详情 / 播放 / 签到（只读演示，不写数据）。
//!
//! cargo run --example manage -- /path/to/config.yaml

use driver115::{driver, Client};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cfg = std::env::args().nth(1).unwrap_or_else(|| "config.yaml".into());
    let st = Client::from_yaml(&cfg)?;

    match driver::recyclebin_list(&st, 7, 0, 10).await {
        Ok(v) => println!("回收站前 10 条 = {}", head(&v, 500)),
        Err(e) => println!("回收站失败: {e}"),
    }

    match driver::share_list(&st, 0, 10).await {
        Ok(v) => println!("\n我的分享 = {}", head(&v, 500)),
        Err(e) => println!("\n分享列表失败: {e}"),
    }

    // 取一个文件: 详情 + 播放地址
    if let Ok(item) = driver::resolve_path(&st, "/媒体库").await {
        match driver::file_info(&st, &item.id).await {
            Ok(v) => println!("\n目录详情 = {}", head(&v, 400)),
            Err(e) => println!("\n详情失败: {e}"),
        }
        if let Some(pc) = item.pickcode.as_deref() {
            match driver::video_play(&st, pc).await {
                Ok(v) => println!("\n播放信息 = {}", head(&v, 400)),
                Err(e) => println!("\n播放失败: {e}"),
            }
        }
    }

    match driver::points_sign_info(&st).await {
        Ok(v) => println!("\n签到信息 = {}", head(&v, 300)),
        Err(e) => println!("\n签到信息失败: {e}"),
    }

    // 写操作（按需打开）:
    // driver::mkdir(&st, "0", "新建目录").await?;
    // driver::rename_files(&st, &[("fid", "新名字.mkv")]).await?;
    // driver::copy_files(&st, &["fid1", "fid2"], "0").await?;
    // driver::share_send(&st, "fid1,fid2", "file_name").await?;
    // driver::share_cancel(&st, "share_code").await?;
    // driver::recyclebin_revert(&st, &["rid1"]).await?;
    // driver::recyclebin_clean(&st, &["rid1"], "000000").await?;
    // driver::points_sign(&st).await?;
    Ok(())
}

fn head(v: &serde_json::Value, n: usize) -> String {
    let s = serde_json::to_string(v).unwrap_or_default();
    s.chars().take(n).collect()
}
