//! The derive macros of boltjson. Use them through that crate.
#![forbid(unsafe_code)]

mod model;
mod names;
mod read;
mod write;

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

use crate::model::Container;

/// Lets a type be read from JSON.
///
/// Attributes that start with `#[json(...)]` change how that is done. They are the
/// same as those of Serde, and `#[serde(...)]` is understood as well.
#[proc_macro_derive(FromJson, attributes(json, serde))]
pub fn from_json(input: TokenStream) -> TokenStream {
    expand(parse_macro_input!(input), read::expand)
}

/// Lets a type be written as JSON.
///
/// Attributes that start with `#[json(...)]` change how that is done. They are the
/// same as those of Serde, and `#[serde(...)]` is understood as well.
#[proc_macro_derive(ToJson, attributes(json, serde))]
pub fn to_json(input: TokenStream) -> TokenStream {
    expand(parse_macro_input!(input), write::expand)
}

fn expand(
    input: DeriveInput,
    write_code: fn(&Container) -> syn::Result<proc_macro2::TokenStream>,
) -> TokenStream {
    let code = Container::new(&input).and_then(|container| write_code(&container));
    code.unwrap_or_else(syn::Error::into_compile_error).into()
}
