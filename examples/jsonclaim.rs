//! 用真实响应验证: 零拷贝解析产出的 Item115 必须与现有 Item115::parse 完全一致。
use std::borrow::Cow;
use std::time::Instant;
use serde_json::Value;

#[derive(serde::Deserialize)]
struct RawItem<'a> {
    #[serde(default, borrow)] n: Option<Cow<'a, str>>,
    #[serde(default, borrow)] name: Option<Cow<'a, str>>,
    #[serde(default)] fid: Option<IdField<'a>>,
    #[serde(default)] cid: Option<IdField<'a>>,
    #[serde(default, borrow)] pc: Option<Cow<'a, str>>,
    #[serde(default, borrow)] pick_code: Option<Cow<'a, str>>,
    #[serde(default)] s: Option<u64>,
    #[serde(default)] is_dir: Option<bool>,
}

/// 115 的 id 有时给字符串有时给数字, 统一成 Cow<str>
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum IdField<'a> {
    S(#[serde(borrow)] Cow<'a, str>),
    N(u64),
}
impl<'a> IdField<'a> {
    fn as_cow(&self) -> Cow<'a, str> {
        match self {
            IdField::S(s) => s.clone(),
            IdField::N(n) => Cow::Owned(n.to_string()),
        }
    }
}

#[derive(serde::Deserialize)]
struct RawResp<'a> {
    #[serde(default)] count: Option<u64>,
    #[serde(default, borrow)] data: Vec<RawItem<'a>>,
}

#[derive(Debug, PartialEq, Clone)]
struct Item {
    id: String,
    name: String,
    is_dir: bool,
    size: u64,
    pickcode: Option<String>,
}

/// 现有实现 (src/driver/mod.rs Item115::parse), 原样搬过来做基准
fn parse_old(entry: &Value) -> Option<Item> {
    let name = entry.get("n").or_else(|| entry.get("name"))?.as_str()?.to_string();
    let text = |key: &str| {
        entry.get(key).and_then(|v| match v {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => n.as_i64().map(|n| n.to_string()),
            _ => None,
        })
    };
    let fid = text("fid");
    let cid = text("cid");
    let is_dir = fid.is_none() || fid.as_deref() == Some("0");
    let id = if is_dir { cid.or_else(|| text("id"))? } else { fid? };
    let size = entry.get("s").and_then(Value::as_u64).unwrap_or(0);
    let pickcode = entry.get("pc").or_else(|| entry.get("pick_code"))
        .and_then(Value::as_str).map(str::to_string);
    Some(Item { id, name, is_dir, size, pickcode })
}

/// 新实现: 直接借用, 只有确实需要时才分配
fn parse_new<'a>(it: &RawItem<'a>) -> Option<Item> {
    let name = it.n.as_ref().or(it.name.as_ref())?.to_string();
    let fid = it.fid.as_ref().map(|f| f.as_cow());
    let cid = it.cid.as_ref().map(|c| c.as_cow());
    let is_dir = fid.is_none() || fid.as_deref() == Some("0");
    let id = if is_dir { cid?.into_owned() } else { fid?.into_owned() };
    let size = it.s.unwrap_or(0);
    let pickcode = it.pc.as_ref().or(it.pick_code.as_ref()).map(|s| s.to_string());
    Some(Item { id, name, is_dir, size, pickcode })
}

fn main() {
    let n: usize = std::env::args().nth(1).unwrap_or_else(|| "20000".into()).parse().unwrap();
    let mut all_ok = true;

    for (tag, path) in [("root/7项", "bench/real_root.json"), ("Redia/55项", "bench/real_55.json")] {
        let body = std::fs::read_to_string(path).unwrap();

        // ---- 正确性 ----
        let v: Value = serde_json::from_str(&body).unwrap();
        let old: Vec<Item> = v.get("data").and_then(Value::as_array).unwrap()
            .iter().filter_map(parse_old).collect();
        let r: RawResp = serde_json::from_str(&body).unwrap();
        let new: Vec<Item> = r.data.iter().filter_map(parse_new).collect();

        let same = old.len() == new.len() && old.iter().zip(&new).all(|(a, b)| a == b);
        println!("{tag}: old={} new={} identical={same}", old.len(), new.len());
        if !same {
            all_ok = false;
            for (a, b) in old.iter().zip(&new).take(5) {
                if a != b { eprintln!("  DIFF\n    old={a:?}\n    new={b:?}"); }
            }
        }
        println!("  sample: {:?}", new.first());

        // ---- 性能 ----
        let mut xs_old = Vec::with_capacity(n);
        for _ in 0..n {
            let t = Instant::now();
            let v: Value = serde_json::from_str(std::hint::black_box(&body)).unwrap();
            let out: Vec<Item> = v.get("data").and_then(Value::as_array).unwrap()
                .iter().filter_map(parse_old).collect();
            std::hint::black_box(out.len());
            xs_old.push(t.elapsed().as_secs_f64() * 1e6);
        }
        let mut xs_new = Vec::with_capacity(n);
        for _ in 0..n {
            let t = Instant::now();
            let r: RawResp = serde_json::from_str(std::hint::black_box(&body)).unwrap();
            let out: Vec<Item> = r.data.iter().filter_map(parse_new).collect();
            std::hint::black_box(out.len());
            xs_new.push(t.elapsed().as_secs_f64() * 1e6);
        }
        xs_old.sort_by(|a, b| a.partial_cmp(b).unwrap());
        xs_new.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let (o, nw) = (xs_old[n / 2], xs_new[n / 2]);
        println!("  full-pipeline p50: old={o:.1}us new={nw:.1}us → {:.2}x", o / nw);
    }
    if !all_ok { std::process::exit(1); }
    println!("\nALL IDENTICAL");
}
