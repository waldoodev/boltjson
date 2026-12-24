//! A document that comes in pieces is the same in the end as one that is there at once, and a
//! mistake in it is found as soon as nothing that comes after it could make it right.

#![no_main]

use std::mem;

use libfuzzer_sys::fuzz_target;
use boltjson::__open::{Builder, Live, Plain};
use boltjson::Error;
use serde_json::{Map, Value, json};

/// The value that is read, with everything around it that is still open.
#[derive(Default)]
struct Tree {
    done: Option<Value>,
    open: Vec<(Value, String)>,
    name: String,
}

impl Tree {
    fn add(&mut self, value: Value) {
        match self.open.last_mut() {
            Some((Value::Array(items), _)) => items.push(value),
            Some((Value::Object(members), _)) => {
                members.insert(mem::take(&mut self.name), value);
            }
            _ => self.done = Some(value),
        }
    }
}

impl Builder for Tree {
    type Error = Error;

    fn open(&mut self, is_object: bool) -> Result<(), Error> {
        let new = if is_object { Value::Object(Map::new()) } else { json!([]) };
        self.open.push((new, mem::take(&mut self.name)));
        Ok(())
    }

    fn close(&mut self) {
        let (value, name) = self.open.pop().expect("something is open");
        self.name = name;
        self.add(value);
    }

    fn name(&mut self, name: &str) -> Result<(), Error> {
        name.clone_into(&mut self.name);
        Ok(())
    }

    fn value(&mut self, value: Plain<'_>) -> Result<(), Error> {
        self.add(match value {
            Plain::Null => Value::Null,
            Plain::Bool(value) => json!(value),
            Plain::Whole(number) => json!(number),
            // Serde has no whole numbers of any size, and those that are too large for a float
            // are an error there.
            Plain::Large(digits) => serde_json::from_str(digits).unwrap_or_default(),
            Plain::Float(number) => json!(number),
            Plain::String(text) => json!(text),
        });
        Ok(())
    }
}

/// For Serde, `-0` is a float. Here it is the whole number 0, as in Python.
fn is_same(ours: &Value, theirs: &Value) -> bool {
    match (ours, theirs) {
        (Value::Array(ours), Value::Array(theirs)) => {
            ours.len() == theirs.len() && ours.iter().zip(theirs).all(|(a, b)| is_same(a, b))
        }
        (Value::Object(ours), Value::Object(theirs)) => {
            ours.len() == theirs.len()
                && ours.iter().zip(theirs).all(|(a, b)| a.0 == b.0 && is_same(a.1, b.1))
        }
        (Value::Number(a), Value::Number(b)) if a.as_f64() == Some(0.0) => b.as_f64() == Some(0.0),
        _ => ours == theirs,
    }
}

fuzz_target!(|input: (&str, u8)| {
    let (text, size) = (input.0, input.1 as usize % 16 + 1);
    let right = serde_json::from_str::<Value>(text);
    let (mut live, mut tree) = (Live::new(0), Tree::default());
    let mut result = Ok(());
    let mut end = 0;
    while end < text.len() && result.is_ok() {
        end = (end + size).min(text.len());
        while !text.is_char_boundary(end) {
            end += 1;
        }
        result = live.read(&text[..end], &mut tree);
    }
    if result.is_ok() {
        result = live.finish(text, &mut tree);
    }
    match right {
        Ok(right) => {
            result.expect("Serde can read this");
            assert!(live.end().is_some(), "all of it is there");
            let ours = tree.done.expect("all of it is there");
            assert!(is_same(&ours, &right), "{ours} is not {right}");
        }
        // Serde does not go deeper than 128 levels.
        Err(error) if error.to_string().starts_with("recursion limit") => {}
        Err(error) if error.to_string().starts_with("number out of range") => {}
        Err(_) => assert!(result.is_err() || live.end().is_none(), "Serde cannot read this"),
    }
});
