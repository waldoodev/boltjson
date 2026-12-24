//! What this library writes is the same as what Serde writes, byte by byte.

#![no_main]

use std::collections::BTreeMap;

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use boltjson::{Buffer, ToJson};
use serde::Serialize;

#[derive(Debug, Arbitrary, Serialize, ToJson)]
struct Thing {
    text: String,
    is_new: bool,
    number: i64,
    large: u64,
    price: f64,
    single: f32,
    letter: char,
    maybe: Option<String>,
    // Each kind of number has code of its own for lists.
    list: Vec<i32>,
    tiny: Vec<i8>,
    bytes: Vec<u8>,
    long: Vec<i64>,
    longest: Vec<u64>,
    flags: Vec<bool>,
    prices: Vec<f64>,
    singles: Vec<f32>,
    pairs: Vec<(u8, String)>,
    map: BTreeMap<String, Vec<Option<bool>>>,
}

fuzz_target!(|things: Vec<Thing>| {
    let right = serde_json::to_vec(&things).expect("Serde can write this");
    assert_eq!(boltjson::to_vec(&things), right);
    // The second time, the buffer is large enough from the start.
    let mut buffer = Buffer::new();
    assert_eq!(buffer.write(&things), right);
    assert_eq!(buffer.write(&things), right);
});
