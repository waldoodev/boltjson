//! Documents with many numbers. The types are those of bench/cpp/numbers.h.

use std::hint::black_box;
use std::str::FromStr;

use boltjson::{FromJson, ToJson};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::race;

/// Coordinates.
#[derive(Serialize, Deserialize, FromJson, ToJson, PartialEq)]
struct Canada {
    features: Vec<Feature>,
}

#[derive(Serialize, Deserialize, FromJson, ToJson, PartialEq)]
struct Feature {
    geometry: Geometry,
}

#[derive(Serialize, Deserialize, FromJson, ToJson, PartialEq)]
struct Geometry {
    coordinates: Vec<Vec<[f64; 2]>>,
}

/// What AI services send for a text.
#[derive(Serialize, Deserialize, FromJson, ToJson, PartialEq)]
struct Vectors {
    data: Vec<Embedding>,
}

#[derive(Serialize, Deserialize, FromJson, ToJson, PartialEq)]
struct Embedding {
    index: u64,
    embedding: Vec<f32>,
}

trait Numbers {
    /// How many of the floats are not the nearest ones to what the text says.
    fn count_wrong(&self, text: &str) -> usize;
}

impl Numbers for Canada {
    fn count_wrong(&self, text: &str) -> usize {
        let rings = self.features.iter().flat_map(|feature| &feature.geometry.coordinates);
        count_wrong(rings.flatten().flatten().copied(), text)
    }
}

impl Numbers for Vectors {
    fn count_wrong(&self, text: &str) -> usize {
        let parts = text.split("\"embedding\":").skip(1);
        let each = self.data.iter().zip(parts);
        each.map(|(data, text)| {
            let end = text.find(']').unwrap();
            count_wrong(data.embedding.iter().copied(), &text[..end])
        })
        .sum()
    }
}

/// Compares numbers with what the standard library says about each of them.
fn count_wrong<T: FromStr + PartialEq>(numbers: impl Iterator<Item = T>, text: &str) -> usize {
    let is_part = |c: char| c.is_ascii_digit() || "+-.eE".contains(c);
    let is_number = |part: &&str| part.contains(|c: char| c.is_ascii_digit());
    let texts: Vec<_> = text.split(|c| !is_part(c)).filter(is_number).collect();
    let numbers: Vec<_> = numbers.collect();
    assert_eq!(numbers.len(), texts.len());
    let pairs = numbers.into_iter().zip(texts);
    pairs.filter(|(number, text)| text.parse().ok().as_ref() != Some(number)).count()
}

/// Does the job if it is one of these.
pub fn run(job: &str, who: &str, text: &str, ms: f64) -> bool {
    match job.rsplit_once('_') {
        Some((job, "canada")) => go::<Canada>(job, who, text, ms),
        Some((job, "vectors")) => go::<Vectors>(job, who, text, ms),
        _ => return false,
    }
    true
}

fn go<T>(job: &str, who: &str, text: &str, ms: f64)
where
    T: Serialize + DeserializeOwned + for<'a> FromJson<'a> + ToJson + PartialEq + Numbers,
{
    if job != "check" {
        return both::<T>(job, who, text, ms);
    }
    let data: T = serde_json::from_str(text).unwrap();
    for _ in 0..5 {
        let wrong = boltjson::from_slice::<T>(text.as_bytes()).unwrap().count_wrong(text);
        assert!(wrong == 0, "{wrong} numbers are wrong");
    }
    // Numbers can be written in different ways, but have to stay the same.
    assert!(boltjson::from_slice::<T>(&boltjson::to_vec(&data)).unwrap() == data);
    // Serde only finds the nearest one each time if it is built with an option that
    // makes it slower.
    println!("all numbers are right, {} of Serde's are not", data.count_wrong(text));
}

/// Reads or writes one kind of document.
pub fn both<T>(job: &str, who: &str, text: &str, ms: f64)
where
    T: Serialize + DeserializeOwned + for<'a> FromJson<'a> + ToJson + PartialEq,
{
    let bytes = text.as_bytes();
    let data: T = serde_json::from_str(text).unwrap();
    let written = serde_json::to_vec(&data).unwrap();
    match (job, who) {
        ("parse", "boltjson") => race(job, who, bytes.len(), ms, || {
            black_box(boltjson::from_slice::<T>(black_box(bytes)).unwrap());
        }),
        ("parse", "Serde") => race(job, who, bytes.len(), ms, || {
            black_box(serde_json::from_str::<T>(black_box(text)).unwrap());
        }),
        ("parse", "sonic-rs") => race(job, who, bytes.len(), ms, || {
            black_box(sonic_rs::from_slice::<T>(black_box(bytes)).unwrap());
        }),
        ("write", "boltjson") => {
            let mut buffer = boltjson::Buffer::new();
            let size = buffer.write(&data).len();
            race(job, who, size, ms, || {
                black_box(buffer.write(black_box(&data)));
            })
        }
        ("write", _) => {
            let mut out = Vec::new();
            race(job, who, written.len(), ms, || {
                out.clear();
                match who {
                    "Serde" => serde_json::to_writer(&mut out, black_box(&data)).unwrap(),
                    "sonic-rs" => sonic_rs::to_writer(&mut out, black_box(&data)).unwrap(),
                    _ => panic!("unknown contender {who}"),
                }
                black_box(&out);
            })
        }
        _ => panic!("unknown job {job} / contender {who}"),
    }
}
