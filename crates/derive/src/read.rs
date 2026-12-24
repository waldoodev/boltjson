//! The code that reads a type from JSON.

use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use syn::{Error, GenericParam, Generics, Index, LifetimeParam, Result, Type, parse_quote};

use crate::model::{Container, Content, Default, Field, Shape, Tag, Variant};

/// So many names can be looked for at once.
const MOST_KEYS: usize = 64;

/// What goes into the `FromJson` of a type.
struct Code {
    memo: TokenStream,
    plain: TokenStream,
    size: TokenStream,
    /// The value that comes next, which `reader` and `memo` help to find.
    read: TokenStream,
    /// The value at `place`.
    convert: Option<TokenStream>,
}

/// What there is to know for reading fields, apart from the fields.
struct Rules<'a> {
    /// The struct or the variant.
    path: TokenStream,
    /// What the fields are that are missing.
    default: &'a Default,
    /// Unknown members are an error, except for this one.
    strict: bool,
    tag: Option<&'a str>,
}

pub fn expand(container: &Container) -> Result<TokenStream> {
    let mut generics = container.generics.clone();
    container.bind(&mut generics, &parse_quote!(__json::FromJson<'__json>), |f| !f.skip.read);
    container.bind(&mut generics, &parse_quote!(__json::Default), |field| {
        match (&field.default, &container.default) {
            (Default::Trait, _) => true,
            (Default::None, Default::None) => field.skip.read,
            _ => false,
        }
    });
    // The text lives at least as long as all that is borrowed from it.
    let mut json: LifetimeParam = parse_quote!('__json);
    json.bounds = generics.lifetimes().map(|param| param.lifetime.clone()).collect();
    generics.params.insert(0, GenericParam::Lifetime(json));

    let Code { memo, plain, size, read, convert } = match &container.content {
        Content::Struct(shape) => read_struct(container, shape)?,
        Content::Enum(variants, tag) => read_enum(container, variants, tag)?,
    };
    let convert = convert.map(|convert| {
        quote! {
            #[inline(always)]
            fn convert_json<__S: __json::Simd>(
                reader: &mut __json::Reader<'__json, __S>,
                place: __json::Place,
            ) -> __json::Result<Self> {
                __json::Ok(#convert)
            }
        }
    });
    let ident = container.ident;
    let (impl_generics, _, where_clause) = generics.split_for_impl();
    let (_, type_generics, _) = container.generics.split_for_impl();
    let key = read_key(container, &generics);
    Ok(container.wrap(quote! {
        #[automatically_derived]
        impl #impl_generics __json::FromJson<'__json> for #ident #type_generics #where_clause {
            type Memo = #memo;
            const PLAIN: bool = #plain;
            const SIZE: usize = #size;

            #[inline(always)]
            fn read_json<__S: __json::Simd>(
                reader: &mut __json::Reader<'__json, __S>,
                memo: &mut Self::Memo,
            ) -> __json::Result<Self> {
                __json::Ok(#read)
            }

            #convert
        }

        #key
    }))
}

/// Lets a type be the name of a member, if it can be one.
fn read_key(container: &Container, generics: &Generics) -> Option<TokenStream> {
    let mut generics = generics.clone();
    let value = match &container.content {
        Content::Enum(variants, Tag::Outside) if are_names(variants) => {
            quote!(<Self as __json::FromJson<'__json>>::convert_json(reader, name)?)
        }
        Content::Struct(Shape::Single(fields)) => {
            let ty = only(fields).ty;
            let bound = parse_quote!(#ty: __json::FromKey<'__json>);
            generics.make_where_clause().predicates.push(bound);
            let value = quote!(<#ty as __json::FromKey<'__json>>::from_key(reader, name)?);
            build(fields, &quote!(Self), &container.default, |_, _| value.clone())
        }
        _ => return None,
    };
    let ident = container.ident;
    let (impl_generics, _, where_clause) = generics.split_for_impl();
    let (_, type_generics, _) = container.generics.split_for_impl();
    Some(quote! {
        #[automatically_derived]
        impl #impl_generics __json::FromKey<'__json> for #ident #type_generics #where_clause {
            #[inline(always)]
            fn from_key<__S: __json::Simd>(
                reader: &mut __json::Reader<'__json, __S>,
                name: __json::Place,
            ) -> __json::Result<Self> {
                __json::Ok(#value)
            }
        }
    })
}

fn read_struct(container: &Container, shape: &Shape) -> Result<Code> {
    let rules = Rules {
        path: quote!(Self),
        default: &container.default,
        strict: container.strict,
        tag: None,
    };
    let (plain, convert) = match shape {
        Shape::Unit => {
            let null = convert_to(&parse_quote!(()));
            (quote!(true), Some(quote!({ #null; Self {} })))
        }
        Shape::Single(fields) => {
            let ty = only(fields).ty;
            let value = convert_to(ty);
            let value = build(fields, &rules.path, rules.default, |_, _| value.clone());
            (is_plain(ty), Some(value))
        }
        _ => (quote!(false), None),
    };
    let read = match shape {
        Shape::Unit => read_plain(),
        _ => read_shape(shape, &quote!((*memo)), &rules)?,
    };
    Ok(Code { memo: shape_memo(shape), plain, size: shape_size(shape), read, convert })
}

fn read_enum(container: &Container, variants: &[Variant], tag: &Tag) -> Result<Code> {
    let memos: Vec<_> = variants.iter().map(|variant| shape_memo(&variant.shape)).collect();
    let memo = nested(&memos);
    let sizes = variants.iter().map(|variant| shape_size(&variant.shape));
    let size = quote!(1 #(+ #sizes)*);

    let wanted = || variants.iter().enumerate().filter(|(_, variant)| !variant.skip.read);
    let path = |variant: &Variant| {
        let ident = variant.ident;
        quote!(Self::#ident)
    };
    let read = |i: usize, memo: TokenStream| {
        let (variant, at) = (&variants[i], nested_at(i, variants.len()));
        let tag = if let Tag::Inside(tag) = tag { Some(tag.as_str()) } else { None };
        let (default, strict) = (&Default::None, container.strict);
        let rules = Rules { path: path(variant), default, strict, tag };
        read_shape(&variant.shape, &quote!(#memo #at), &rules)
    };
    // Tells by `name` which variant it is and what to do then.
    let find = |code: &dyn Fn(usize, &Variant) -> Result<TokenStream>| {
        let mut arms = TokenStream::new();
        for (i, variant) in wanted().filter(|(_, variant)| !variant.other) {
            let (names, code) = (&variant.names.read, code(i, variant)?);
            arms.extend(quote!(#(#names)|* => #code,));
        }
        // This one stands for all other names.
        arms.extend(match wanted().find(|(_, variant)| variant.other) {
            Some((i, variant)) => {
                let code = code(i, variant)?;
                quote!(_ => #code,)
            }
            None => quote!(_ => return __json::Err(reader.unknown_variant(name)),),
        });
        Ok::<_, Error>(quote!(match &*__json::text(reader, name)? { #arms }))
    };

    Ok(match tag {
        Tag::Outside if are_names(variants) => {
            let value = find(&|_, variant| {
                let path = path(variant);
                Ok(quote!(#path {}))
            })?;
            Code {
                memo: quote!(()),
                plain: quote!(true),
                size: quote!(1),
                read: read_plain(),
                convert: Some(quote!({ let name = place; #value })),
            }
        }
        Tag::Outside => {
            let value = find(&|i, variant| {
                let value = read(i, quote!(memo))?;
                Ok(match variant.shape {
                    Shape::Unit if variant.other => {
                        let path = path(variant);
                        quote!({ if is_object { reader.plain_value()?; } #path {} })
                    }
                    Shape::Unit => {
                        let path = path(variant);
                        quote!(if is_object { #value } else { #path {} })
                    }
                    // Its name alone is not enough.
                    _ => quote!(if is_object { #value } else {
                        return __json::Err(reader.wrong(name));
                    }),
                })
            })?;
            let read = quote!({
                let (name, is_object) = reader.variant()?;
                let value = #value;
                if is_object { reader.variant_end()?; }
                value
            });
            Code { memo, plain: quote!(false), size, read, convert: None }
        }
        Tag::Inside(tag) => {
            let value = find(&|i, variant| match variant.shape {
                Shape::Unit => {
                    let path = path(variant);
                    Ok(quote!({ reader.object()?; #path {} }))
                }
                _ => read(i, quote!(memo.1)),
            })?;
            let keys = keys(&[tag], &[quote!(false)]);
            let read = quote!({
                let name = reader.tag(#keys, &mut memo.0, #tag)?;
                #value
            });
            let memo = quote!((__json::Layout, #memo));
            Code { memo, plain: quote!(false), size, read, convert: None }
        }
        Tag::Beside(tag, content) => {
            let value = find(&|i, variant| {
                if let Shape::Unit = variant.shape {
                    let path = path(variant);
                    return Ok(quote!({ reader.object()?; #path {} }));
                }
                let (keys, value) = (keys(&[content], &[quote!(false)]), read(i, quote!(memo.2))?);
                Ok(quote!({
                    let keys = #keys;
                    let walk = reader.go_to_member(keys, &mut memo.1, #content)?;
                    let value = #value;
                    reader.leave(keys, &mut memo.1, walk)?;
                    value
                }))
            })?;
            let keys = keys(&[tag], &[quote!(false)]);
            let read = quote!({
                let name = reader.tag(#keys, &mut memo.0, #tag)?;
                #value
            });
            let memo = quote!((__json::Layout, __json::Layout, #memo));
            Code { memo, plain: quote!(false), size, read, convert: None }
        }
        Tag::Nowhere => {
            // Simply try them all, one after the other.
            let (mut plain, mut reads, mut converts) =
                (quote!(true), TokenStream::new(), TokenStream::new());
            for (i, variant) in wanted() {
                let value = read(i, quote!(memo))?;
                reads.extend(quote! {
                    let value = __json::attempt(#[inline(always)] || __json::Ok(#value));
                    if let __json::Some(value) = value {
                        return __json::Ok(value);
                    }
                    reader.go_to(start);
                });
                let path = path(variant);
                let value = match &variant.shape {
                    Shape::Unit => {
                        let null = convert_to(&parse_quote!(()));
                        quote!({ #null; #path {} })
                    }
                    Shape::Single(fields) => {
                        let ty = only(fields).ty;
                        let is_plain = is_plain(ty);
                        plain.extend(quote!(&& #is_plain));
                        build(fields, &path, &Default::None, |_, _| convert_to(ty))
                    }
                    _ => {
                        plain.extend(quote!(&&false));
                        continue;
                    }
                };
                converts.extend(quote! {
                    let value = __json::attempt(#[inline(always)] || __json::Ok(#value));
                    if let __json::Some(value) = value {
                        return __json::Ok(value);
                    }
                });
            }
            let read_plain = read_plain();
            let read = quote!({
                if <Self as __json::FromJson<'__json>>::PLAIN {
                    return __json::Ok(#read_plain);
                }
                let start = reader.position();
                #reads
                return __json::Err(reader.no_variant());
            });
            let convert = quote!({
                if place.is_nowhere() {
                    return __json::Err(reader.wrong(place));
                }
                #converts
                return __json::Err(reader.unknown_variant(place));
            });
            Code { memo, plain, size, read, convert: Some(convert) }
        }
    })
}

/// All variants are nothing but names.
pub fn are_names(variants: &[Variant]) -> bool {
    variants.iter().all(|variant| matches!(variant.shape, Shape::Unit))
}

/// The one that is not skipped.
pub fn only<'a, 'b>(fields: &'b [Field<'a>]) -> &'b Field<'a> {
    fields.iter().find(|field| !field.is_skipped()).expect("there is one")
}

fn is_plain(ty: &Type) -> TokenStream {
    quote!(<#ty as __json::FromJson<'__json>>::PLAIN)
}

/// Finds out where the value is, and lets `convert_json` do the rest.
fn read_plain() -> TokenStream {
    let value = convert_to(&parse_quote!(Self));
    quote!({
        let place = reader.plain_value()?;
        #value
    })
}

/// Makes this type out of the value at `place`.
fn convert_to(ty: &Type) -> TokenStream {
    quote!(<#ty as __json::FromJson<'__json>>::convert_json(reader, place)?)
}

/// A struct or a variant. `value` has the code for all fields that are to be read.
fn build(
    fields: &[Field],
    path: &TokenStream,
    default: &Default,
    mut value: impl FnMut(usize, &Field) -> TokenStream,
) -> TokenStream {
    let values = fields.iter().enumerate().map(|(i, field)| {
        let (member, ty) = (&field.member, field.ty);
        let value = if field.skip.read {
            default_value(field, default)
                .unwrap_or_else(|| quote!(<#ty as __json::Default>::default()))
        } else {
            value(i, field)
        };
        quote!(#member: #value)
    });
    let values: Vec<_> = values.collect();
    let others = match default {
        Default::None => return quote!(#path { #(#values),* }),
        Default::Trait => quote!(<Self as __json::Default>::default()),
        Default::Function(function) => quote!(#function()),
    };
    quote!({
        let others: Self = #others;
        #path { #(#values),* }
    })
}

/// What a field is if it is missing, unless that is an error.
fn default_value(field: &Field, others: &Default) -> Option<TokenStream> {
    let (member, ty) = (&field.member, field.ty);
    match (&field.default, others) {
        (Default::Trait, _) => Some(quote!(<#ty as __json::Default>::default())),
        (Default::Function(function), _) => Some(quote!(#function())),
        (Default::None, Default::None) => None,
        (Default::None, _) => Some(quote!(others.#member)),
    }
}

/// The value that comes next. `memo` is where the memo for it is.
fn read_shape(shape: &Shape, memo: &TokenStream, rules: &Rules) -> Result<TokenStream> {
    let path = &rules.path;
    Ok(match shape {
        Shape::Unit => quote!({
            <() as __json::FromJson<'__json>>::read_json(reader, &mut ())?;
            #path {}
        }),
        Shape::Single(fields) => build(fields, path, rules.default, |_, field| {
            let ty = field.ty;
            quote!(__json::read_part::<Self, _, #ty>(reader, &mut #memo)?)
        }),
        Shape::List(fields) => {
            let mut counts = 0..;
            let value = build(fields, path, rules.default, |i, field| {
                let (ty, at) = (field.ty, nested_at(i, fields.len()));
                let count = counts.next().map(Literal::usize_unsuffixed);
                quote!({
                    reader.item(#count)?;
                    __json::read_part::<Self, _, #ty>(reader, &mut #memo #at)?
                })
            });
            quote!({
                reader.expect(b'[')?;
                let value = #value;
                reader.items_end()?;
                value
            })
        }
        Shape::Object(fields) => read_object(fields, memo, rules)?,
    })
}

fn read_object(fields: &[Field], memo: &TokenStream, rules: &Rules) -> Result<TokenStream> {
    let wanted = || fields.iter().enumerate().filter(|(_, field)| !field.skip.read);
    // All names, and which fields they belong to.
    let mut names: Vec<(&str, usize)> = Vec::new();
    for (i, field) in wanted() {
        for name in &field.names.read {
            if names.iter().any(|(other, _)| other == name) {
                let text = format!("there is another field with the name `{name}`");
                return Err(Error::new_spanned(&field.member, text));
            }
            names.push((name, i));
        }
    }
    let variable = |i: usize| format_ident!("field_{i}");
    let variables = wanted().map(|(i, field)| {
        let (variable, ty) = (variable(i), field.ty);
        quote!(let mut #variable: __json::Option<#ty> = __json::None;)
    });
    // Puts the fields together, once it is known where all of them are.
    let value = build(fields, &rules.path, rules.default, |i, field| {
        let (variable, ty, name) = (variable(i), field.ty, &field.names.read[0]);
        let slots = names.iter().enumerate().filter(|(_, (_, field))| *field == i);
        let mut slots = slots.map(|(slot, _)| Literal::usize_unsuffixed(slot));
        let first = slots.next();
        let missing = match default_value(field, rules.default) {
            Some(default) => quote! {
                if place.is_nowhere() {
                    #default
                } else {
                    __json::convert_part::<Self, _, #ty>(reader, place)?
                }
            },
            None => quote! {
                match __json::convert_part::<Self, _, #ty>(reader, place) {
                    __json::Ok(value) => value,
                    __json::Err(error) => {
                        return __json::Err(reader.name_missing(error, #name));
                    }
                }
            },
        };
        quote!(match #variable {
            __json::Some(value) => value,
            __json::None => {
                let place = places[#first] #(.or(places[#slots]))*;
                #missing
            }
        })
    });
    if rules.strict {
        // The tag is no field, but it is allowed.
        names.extend(rules.tag.map(|tag| (tag, fields.len())));
    } else if names.is_empty() {
        return Ok(quote!({ reader.object()?; #value }));
    }

    let plain = names.iter().map(|&(_, i)| match fields.get(i) {
        Some(field) => is_plain(field.ty),
        None => quote!(true),
    });
    let plain: Vec<_> = plain.collect();
    let arms = names.iter().zip(&plain).enumerate().map(|(slot, (&(_, i), plain))| {
        let field = fields.get(i)?;
        let (variable, ty, at) = (variable(i), field.ty, nested_at(i, fields.len()));
        let slot = Literal::usize_unsuffixed(slot);
        let value = quote!(__json::read_part::<Self, _, #ty>(reader, &mut #memo.1 #at)?);
        let keep = if field.names.read.len() == 1 {
            quote!(#variable = __json::Some(#value))
        } else {
            // The first one counts.
            quote!({ let value = #value; #variable.get_or_insert(value); })
        };
        Some(quote!(#slot if !#plain => #keep,))
    });
    let (count, texts) = (names.len(), names.iter().map(|(name, _)| *name).collect::<Vec<_>>());
    let (enter, next) = if rules.strict || count > MOST_KEYS {
        let parts = texts.chunks(MOST_KEYS).zip(plain.chunks(MOST_KEYS));
        let parts: Vec<_> = parts.map(|(names, plain)| keys(names, plain)).collect();
        let (strict, len) = (rules.strict, parts.len());
        (
            quote! {
                let parts: [&'static __json::Keys; #len] = [#(#parts),*];
                let mut found = [0u64; #len];
                reader.expect(b'{')?;
            },
            quote!(reader.walk_slowly(&parts, #strict, &mut found, &mut places)?),
        )
    } else {
        let keys = keys(&texts, &plain);
        (
            quote! {
                let keys = #keys;
                let mut walk = reader.enter(keys, &mut #memo.0)?;
            },
            quote!(reader.walk(keys, &mut #memo.0, &mut walk, &mut places)?),
        )
    };
    Ok(quote!({
        let mut places = [__json::Place::NOWHERE; #count + 1];
        #(#variables)*
        #enter
        while let __json::Some(slot) = #next {
            match slot {
                #(#arms)*
                _ => {}
            }
        }
        #value
    }))
}

/// The names to look for, prepared at compile time.
fn keys(names: &[&str], plain: &[TokenStream]) -> TokenStream {
    let count = names.len();
    quote!({
        let keys: &'static __json::Keys<[__json::Key; #count]> =
            const { &__json::Keys::new([#(#names),*], [#(#plain),*]) };
        keys
    })
}

fn shape_memo(shape: &Shape) -> TokenStream {
    let memo = |field: &Field| {
        if field.skip.read {
            return quote!(());
        }
        let ty = field.ty;
        quote!(<#ty as __json::FromJson<'__json>>::Memo)
    };
    match shape {
        Shape::Unit => quote!(()),
        Shape::Single(fields) => memo(only(fields)),
        Shape::List(fields) => nested(&fields.iter().map(memo).collect::<Vec<_>>()),
        Shape::Object(fields) => {
            let fields = nested(&fields.iter().map(memo).collect::<Vec<_>>());
            quote!((__json::Layout, #fields))
        }
    }
}

fn shape_size(shape: &Shape) -> TokenStream {
    let sizes = shape.fields().iter().filter(|field| !field.skip.read).map(|field| {
        let ty = field.ty;
        quote!(+ <#ty as __json::FromJson<'__json>>::SIZE)
    });
    if let Shape::Single(_) = shape { quote!(0 #(#sizes)*) } else { quote!(1 #(#sizes)*) }
}

/// Tuples only have a `Default` up to this length.
const LONGEST: usize = 12;

/// A tuple of all these types, or a tuple of tuples if there are many.
fn nested(types: &[TokenStream]) -> TokenStream {
    if types.len() <= LONGEST {
        return quote!((#(#types,)*));
    }
    let parts = types.chunks(part_len(types.len())).map(nested);
    quote!((#(#parts,)*))
}

/// How many types go into each part of such a tuple.
fn part_len(count: usize) -> usize {
    let mut len = LONGEST;
    while len * LONGEST < count {
        len *= LONGEST;
    }
    len
}

/// Where type `i` out of `count` is in there.
fn nested_at(mut i: usize, mut count: usize) -> TokenStream {
    let mut path = TokenStream::new();
    while count > LONGEST {
        let len = part_len(count);
        let part = Index::from(i / len);
        path.extend(quote!(.#part));
        count = len.min(count - i / len * len);
        i %= len;
    }
    let last = Index::from(i);
    path.extend(quote!(.#last));
    path
}
