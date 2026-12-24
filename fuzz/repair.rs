//! Whatever the text is, the repair ends, and what comes out of it is valid.

#![no_main]

use libfuzzer_sys::fuzz_target;
use boltjson::ErrorKind;
use serde::de::IgnoredAny;

fuzz_target!(|text: &str| {
    let json = match boltjson::repair(text) {
        Ok(json) => json,
        Err(error) => {
            assert!(matches!(error.kind, ErrorKind::NoJson | ErrorKind::TooDeep), "{error}");
            return;
        }
    };
    let again = boltjson::repair(&json).expect("this was repaired already");
    assert_eq!(again, json, "valid text stays as it is");
    if json.bytes().filter(|byte| matches!(byte, b'[' | b'{')).count() < 120 {
        serde_json::from_str::<IgnoredAny>(&json).expect("Serde can read it too");
    }
});
