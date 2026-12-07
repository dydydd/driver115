//! AES-128-CBC 纯吞吐对照 (16 KiB 与 1 MiB), 输出必须被真实读取。
use std::time::Instant;
use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyIvInit};

fn bench(label: &str, n: usize, mut f: impl FnMut() -> u64) {
    let mut acc = f();
    let mut xs = Vec::with_capacity(n);
    for _ in 0..n {
        let t = Instant::now();
        acc ^= f();
        xs.push(t.elapsed().as_secs_f64() * 1e6);
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!("{{\"label\":\"{label}\",\"n\":{n},\"p50_us\":{:.1},\"min_us\":{:.1},\"acc\":{acc}}}",
        xs[xs.len()/2], xs[0]);
}

fn main() {
    let key = [0xfb,0x1a,0x19,0xd6,0x52,0xf5,0xaa,0xf7,0xbc,0x65,0x1d,0x0f,0x69,0xbf,0x42,0x2f];
    let iv  = [0x69,0xbf,0x42,0x2f,0x49,0x96,0x05,0x50,0xa0,0xad,0x44,0xec,0x34,0x46,0xcb,0x4c];

    for (size, n) in [(16*1024usize, 500), (1024*1024, 50)] {
        let data: Vec<u8> = (0..size).map(|i| (i % 256) as u8).collect();
        let tag = if size >= 1<<20 { "1MiB" } else { "16KiB" };

        // 预生成密文
        let mut buf = data.clone();
        buf.resize(buf.len() + 16, 0);
        let ct_len = {
            type Enc = cbc::Encryptor<aes::Aes128>;
            let c = Enc::new(&key.into(), &iv.into())
                .encrypt_padded_mut::<Pkcs7>(&mut buf, data.len()).unwrap();
            c.len()
        };
        let ct = buf[..ct_len].to_vec();

        bench(&format!("aes_cbc_encrypt({tag})"), n, || {
            type Enc = cbc::Encryptor<aes::Aes128>;
            let mut b = data.clone();
            b.resize(b.len() + 16, 0);
            let c = Enc::new(&key.into(), &iv.into())
                .encrypt_padded_mut::<Pkcs7>(&mut b, data.len()).unwrap();
            c.iter().fold(0u64, |a, x| a ^ *x as u64)
        });

        bench(&format!("aes_cbc_decrypt({tag})"), n, || {
            type Dec = cbc::Decryptor<aes::Aes128>;
            let mut b = ct.clone();
            let p = Dec::new(&key.into(), &iv.into())
                .decrypt_padded_mut::<aes::cipher::block_padding::NoPadding>(&mut b).unwrap();
            p.iter().fold(0u64, |a, x| a ^ *x as u64)
        });
    }
}
