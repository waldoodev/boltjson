//! Fast JSON, without any unsafe code in this crate. The compiler makes sure of that.
//!
//! ```
//! use boltjson::{FromJson, ToJson};
//!
//! #[derive(Debug, FromJson, ToJson)]
//! struct City {
//!     name: String,
//!     people: u64,
//!     #[json(default)]
//!     rivers: Vec<String>,
//! }
//!
//! let city: City = boltjson::from_str(r#"{"name": "Wrocław", "people": 673923}"#)?;
//! assert_eq!(city.people, 673_923);
//! assert_eq!(boltjson::to_string(&city), r#"{"name":"Wrocław","people":673923,"rivers":[]}"#);
//! # Ok::<(), boltjson::Error>(())
//! ```
//!
//! # Types
//!
//! The derive macros work for structs and enums, with and without type parameters. They know the
//! attributes of Serde, as `#[json(...)]` and also as `#[serde(...)]`, so a type can have both:
//!
//! - on a type: `rename_all`, `rename_all_fields`, `default`, `tag`, `content`, `untagged`,
//!   `transparent`, `deny_unknown_fields`
//! - on a field: `rename`, `alias`, `default`, `skip`, `skip_serializing`, `skip_deserializing`,
//!   `skip_serializing_if`, `borrow`
//! - on a variant: `rename`, `alias`, `rename_all`, `skip`, `other`
//!
//! Not there yet: `flatten`, `with`, `from`, `into`, `try_from`, and a value that can be anything.
//! Whatever is not known is an error when you compile it, never something that is left out in
//! silence.
//!
//! # Speed
//!
//! Strings that are borrowed from the text (`&str`, `Cow<str>`) are faster than new ones. To write
//! many values, keep a [`Buffer`]. To read many documents that you throw away again, keep an
//! [`Arena`].
//!
//! # Broken text
//!
//! [`repair`] makes valid JSON out of what a language model wrote:
//!
//! ```
//! let answer = "Sure! Here it is: {name: 'Ada', tags: ['math', 'code',], done: Tru";
//! assert_eq!(boltjson::repair(answer)?, r#"{"name": "Ada", "tags": ["math", "code"], "done": true}"#);
//! # Ok::<(), boltjson::Error>(())
//! ```
//!
//! # What is different from Serde
//!
//! - A member that is there twice is no error. For a struct the first one counts, for a map the
//!   last one.
//! - Structs are only read from objects, not from lists.
//! - A number that is too large for an `f32` is an error, not infinity.
//! - `-0` is the whole number 0 for an integer.
//! - NaN and infinity are written as `null`, because JSON has nothing else for them.
//! - Members that nobody asked for are only checked as far as it takes to find their end.
#![forbid(unsafe_code)]

// The code that the derive macros write looks for us under this name.
extern crate self as boltjson;

mod error;
#[doc(hidden)]
pub mod lab;
mod live;
mod read;
mod repair;
mod simd;
mod write;

#[cfg(feature = "derive")]
pub use boltjson_derive::{FromJson, ToJson};
pub use error::{Error, ErrorKind, Result};
pub use read::arena::Arena;
pub use read::memo::forget;
pub use read::{FromJson, FromKey, from_slice, from_slice_in, from_str, from_str_in};
pub use repair::repair;
pub use write::{Buffer, ToJson, ToKey, to_string, to_vec};

// These tests also run in here, because the tables of the reader are very small then.
#[cfg(test)]
#[path = "../tests/open.rs"]
mod crowded_documents;
#[cfg(test)]
#[path = "../tests/wants.rs"]
mod crowded_types;

/// The code in the README has to work.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

/// What other languages need to read documents into their own types of values, and to write
/// such values.
#[doc(hidden)]
pub mod __open {
    pub use crate::live::{Builder, Live, Plain};
    pub use crate::read::arrays::{Numbers, Pack};
    pub use crate::read::check::{is_json, mistake};
    pub use crate::read::open::{Ahead, Document, Maker, Memory, Spaces, hash, read};
    pub use crate::read::path::{Found, Step, follow, path};
    pub use crate::read::utf16::Wide;
    pub use crate::repair::{
        end_of_thoughts, is_doubtful, repair_and_look, repair_broken, start_of_document,
        without_last_breaks,
    };
    pub use crate::simd::Simd;
    pub use crate::write::open::{
        LARGEST_WHOLE, Room, SMALL, Walker, has_numbers, put_float, put_small, put_tiny, put_whole,
        write, write_float, write_numbers, write_small,
    };
    pub use crate::write::short::{SHORT, ShortRoom, put_short, put_short_here};
    pub use crate::write::strings::{put_text, write_text};
    pub use crate::write::wide::{Character, put_wide, write_wide};
    pub use crate::write::{Gap, Out, Sink, Stage, ToJson, Window};
}

/// What the code that the derive macros write needs.
#[doc(hidden)]
pub mod __private {
    pub use std::default::Default;
    pub use std::option::Option::{self, None, Some};
    pub use std::result::Result as Outcome;
    pub use std::result::Result::{Err, Ok};

    pub use crate::error::Result;
    pub use crate::read::keys::{Key, Keys};
    pub use crate::read::layout::Layout;
    pub use crate::read::reader::{Place, Reader, Walk};
    pub use crate::read::{FromJson, FromKey, attempt, convert_part, read_part, text};
    pub use crate::simd::Simd;
    pub use crate::write::{Gap, Lead, Out, ToJson, ToKey, Word, put_comma, write_inside};
}
