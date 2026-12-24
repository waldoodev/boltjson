//! What Serde can read, this library reads to the same value.
//!
//! The other way round there are some differences on purpose, so that is not checked here.

#![no_main]

use std::collections::BTreeMap;
use std::fmt::Debug;

use libfuzzer_sys::fuzz_target;
use boltjson::FromJson;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

#[derive(Debug, PartialEq, Deserialize, FromJson)]
struct Thing {
    id: u64,
    small: Option<i8>,
    name: Option<String>,
    #[serde(default)]
    is_new: bool,
    #[serde(default)]
    price: f64,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    counts: BTreeMap<String, Option<i64>>,
}

fuzz_target!(|text: &[u8]| {
    check::<Vec<f64>>(text);
    check::<Vec<Vec<i64>>>(text);
    check::<Vec<Option<bool>>>(text);
    check::<BTreeMap<String, String>>(text);
    check::<(u8, String, f64)>(text);
    // Serde also reads a struct from a list. This library does not.
    if serde_json::from_slice::<Map<String, Value>>(text).is_ok() {
        check::<Thing>(text);
    }
});

fn check<'a, T: FromJson<'a> + DeserializeOwned + PartialEq + Debug>(text: &'a [u8]) {
    let ours = boltjson::from_slice::<T>(text);
    if let Ok(theirs) = serde_json::from_slice::<T>(text) {
        assert_eq!(ours.expect("Serde can read this"), theirs);
    }
}
