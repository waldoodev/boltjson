//! Small documents, where the work around the reading and writing counts most. The types are those
//! of bench/cpp/small.h.

// `black_box` makes sure that all of them are read, but the compiler does not count that.
#![expect(dead_code)]

use std::borrow::Cow;
use std::hint::black_box;

use boltjson::{FromJson, ToJson};
use serde::{Deserialize, Serialize};

use crate::numbers::both;
use crate::race;

#[derive(Serialize, Deserialize, FromJson, ToJson, PartialEq)]
struct User {
    id: u64,
    name: String,
    email: String,
    active: bool,
}

/// A question for a language model.
#[derive(Serialize, Deserialize, FromJson, ToJson, PartialEq)]
struct Chat {
    model: String,
    messages: Vec<Message>,
    temperature: f64,
    max_tokens: u64,
    stream: bool,
}

#[derive(Serialize, Deserialize, FromJson, ToJson, PartialEq)]
struct Message {
    role: String,
    content: String,
}

/// The same without memory of its own for each string.
#[derive(Deserialize, FromJson)]
struct UserRef<'a> {
    id: u64,
    #[serde(borrow)]
    name: Cow<'a, str>,
    #[serde(borrow)]
    email: Cow<'a, str>,
    active: bool,
}

#[derive(Deserialize, FromJson)]
struct ChatRef<'a> {
    #[serde(borrow)]
    model: Cow<'a, str>,
    #[serde(borrow)]
    messages: Vec<MessageRef<'a>>,
    temperature: f64,
    max_tokens: u64,
    stream: bool,
}

#[derive(Deserialize, FromJson)]
struct MessageRef<'a> {
    #[serde(borrow)]
    role: Cow<'a, str>,
    #[serde(borrow)]
    content: Cow<'a, str>,
}

/// Reads documents whose strings stay where they are.
macro_rules! borrowed {
    ($type:ident, $job:expr, $who:expr, $text:expr, $ms:expr) => {{
        let mut arena = boltjson::Arena::new();
        race($job, $who, $text.len(), $ms, || match $who {
            "boltjson" => {
                arena.reset();
                let bytes = black_box($text.as_bytes());
                black_box(boltjson::from_slice_in::<$type>(bytes, &arena).unwrap());
            }
            "Serde" => {
                black_box(serde_json::from_str::<$type>(black_box($text)).unwrap());
            }
            "sonic-rs" => {
                black_box(sonic_rs::from_slice::<$type>(black_box($text.as_bytes())).unwrap());
            }
            _ => panic!("unknown contender {}", $who),
        });
    }};
}

/// Does the job if it is one of these.
pub fn run(job: &str, who: &str, text: &str, ms: f64) -> bool {
    match job {
        "parse_borrowed_user" => borrowed!(UserRef, job, who, text, ms),
        "parse_borrowed_chat" => borrowed!(ChatRef, job, who, text, ms),
        _ => match job.rsplit_once('_') {
            Some((job, "user")) => both::<User>(job, who, text, ms),
            Some((job, "chat")) => both::<Chat>(job, who, text, ms),
            _ => return false,
        },
    }
    true
}
