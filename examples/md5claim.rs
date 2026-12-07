//! 验证新 md5_hex 与 format!("{:x}") 输出一致, 并测真实签名的整体耗时。
use std::time::Instant;

const HEX: &[u8; 16] = b"0123456789abcdef";

fn new_hex(data: &[u8]) -> String {
    let digest = md5::compute(data);
    let mut out = [0u8; 32];
    for (i, byte) in digest.0.iter().enumerate() {
        out[2 * i] = HEX[(byte >> 4) as usize];
        out[2 * i + 1] = HEX[(byte & 0x0f) as usize];
    }
    String::from_utf8(out.to_vec()).unwrap()
}
fn old_hex(data: &[u8]) -> String { format!("{:x}", md5::compute(data)) }

fn bench(label: &str, n: usize, mut f: impl FnMut() -> u64) {
    f();
    let mut xs = Vec::with_capacity(n);
    for _ in 0..n { let t = Instant::now(); std::hint::black_box(f()); xs.push(t.elapsed().as_secs_f64()*1e9); }
    xs.sort_by(|a,b| a.partial_cmp(b).unwrap());
    println!("{{\"label\":\"{label}\",\"n\":{n},\"p50_ns\":{:.1}}}", xs[xs.len()/2]);
}

fn main() {
    // 正确性: 覆盖空、单字节、块边界、真实输入
    let cases: Vec<Vec<u8>> = vec![
        b"".to_vec(), b"a".to_vec(), b"abc".to_vec(),
        vec![0u8; 55], vec![0u8; 56], vec![0u8; 63], vec![0u8; 64], vec![0xffu8; 200],
        b"10000000".to_vec(),
        b"Qclm8MGWUv59TnrR0XPg0123456789abcdef0123456789abcdef0123456726125149151000000017000000000123456789abcdef0123456789abcdef36.2.28".to_vec(),
    ];
    let mut ok = true;
    for c in &cases {
        let (a, b) = (old_hex(c), new_hex(c));
        if a != b { ok = false; eprintln!("MISMATCH len={} {a} != {b}", c.len()); }
    }
    println!("hex 输出一致: {ok}  ({} 组)", cases.len());

    let n = 500_000;
    let userid = b"10000000";
    bench("old format! (8B)", n, || { std::hint::black_box(old_hex(userid).len() as u64) });
    bench("new manual  (8B)", n, || { std::hint::black_box(new_hex(userid).len() as u64) });

    // 整体: 两次 MD5 的 token 构造
    let tok_in = b"Qclm8MGWUv59TnrR0XPg0123456789abcdef0123456789abcdef0123456726125149151000000017000000000123456789abcdef0123456789abcdef36.2.28";
    bench("old 2xMD5 token", n/5, || {
        let mut a = tok_in.to_vec();
        a.extend_from_slice(old_hex(userid).as_bytes());
        std::hint::black_box(old_hex(&a).len() as u64)
    });
    bench("new 2xMD5 token", n/5, || {
        let mut a = tok_in.to_vec();
        a.extend_from_slice(new_hex(userid).as_bytes());
        std::hint::black_box(new_hex(&a).len() as u64)
    });
    if !ok { std::process::exit(1); }
}
