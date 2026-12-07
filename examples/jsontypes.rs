//! JSON 解析策略对比, 用真实 115 列目录响应 (含 \uXXXX 转义的中文)。
use std::borrow::Cow;
use std::time::Instant;

fn bench(label: &str, n: usize, mut f: impl FnMut() -> u64) {
    f();
    let mut xs = Vec::with_capacity(n);
    for _ in 0..n {
        let t = Instant::now();
        std::hint::black_box(f());
        xs.push(t.elapsed().as_secs_f64() * 1e6);
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!("{{\"label\":\"{label}\",\"n\":{n},\"p50_us\":{:.2},\"min_us\":{:.2}}}", xs[xs.len()/2], xs[0]);
}

/// 只取需要的字段; 字符串用 Cow(纯 ASCII 时零拷贝, 有 \u 转义时才分配)
#[derive(serde::Deserialize)]
struct RawItem<'a> {
    #[serde(default, borrow)]
    n: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    name: Option<Cow<'a, str>>,
    #[serde(default)]
    cid: Option<serde_json::Value>,
    #[serde(default)]
    fid: Option<serde_json::Value>,
    #[serde(default, borrow)]
    pc: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    pick_code: Option<Cow<'a, str>>,
    #[serde(default)]
    s: Option<u64>,
    #[serde(default)]
    is_dir: Option<bool>,
}

#[derive(serde::Deserialize)]
struct RawResp<'a> {
    #[serde(default)]
    state: Option<bool>,
    #[serde(default)]
    count: Option<u64>,
    #[serde(borrow)]
    data: Vec<RawItem<'a>>,
}

fn main() {
    let n: usize = std::env::args().nth(1).unwrap_or_else(|| "20000".into()).parse().unwrap();

    for (tag, path) in [("root/7项", "bench/real_root.json"), ("Redia/55项", "bench/real_55.json")] {
        let body = std::fs::read_to_string(path).unwrap();
        let bytes = body.as_bytes();
        eprintln!("--- {tag}: {} 字节 ---", bytes.len());

        bench(&format!("from_str -> Value ({tag})"), n, || {
            let v: serde_json::Value = serde_json::from_str(std::hint::black_box(&body)).unwrap();
            v.get("count").and_then(|x| x.as_u64()).unwrap_or(0)
        });

        bench(&format!("from_slice -> Value ({tag})"), n, || {
            let v: serde_json::Value = serde_json::from_slice(std::hint::black_box(bytes)).unwrap();
            v.get("count").and_then(|x| x.as_u64()).unwrap_or(0)
        });

        bench(&format!("typed Cow borrow ({tag})"), n, || {
            let r: RawResp = serde_json::from_slice(std::hint::black_box(bytes)).unwrap();
            (r.count.unwrap_or(0)) ^ (r.data.len() as u64)
                ^ (r.data.first().and_then(|i| i.n.as_ref()).map(|s| s.len() as u64).unwrap_or(0))
        });
    }
}
