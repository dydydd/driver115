//! 微基准: 与 bench/micro.py 同口径, 只测 CPU。
//!
//! `cargo run --release --example micro -- [N]`

use std::time::Instant;

use driver115::cipher;

fn bench(label: &str, n: usize, mut f: impl FnMut()) {
    f();
    let mut xs: Vec<f64> = Vec::with_capacity(n);
    for _ in 0..n {
        let t = Instant::now();
        f();
        xs.push(t.elapsed().as_secs_f64() * 1e6);
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let med = xs[xs.len() / 2];
    let mean: f64 = xs.iter().sum::<f64>() / xs.len() as f64;
    println!(
        "{{\"label\":\"{label}\",\"n\":{n},\"p50_us\":{med:.1},\"mean_us\":{mean:.1},\"min_us\":{:.1},\"max_us\":{:.1}}}",
        xs[0],
        xs[xs.len() - 1]
    );
}

fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "2000".into())
        .parse()
        .unwrap();

    let plain = br#"{"pickcode":"abcdefghijklmnopqrst"}"#;
    bench("rsa_encrypt(34B)", n, || {
        std::hint::black_box(cipher::rsa_encrypt(plain));
    });

    // 服务端真实封包(1196 字节 base64), 见 bench/sealed.json
    let sealed_path = std::env::var("SEALED").unwrap_or_else(|_| "bench/sealed.json".into());
    if let Ok(sealed) = std::fs::read_to_string(&sealed_path) {
        let sealed = sealed.trim().to_string();
        bench("rsa_decrypt(server 1196B)", n, || {
            std::hint::black_box(cipher::rsa_decrypt(&sealed).unwrap());
        });
    }

    let data: Vec<u8> = (0..16 * 1024).map(|i| (i % 256) as u8).collect();

    // AES-128-CBC 16 KiB, 与 p115cipher.util.aes_cbc_encrypt 同输入
    {
        use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
        type Enc = cbc::Encryptor<aes::Aes128>;
        type Dec = cbc::Decryptor<aes::Aes128>;
        let key = [
            0xfb, 0x1a, 0x19, 0xd6, 0x52, 0xf5, 0xaa, 0xf7, 0xbc, 0x65, 0x1d, 0x0f, 0x69, 0xbf,
            0x42, 0x2f,
        ];
        let iv = [
            0x69, 0xbf, 0x42, 0x2f, 0x49, 0x96, 0x05, 0x50, 0xa0, 0xad, 0x44, 0xec, 0x34, 0x46,
            0xcb, 0x4c,
        ];
        // black_box 结果字节, 防止优化器把整段计算删掉
        bench("aes_cbc_encrypt(16KiB)", n / 4, || {
            let mut buf = data.clone();
            buf.resize(buf.len() + 16, 0);
            let ct = Enc::new(&key.into(), &iv.into())
                .encrypt_padded_mut::<Pkcs7>(&mut buf, data.len())
                .unwrap();
            std::hint::black_box(ct == &data[..]);
        });
        let mut ct = data.clone();
        ct.resize(ct.len() + 16, 0);
        let ct_len = {
            let c = Enc::new(&key.into(), &iv.into())
                .encrypt_padded_mut::<Pkcs7>(&mut ct, data.len())
                .unwrap();
            c.len()
        };
        let ct = ct[..ct_len].to_vec();
        let expected = ct.clone();
        bench("aes_cbc_decrypt(16KiB)", n / 4, || {
            let mut buf = expected.clone();
            let p = Dec::new(&key.into(), &iv.into())
                .decrypt_padded_mut::<aes::cipher::block_padding::NoPadding>(&mut buf)
                .unwrap();
            // 与明文逐字节比较, 强制完整解密(否则会被优化掉)
            std::hint::black_box(p == &data[..]);
        });
    }

    let compressed = lz4_flex::block::compress(&data);
    bench("lz4_compress(16KiB)", n / 2, || {
        std::hint::black_box(lz4_flex::block::compress(&data));
    });
    bench("lz4_decompress(16KiB)", n / 2, || {
        std::hint::black_box(
            lz4_flex::block::decompress(&compressed, data.len()).unwrap(),
        );
    });
}
