use std::time::Instant;
use sha1::{Digest, Sha1};
fn bench(label: &str, n: usize, mut f: impl FnMut() -> u64) {
    f(); let mut xs=Vec::with_capacity(n);
    for _ in 0..n { let t=Instant::now(); std::hint::black_box(f()); xs.push(t.elapsed().as_secs_f64()*1e6); }
    xs.sort_by(|a,b| a.partial_cmp(b).unwrap());
    println!("{{\"label\":\"{label}\",\"n\":{n},\"p50_us\":{:.1}}}", xs[xs.len()/2]);
}
fn main(){
    let d16: Vec<u8> = (0..16*1024).map(|i|(i%256) as u8).collect();
    let d1m: Vec<u8> = (0..1024*1024).map(|i|(i%256) as u8).collect();
    bench("sha1(1MiB)", 400, || { let mut h=Sha1::new(); h.update(&d1m); let d=h.finalize(); d[0] as u64 });
    bench("md5(1MiB)", 400, || { md5::compute(&d1m)[0] as u64 });
    bench("crc32(1MiB)", 400, || crc32fast::hash(&d1m) as u64);
    std::hint::black_box(&d16);
}
