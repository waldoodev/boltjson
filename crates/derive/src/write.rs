//! The code that writes a type as JSON.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Generics, Result, Type, parse_quote};

use crate::model::{Container, Content, Field, Shape, Tag, Variant};
use crate::names::escaped;
use crate::read::{are_names, only};

/// So much known text is always written in one go.
const LONGEST: usize = 96;

/// What goes into the `ToJson` of a type.
struct Code {
    start: TokenStream,
    end: TokenStream,
    plain: TokenStream,
    /// Whether all values are objects.
    object: TokenStream,
    size: TokenStream,
    /// Writes `before` and then the value, and tells where to go on.
    write: TokenStream,
}

pub fn expand(container: &Container) -> Result<TokenStream> {
    let mut generics = container.generics.clone();
    container.bind(&mut generics, &parse_quote!(__json::ToJson), |field| !field.skip.write);
    let Code { start, end, plain, object, size, write } = match &container.content {
        Content::Struct(shape) => write_struct(shape),
        Content::Enum(variants, tag) => write_enum(variants, tag),
    };
    let ident = container.ident;
    let (impl_generics, _, where_clause) = generics.split_for_impl();
    let (_, type_generics, _) = container.generics.split_for_impl();
    let key = write_key(container, &generics);
    Ok(container.wrap(quote! {
        #[automatically_derived]
        impl #impl_generics __json::ToJson for #ident #type_generics #where_clause {
            const START: __json::Gap = #start;
            const END: __json::Gap = #end;
            const PLAIN: bool = #plain;
            const OBJECT: bool = #object;
            const SIZE: usize = #size;

            #[inline(always)]
            fn write_json<__S: __json::Simd, __O: __json::Out>(
                &self,
                simd: __S,
                before: &__json::Gap,
                out: &mut __O,
                at: usize,
            ) -> __json::Outcome<usize, __O::Full> {
                #write
            }
        }

        #key
    }))
}

/// Lets a type be the name of a member, if it can be one.
fn write_key(container: &Container, generics: &Generics) -> Option<TokenStream> {
    let mut generics = generics.clone();
    let write = match &container.content {
        Content::Enum(variants, Tag::Outside) if are_names(variants) => {
            quote!(__json::ToJson::write_json(self, simd, before, out, at))
        }
        Content::Struct(Shape::Single(fields)) => {
            let (ty, member) = (only(fields).ty, &only(fields).member);
            // Without a lifetime, this would be an error if it is not the case.
            let bound = parse_quote!(for<'__key> #ty: __json::ToKey);
            generics.make_where_clause().predicates.push(bound);
            quote!(__json::ToKey::write_key(&self.#member, simd, before, out, at))
        }
        _ => return None,
    };
    let ident = container.ident;
    let (impl_generics, _, where_clause) = generics.split_for_impl();
    let (_, type_generics, _) = container.generics.split_for_impl();
    Some(quote! {
        #[automatically_derived]
        impl #impl_generics __json::ToKey for #ident #type_generics #where_clause {
            #[inline(always)]
            fn write_key<__S: __json::Simd, __O: __json::Out>(
                &self,
                simd: __S,
                before: &__json::Gap,
                out: &mut __O,
                at: usize,
            ) -> __json::Outcome<usize, __O::Full> {
                #write
            }
        }
    })
}

/// Puts the code together that writes one value after the other.
///
/// Text that is known by now waits here until something has to be written whose
/// text is not known. This way, all of it goes into one piece with that.
struct Writer<'a> {
    /// What the caller writes at the start, once that is known.
    start: Option<TokenStream>,
    waiting: Vec<Part<'a>>,
    code: TokenStream,
}

enum Part<'a> {
    Text(String),
    /// What all values of this type end with.
    End(&'a Type),
}

impl<'a> Writer<'a> {
    /// For a type with a start of its own, which is part of `before`.
    fn new() -> Self {
        Writer { start: None, waiting: Vec::new(), code: TokenStream::new() }
    }

    /// For what comes after `before`, when that has been written.
    fn inside() -> Self {
        Writer { start: Some(TokenStream::new()), ..Writer::new() }
    }

    fn text(&mut self, mut text: &str) {
        while !text.is_empty() {
            let waiting = self.waiting.iter().map(|part| match part {
                Part::Text(text) => text.len(),
                Part::End(_) => 0,
            });
            let waiting: usize = waiting.sum();
            let mut len = text.len().min(LONGEST);
            while !text.is_char_boundary(len) {
                len -= 1;
            }
            if waiting + len > LONGEST {
                self.flush();
            }
            let (first, rest) = text.split_at(len);
            match self.waiting.last_mut() {
                Some(Part::Text(last)) => last.push_str(first),
                _ => self.waiting.push(Part::Text(first.to_owned())),
            }
            text = rest;
        }
    }

    fn take_waiting(&mut self) -> TokenStream {
        let parts = self.waiting.drain(..).map(|part| match part {
            Part::Text(text) => quote!(&__json::Gap::new(#text)),
            Part::End(ty) => quote!(&<#ty as __json::ToJson>::END),
        });
        quote!(&[#(#parts),*])
    }

    /// Writes all that is waiting.
    fn flush(&mut self) {
        if self.start.is_some() && self.waiting.is_empty() {
            return;
        }
        let parts = self.take_waiting();
        let gap = quote!(__json::Gap::join(#parts));
        self.code.extend(match self.start {
            Some(_) => quote!(let at = const { &#gap }.put_any(out, at)?;),
            None => quote!(let at = before.put(out, at)?;),
        });
        self.start.get_or_insert(gap);
    }

    /// Writes a value along with what is waiting. Its end then waits as well.
    fn value(&mut self, ty: &'a Type, value: &TokenStream) {
        let parts = self.take_waiting();
        let lead = quote!(__json::Lead::new::<#ty>(#parts));
        self.code.extend(match self.start {
            Some(_) => quote!(let at = const { &#lead }.write::<Self, _, _, _>(simd, #value, out, at)?;),
            None => {
                quote!(let at = const { &#lead }.write_first::<Self, _, _, _>(simd, #value, before, out, at)?;)
            }
        });
        self.start.get_or_insert(quote!(#lead.gap));
        self.waiting.push(Part::End(ty));
    }

    /// Writes the fields of a struct or of a variant with commas between them.
    /// `has_some` tells whether there is something before the first one already.
    fn fields(&mut self, fields: &'a [Field], values: &[TokenStream], has_some: bool) {
        // If it depends on the values, then `some` will know at run time.
        let (mut has_some, mut depends) = (has_some, false);
        for (field, value) in fields.iter().zip(values).filter(|(field, _)| !field.skip.write) {
            let name = match field.member {
                syn::Member::Named(_) => format!("\"{}\":", escaped(&field.names.write)),
                syn::Member::Unnamed(_) => String::new(),
            };
            let Some(skip_if) = &field.skip_if else {
                if depends && !has_some {
                    self.code.extend(quote!(let at = __json::put_comma(some, out, at)?;));
                } else if has_some {
                    self.text(",");
                }
                self.text(&name);
                self.value(field.ty, value);
                has_some = true;
                continue;
            };
            self.flush();
            let mut inner = Writer::inside();
            if has_some {
                inner.text(",");
            } else if depends {
                inner.code.extend(quote!(let at = __json::put_comma(some, out, at)?;));
            }
            inner.text(&name);
            inner.value(field.ty, value);
            inner.flush();
            let write = inner.code;
            let is_first = !depends && !has_some;
            depends |= !has_some;
            let note = (!has_some).then(|| quote!(some = true;));
            let start = is_first.then(|| quote!(let mut some = false;));
            self.code.extend(quote! {
                #start
                let at = if #skip_if(#value) {
                    at
                } else {
                    #write
                    #note
                    at
                };
            });
        }
    }

    /// Writes a value the way its shape says.
    fn shape(&mut self, shape: &'a Shape, values: &[TokenStream]) {
        let (open, close) = match shape {
            Shape::Unit => return self.text("null"),
            Shape::Single(fields) => {
                let (field, value) =
                    fields.iter().zip(values).find(|(f, _)| !f.is_skipped()).expect("there is one");
                return self.value(field.ty, value);
            }
            Shape::List(_) => ("[", "]"),
            Shape::Object(_) => ("{", "}"),
        };
        self.text(open);
        self.fields(shape.fields(), values, false);
        if self.start.is_none() {
            // It has no fields, or none that are always there.
            self.flush();
        }
        self.text(close);
    }
}

fn write_struct(shape: &Shape) -> Code {
    let values = shape.fields().iter().map(|field| {
        let member = &field.member;
        quote!(&self.#member)
    });
    let mut writer = Writer::new();
    writer.shape(shape, &values.collect::<Vec<_>>());
    if writer.start.is_none() {
        writer.flush();
    }
    let end = writer.take_waiting();
    let Writer { start, code, .. } = writer;
    let plain = match shape {
        Shape::Unit => quote!(true),
        Shape::Single(fields) => {
            let ty = only(fields).ty;
            quote!(<#ty as __json::ToJson>::PLAIN)
        }
        _ => quote!(false),
    };
    Code {
        start: start.expect("something has been written"),
        end: quote!(__json::Gap::join(#end)),
        plain,
        object: is_object(shape),
        size: shape_size(shape),
        write: quote! {
            #code
            __json::Ok(at)
        },
    }
}

fn is_object(shape: &Shape) -> TokenStream {
    match shape {
        Shape::Unit | Shape::List(_) => quote!(false),
        Shape::Object(_) => quote!(true),
        Shape::Single(fields) => {
            let ty = only(fields).ty;
            quote!(<#ty as __json::ToJson>::OBJECT)
        }
    }
}

fn shape_size(shape: &Shape) -> TokenStream {
    let sizes = shape.fields().iter().filter(|field| !field.skip.write).map(|field| {
        let ty = field.ty;
        quote!(<#ty as __json::ToJson>::SIZE)
    });
    if let Shape::Single(_) = shape { quote!(#(#sizes)*) } else { quote!(1 #(+ #sizes)*) }
}

fn write_enum(variants: &[Variant], tag: &Tag) -> Code {
    if variants.is_empty() {
        return Code {
            start: quote!(__json::Gap::NONE),
            end: quote!(__json::Gap::NONE),
            plain: quote!(true),
            object: quote!(false),
            size: quote!(1),
            write: quote!(match *self {}),
        };
    }
    if matches!(tag, Tag::Outside) && are_names(variants) {
        return write_names(variants);
    }
    let arms = variants.iter().map(|variant| {
        let name = escaped(&variant.names.write);
        let fields = variant.shape.fields();
        let variables: Vec<_> = (0..fields.len()).map(|i| format_ident!("field_{i}")).collect();
        let values: Vec<_> = variables.iter().map(|variable| quote!(#variable)).collect();
        let mut writer = Writer::inside();
        // If only its name can be written, then that is all there is.
        let is_name = variant.skip.write || matches!(variant.shape, Shape::Unit);
        match tag {
            Tag::Nowhere => writer.shape(&variant.shape, &values),
            Tag::Outside if is_name => writer.text(&format!("\"{name}\"")),
            Tag::Outside => {
                writer.text(&format!("{{\"{name}\":"));
                writer.shape(&variant.shape, &values);
                writer.text("}");
            }
            _ if is_name => writer.text(&format!("{name}\"")),
            Tag::Beside(_, content) => {
                writer.text(&format!("{name}\",\"{}\":", escaped(content)));
                writer.shape(&variant.shape, &values);
            }
            Tag::Inside(_) => {
                writer.text(&format!("{name}\""));
                if let Shape::Single(_) = variant.shape {
                    writer.flush();
                    let value = &values[0];
                    writer
                        .code
                        .extend(quote!(let at = __json::write_inside(simd, #value, out, at)?;));
                } else {
                    writer.fields(fields, &values, true);
                }
            }
        }
        writer.flush();
        let (ident, code) = (variant.ident, writer.code);
        let members = fields.iter().map(|field| &field.member);
        quote! {
            #[allow(unused_variables)]
            Self::#ident { #(#members: #variables),* } => {
                #code
                __json::Ok(at)
            }
        }
    });
    let arms: Vec<_> = arms.collect();
    let sizes = variants.iter().map(|variant| shape_size(&variant.shape));
    let object = match tag {
        Tag::Outside => quote!(false),
        Tag::Inside(_) | Tag::Beside(..) => quote!(true),
        Tag::Nowhere => {
            let all = variants.iter().map(|variant| is_object(&variant.shape));
            quote!(#(#all)&&*)
        }
    };
    let (start, end) = match tag {
        Tag::Outside | Tag::Nowhere => (quote!(__json::Gap::NONE), quote!(__json::Gap::NONE)),
        Tag::Inside(tag) | Tag::Beside(tag, _) => {
            let start = format!("{{\"{}\":\"", escaped(tag));
            (quote!(__json::Gap::new(#start)), quote!(__json::Gap::new("}")))
        }
    };
    Code {
        start,
        end,
        plain: quote!(false),
        object,
        size: quote!(1 #(+ #sizes)*),
        write: quote! {
            let at = before.put(out, at)?;
            match self { #(#arms)* }
        },
    }
}

/// For enums whose variants are nothing but names.
fn write_names(variants: &[Variant]) -> Code {
    let names: Vec<_> = variants.iter().map(|variant| escaped(&variant.names.write)).collect();
    let idents = variants.iter().map(|variant| variant.ident);
    let write = if names.iter().all(|name| name.len() <= 32) {
        quote! {
            let name: &'static __json::Word = match self {
                #(Self::#idents {} => const { &__json::Word::new(#names) },)*
            };
            name.put(before, out, at)
        }
    } else {
        let codes = names.iter().map(|name| {
            let mut writer = Writer::inside();
            writer.text(name);
            writer.flush();
            writer.code
        });
        quote! {
            let at = before.put(out, at)?;
            match self {
                #(Self::#idents {} => { #codes __json::Ok(at) })*
            }
        }
    };
    Code {
        start: quote!(__json::Gap::new("\"")),
        end: quote!(__json::Gap::new("\"")),
        plain: quote!(true),
        object: quote!(false),
        size: quote!(1),
        write,
    }
}
