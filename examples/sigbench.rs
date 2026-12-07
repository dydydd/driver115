//! 秒传签名流水线: sha1 + crc32 + lz4 (115 上传前的本地计算), 100 MiB。
use std::time::Instant;
use sha1::{Digest, Sha1};

fn main() {
    let n: usize = std::env::args().nth(1).unwrap_or_else(|| "3".into()).parse().unwrap();
    let size = 100 * 1024 * 1024;
    let data: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();

    let mut xs = Vec::new();
    for _ in 0..n {
        let t = Instant::now();
        let mut h = Sha1::new();
        h.update(&data);
        let sha = h.finalize();
        let crc = crc32fast::hash(&data);
        let lz = lz4_flex::block::compress(&data);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        xs.push(ms);
        println!("  sha1={:02x}{:02x} crc={crc:08x} lz4_len={} {ms:.1}ms",
            sha[0], sha[1], lz.len());
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!("{{\"label\":\"sig_pipeline(100MiB sha1+crc32+lz4)\",\"n\":{n},\"min_ms\":{:.1},\"p50_ms\":{:.1}}}", xs[0], xs[xs.len()/2]);
}
