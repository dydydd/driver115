//! 按 driver115 真实调用尺寸测 MD5: userid(~8B) 与 token 原文(~120B)。
use std::time::Instant;

fn bench(label: &str, n: usize, mut f: impl FnMut() -> u64) {
    f();
    let mut xs = Vec::with_capacity(n);
    for _ in 0..n {
        let t = Instant::now();
        std::hint::black_box(f());
        xs.push(t.elapsed().as_secs_f64() * 1e9);
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!("{{\"label\":\"{label}\",\"n\":{n},\"p50_ns\":{:.1},\"min_ns\":{:.1}}}", xs[xs.len()/2], xs[0]);
}

fn main() {
    let n: usize = std::env::args().nth(1).unwrap_or_else(|| "200000".into()).parse().unwrap();

    // 真实尺寸
    let userid = b"10000000";                                  // 8 B (示例)
    let tok_in = {
        let mut v = b"Qclm8MGWUv59TnrR0XPg".to_vec();          // MD5_SALT 20 B
        v.extend_from_slice(b"0123456789abcdef0123456789abcdef01234567"); // sha1 40
        v.extend_from_slice(b"2612514915");                    // filesize
        v.extend_from_slice(userid);                           // userid
        v.extend_from_slice(b"1700000000");                    // t
        v.extend_from_slice(b"0123456789abcdef0123456789abcdef"); // md5_hex(userid) 32
        v.extend_from_slice(b"36.2.28");                       // APP_VERSION
        v                                                       // 共 115 B
    };
    println!("{{\"label\":\"tok_in_len\",\"n\":1,\"p50_ns\":0,\"min_ns\":{}}}", tok_in.len());

    // 1. 现状: md5::compute + format!("{:x}")
    bench("md5+format (8B)", n, || {
        let d = md5::compute(userid);
        std::hint::black_box(format!("{:x}", d).len() as u64)
    });
    bench("md5+format (115B)", n, || {
        let d = md5::compute(&tok_in);
        std::hint::black_box(format!("{:x}", d).len() as u64)
    });

    // 2. 只算不用 format (隔离 hex 编码成本)
    bench("md5-only  (8B)", n, || {
        std::hint::black_box(md5::compute(userid)[0] as u64)
    });
    bench("md5-only  (115B)", n, || {
        std::hint::black_box(md5::compute(&tok_in)[0] as u64)
    });

    // 3. 手写 hex 到栈缓冲 (无分配)
    #[inline]
    fn hex32(d: &[u8; 16], out: &mut [u8; 32]) {
        const H: &[u8; 16] = b"0123456789abcdef";
        for i in 0..16 {
            out[2*i] = H[(d[i] >> 4) as usize];
            out[2*i+1] = H[(d[i] & 15) as usize];
        }
    }
    bench("md5+manualhex (8B)", n, || {
        let d = md5::compute(userid);
        let mut buf = [0u8; 32];
        hex32(&d.0, &mut buf);
        std::hint::black_box(buf[0] as u64)
    });
    bench("md5+manualhex (115B)", n, || {
        let d = md5::compute(&tok_in);
        let mut buf = [0u8; 32];
        hex32(&d.0, &mut buf);
        std::hint::black_box(buf[0] as u64)
    });
}
