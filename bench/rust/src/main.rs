//! Rust side of the race. Same rules and output as bench/cpp/common.h.
//! Usage: race-rust <job> <contender> <file> <milliseconds>

use std::borrow::Cow;
use std::hint::black_box;
use std::time::Instant;

use boltjson::{FromJson, ToJson};
use serde::{Deserialize, Serialize};

mod numbers;
// Everywhere else there is `perf` or something like it.
#[cfg(windows)]
mod prof;
mod small;

#[cfg(feature = "mi")]
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

// The chart's structs, field for field.
#[derive(Serialize, Deserialize, FromJson, ToJson, Clone, Debug, Default, PartialEq)]
pub struct User {
    id: u64,
    name: String,
    screen_name: String,
    location: String,
    description: String,
    verified: bool,
    followers_count: u64,
    friends_count: u64,
    statuses_count: u64,
}

#[derive(Serialize, Deserialize, FromJson, ToJson, Clone, Debug, Default, PartialEq)]
pub struct Status {
    created_at: String,
    id: u64,
    text: String,
    user: User,
    retweet_count: u64,
    favorite_count: u64,
}

#[derive(Serialize, Deserialize, FromJson, ToJson, Clone, Debug, Default, PartialEq)]
pub struct TwitterData {
    statuses: Vec<Status>,
}

/// The tweets of a document in another order.
#[derive(Serialize, ToJson)]
pub struct Shuffled<'a> {
    statuses: Vec<&'a Status>,
}

/// So many documents with the same tweets that no processor can remember what
/// comes next. The ones above are always the same, and it learns them.
fn shuffled(data: &TwitterData) -> Vec<Shuffled<'_>> {
    let mut seed = 1u64;
    let mut pick = |_| {
        seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        &data.statuses[(seed >> 33) as usize % data.statuses.len()]
    };
    (0..64).map(|_| Shuffled { statuses: (0..data.statuses.len()).map(&mut pick).collect() }).collect()
}

// The same data with strings borrowed from the input where possible.
#[derive(Serialize, Deserialize, FromJson, Debug, Default, PartialEq)]
pub struct UserRef<'a> {
    id: u64,
    #[serde(borrow)]
    name: Cow<'a, str>,
    #[serde(borrow)]
    screen_name: Cow<'a, str>,
    #[serde(borrow)]
    location: Cow<'a, str>,
    #[serde(borrow)]
    description: Cow<'a, str>,
    verified: bool,
    followers_count: u64,
    friends_count: u64,
    statuses_count: u64,
}

#[derive(Serialize, Deserialize, FromJson, Debug, Default, PartialEq)]
pub struct StatusRef<'a> {
    #[serde(borrow)]
    created_at: Cow<'a, str>,
    id: u64,
    #[serde(borrow)]
    text: Cow<'a, str>,
    #[serde(borrow)]
    user: UserRef<'a>,
    retweet_count: u64,
    favorite_count: u64,
}

#[derive(Serialize, Deserialize, FromJson, Debug, Default, PartialEq)]
pub struct TwitterRef<'a> {
    #[serde(borrow)]
    statuses: Vec<StatusRef<'a>>,
}

fn race(job: &str, name: &str, bytes: usize, ms: f64, mut f: impl FnMut()) {
    // Without other memory, Windows takes larger blocks back each time. See common.h.
    let other = vec!["x".repeat(100_000); 320];
    black_box(&other);
    #[cfg(windows)]
    if std::env::args().nth(1).is_some_and(|job| job.starts_with("prof_")) {
        return prof::run(ms, f);
    }
    let start = Instant::now();
    let mut warm = 0u32;
    while start.elapsed().as_millis() < 60 {
        f();
        warm += 1;
    }
    let each = start.elapsed().as_nanos() as f64 / warm as f64;
    let batch = ((100e3 / each) as u32).max(1);
    let mut samples = Vec::new();
    let begin = Instant::now();
    while begin.elapsed().as_secs_f64() * 1e3 < ms || samples.len() < 5 {
        let a = Instant::now();
        for _ in 0..batch {
            f();
        }
        samples.push(a.elapsed().as_nanos() as f64 / batch as f64);
    }
    samples.sort_by(f64::total_cmp);
    println!("{job}\t{name}\t{bytes}\t{:.1}\t{:.1}", samples[0], samples[samples.len() / 2]);
}

/// Times writing at 64 different places. How far reads and writes are apart from
/// each other within their pages makes a difference of several percent, and where
/// a single buffer ends up is pure luck.
fn race_spread(job: &str, name: &str, bytes: usize, ms: f64, mut f: impl FnMut(&mut [u8])) {
    let mut room = vec![0; 2 * bytes + 16 * 1024];
    let start = room.as_ptr().align_offset(4096);
    f(&mut room[start..]);
    let begin = Instant::now();
    (0..200).for_each(|_| f(&mut room[start..]));
    let each = begin.elapsed().as_nanos() as f64 / 200.0;
    let batch = ((ms * 1e6 / 64.0 / 4.0 / each) as u32).max(1);
    let mut all = Vec::new();
    for place in 0..64 {
        // Not one after the other, so that nothing can get used to it.
        let room = &mut room[start + place * 37 % 64 * 64..];
        let mut samples = [0.0; 4];
        for sample in &mut samples {
            let begin = Instant::now();
            for _ in 0..batch {
                f(room);
            }
            *sample = begin.elapsed().as_nanos() as f64 / batch as f64;
        }
        samples.sort_by(f64::total_cmp);
        all.push(samples[1]);
    }
    all.sort_by(f64::total_cmp);
    let middle = &all[8..56];
    let average = middle.iter().sum::<f64>() / middle.len() as f64;
    println!("{job}\t{name}\t{bytes}\t{:.1}\t{average:.1}", all[0]);
}

fn main() {
    // Moves everything that is allocated after this.
    if let Some(shift) = std::env::var("RACE_SHIFT").ok().and_then(|n| n.parse::<usize>().ok()) {
        for size in [24, 40, 64, 100, 200, 300, 500] {
            for _ in 0..shift % 61 {
                std::mem::forget(Vec::<u8>::with_capacity(size));
            }
        }
        std::mem::forget(Vec::<u8>::with_capacity(shift));
    }
    let args: Vec<String> = std::env::args().collect();
    let (job, who, file, ms) = (&*args[1], &*args[2], &args[3], args[4].parse::<f64>().unwrap_or(0.0));
    let job = job.strip_prefix("prof_").unwrap_or(job);
    let bytes = std::fs::read(file).unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    if numbers::run(job, who, &text, ms) || small::run(job, who, &text, ms) {
        return;
    }

    match (job, who) {
        ("check", _) => {
            // Our result must be the same as Serde's.
            let want: TwitterData = serde_json::from_str(&text).unwrap();
            let arena = boltjson::Arena::new();
            // Several times, because it learns on the way.
            for _ in 0..5 {
                let got: TwitterData = boltjson::from_slice(&bytes).unwrap();
                assert!(got == want, "owned result differs from Serde's");
                let want: TwitterRef = serde_json::from_str(&text).unwrap();
                let got: TwitterRef = boltjson::from_slice(&bytes).unwrap();
                assert!(got == want, "borrowed result differs from Serde's");
                let got: TwitterRef = boltjson::from_slice_in(&bytes, &arena).unwrap();
                assert!(got == want, "result with an arena differs from Serde's");
            }
            let text = serde_json::to_string(&want).unwrap();
            let ours = boltjson::to_vec(&want);
            assert!(ours == text.as_bytes(), "the JSON we write differs from Serde's");
            println!("same result as Serde for {} tweets", want.statuses.len());
        }
        ("parse", "boltjson") => race(job, who, bytes.len(), ms, || {
            black_box(boltjson::from_slice::<TwitterData>(black_box(&bytes)).unwrap());
        }),
        ("parse_borrowed", "boltjson") => {
            let mut arena = boltjson::Arena::new();
            race(job, who, bytes.len(), ms, || {
                arena.reset();
                black_box(boltjson::from_slice_in::<TwitterRef>(black_box(&bytes), &arena).unwrap());
            })
        }
        // Nothing is known from earlier documents.
        ("parse_first", "boltjson") => race(job, who, bytes.len(), ms, || {
            boltjson::forget();
            black_box(boltjson::from_slice::<TwitterRef>(black_box(&bytes)).unwrap());
        }),
        ("parse", "Serde") => race(job, who, bytes.len(), ms, || {
            black_box(serde_json::from_str::<TwitterData>(black_box(&text)).unwrap());
        }),
        ("parse", "sonic-rs") => race(job, who, bytes.len(), ms, || {
            black_box(sonic_rs::from_slice::<TwitterData>(black_box(&bytes)).unwrap());
        }),
        ("parse_borrowed", "Serde") => race(job, who, bytes.len(), ms, || {
            black_box(serde_json::from_str::<TwitterRef>(black_box(&text)).unwrap());
        }),
        ("parse_borrowed", "sonic-rs") => race(job, who, bytes.len(), ms, || {
            black_box(sonic_rs::from_slice::<TwitterRef>(black_box(&bytes)).unwrap());
        }),
        // Every tweet a hundred times in a row, so that there is nothing to guess
        // wrong. Shows the average for one document.
        ("write_each", "boltjson") => {
            let data: TwitterData = serde_json::from_str(&text).unwrap();
            let copies: usize = args.get(5).map_or(data.statuses.len(), |n| n.parse().unwrap());
            let place = args.get(6).map_or("", |s| s);
            let mut sum = 0.0;
            for status in &data.statuses {
                let same = TwitterData { statuses: vec![status.clone(); copies] };
                // Where the tweets come from and where the text goes to can be in
                // the first cache, both on their own.
                let refs = |i: usize| match place {
                    "from_first" => &same.statuses[0],
                    _ => &same.statuses[i],
                };
                let whole = [Shuffled { statuses: (0..copies).map(refs).collect() }];
                let parts: Vec<Shuffled> = whole[0].statuses.chunks(4)
                    .map(|four| Shuffled { statuses: four.to_vec() }).collect();
                let mut buffer = boltjson::Buffer::new();
                let mut best = f64::MAX;
                for _ in 0..400 {
                    let start = Instant::now();
                    for _ in 0..4 {
                        for document in black_box(if place == "to_first" { &parts[..] } else { &whole }) {
                            black_box(buffer.write(document));
                        }
                    }
                    best = best.min(start.elapsed().as_nanos() as f64 / 4.0);
                }
                sum += best;
                if args[4] == "each" {
                    println!("{best:.1}");
                }
            }
            if args[4] == "each" {
                return;
            }
            let each = sum / data.statuses.len() as f64;
            println!("{job}\t{who}\t{}\t{each:.1}\t{each:.1}", serde_json::to_vec(&data).unwrap().len());
        }
        ("write_spread", "boltjson") => {
            let data: TwitterData = serde_json::from_str(&text).unwrap();
            let size = serde_json::to_vec(&data).unwrap().len();
            race_spread(job, who, size, ms, |room| {
                black_box(boltjson::lab::write_into(black_box(&data), room).unwrap());
            });
        }
        ("mixed_spread", "boltjson") => {
            let data: TwitterData = serde_json::from_str(&text).unwrap();
            let documents = shuffled(&data);
            let size: usize = documents.iter().map(|d| serde_json::to_vec(d).unwrap().len()).sum();
            let mut next = documents.iter().cycle();
            race_spread(job, who, size / documents.len(), ms, |room| {
                black_box(boltjson::lab::write_into(next.next().unwrap(), room).unwrap());
            });
        }
        ("write_mixed", _) => {
            let data: TwitterData = serde_json::from_str(&text).unwrap();
            let documents = shuffled(&data);
            let size: usize = documents.iter().map(|d| serde_json::to_vec(d).unwrap().len()).sum();
            let mut next = documents.iter().cycle();
            let mut out = Vec::new();
            let mut buffer = boltjson::Buffer::new();
            race(job, who, size / documents.len(), ms, || {
                let document = next.next().unwrap();
                match who {
                    "boltjson" => _ = black_box(buffer.write(document)),
                    "Serde" => {
                        out.clear();
                        serde_json::to_writer(&mut out, document).unwrap();
                        black_box(&out);
                    }
                    "sonic-rs" => {
                        out.clear();
                        sonic_rs::to_writer(&mut out, document).unwrap();
                        black_box(&out);
                    }
                    _ => panic!("unknown contender {who} for {job}"),
                }
            });
        }
        ("write", _) | ("write_reuse", _) | ("dump", _) => {
            let data: TwitterData = serde_json::from_str(&text).unwrap();
            let size = serde_json::to_string(&data).unwrap().len();
            let mut out = Vec::new();
            match (job, who) {
                ("dump", "Serde") => print!("{}", serde_json::to_string(&data).unwrap()),
                ("write", "boltjson") => race(job, who, size, ms, || {
                    black_box(boltjson::to_vec(black_box(&data)));
                }),
                ("write_reuse", "boltjson") => {
                    let mut buffer = boltjson::Buffer::new();
                    race(job, who, size, ms, || {
                        black_box(buffer.write(black_box(&data)));
                    })
                }
                ("write", "Serde") => race(job, who, size, ms, || {
                    black_box(serde_json::to_vec(black_box(&data)).unwrap());
                }),
                ("write", "sonic-rs") => race(job, who, size, ms, || {
                    black_box(sonic_rs::to_vec(black_box(&data)).unwrap());
                }),
                ("write_reuse", "Serde") => race(job, who, size, ms, || {
                    out.clear();
                    serde_json::to_writer(&mut out, black_box(&data)).unwrap();
                    black_box(&out);
                }),
                ("write_reuse", "sonic-rs") => race(job, who, size, ms, || {
                    out.clear();
                    sonic_rs::to_writer(&mut out, black_box(&data)).unwrap();
                    black_box(&out);
                }),
                _ => panic!("unknown contender {who} for {job}"),
            }
        }
        _ => panic!("unknown job {job} / contender {who}"),
    }
}
