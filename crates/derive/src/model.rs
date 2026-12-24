//! What the macros know about a type.

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, quote};
use syn::ext::IdentExt;
use syn::meta::ParseNestedMeta;
use syn::{
    Attribute, Data, DeriveInput, Error, ExprPath, Fields, GenericParam, Generics, Ident, Index,
    LitStr, Member, Path, Result, Token, Type, TypeParamBound, parse_quote,
};

use crate::names::Spelling;

pub struct Container<'a> {
    pub ident: &'a Ident,
    pub generics: &'a Generics,
    pub content: Content<'a>,
    /// Where the fields come from that are missing.
    pub default: Default,
    /// Any member that is not known is an error.
    pub strict: bool,
    /// Where boltjson is.
    path: Path,
}

pub enum Content<'a> {
    Struct(Shape<'a>),
    Enum(Vec<Variant<'a>>, Tag),
}

/// How an enum tells which variant it is.
pub enum Tag {
    /// `{"Variant": content}`, or just `"Variant"`.
    Outside,
    /// `{"tag": "Variant", ...}`
    Inside(String),
    /// `{"tag": "Variant", "content": content}`
    Beside(String, String),
    /// Not at all.
    Nowhere,
}

pub enum Shape<'a> {
    /// Nothing, which is `null`.
    Unit,
    /// Like the one value in there. All other fields are skipped.
    Single(Vec<Field<'a>>),
    List(Vec<Field<'a>>),
    Object(Vec<Field<'a>>),
}

pub struct Field<'a> {
    pub member: Member,
    pub ty: &'a Type,
    pub names: Names,
    pub default: Default,
    pub skip: Skip,
    /// Leave it out if this function says so.
    pub skip_if: Option<ExprPath>,
}

pub struct Variant<'a> {
    pub ident: &'a Ident,
    pub names: Names,
    pub shape: Shape<'a>,
    pub skip: Skip,
    /// Stands for all that is unknown.
    pub other: bool,
}

pub struct Names {
    pub write: String,
    /// There can be more than one.
    pub read: Vec<String>,
}

#[derive(Clone, Copy, Default)]
pub struct Skip {
    pub read: bool,
    pub write: bool,
}

#[derive(Clone)]
pub enum Default {
    /// It has to be there.
    None,
    /// The `Default` of its type.
    Trait,
    Function(Box<ExprPath>),
}

impl<'a> Container<'a> {
    pub fn new(input: &'a DeriveInput) -> Result<Self> {
        let attributes = Attributes::new(&input.attrs, Place::Container)?;
        let content = match &input.data {
            Data::Struct(data) => {
                let mut shape = Shape::new(&data.fields, attributes.rename_all)?;
                if attributes.transparent {
                    shape = shape.transparent().ok_or_else(|| {
                        let text = "this needs exactly one field that is not skipped";
                        Error::new_spanned(&input.ident, text)
                    })?;
                }
                Content::Struct(shape)
            }
            Data::Enum(data) => {
                let variants = data.variants.iter().map(|variant| {
                    Variant::new(variant, attributes.rename_all, attributes.rename_all_fields)
                });
                let variants = variants.collect::<Result<Vec<_>>>()?;
                let tag = match (attributes.tag, attributes.content, attributes.untagged) {
                    (None, None, false) => Tag::Outside,
                    (Some(tag), None, false) => Tag::Inside(tag),
                    (Some(tag), Some(content), false) => Tag::Beside(tag, content),
                    (None, None, true) => Tag::Nowhere,
                    _ => {
                        let text = "these attributes do not go together";
                        return Err(Error::new_spanned(&input.ident, text));
                    }
                };
                if let Tag::Inside(_) = tag
                    && let Some(list) = variants.iter().find(|v| matches!(v.shape, Shape::List(_)))
                {
                    let text = "there is no place for a tag in a list";
                    return Err(Error::new_spanned(list.ident, text));
                }
                Content::Enum(variants, tag)
            }
            Data::Union(data) => {
                let text = "there is no way to know what is in a union";
                return Err(Error::new_spanned(data.union_token, text));
            }
        };
        Ok(Container {
            ident: &input.ident,
            generics: &input.generics,
            content,
            default: attributes.default,
            strict: attributes.strict,
            path: attributes.path.unwrap_or_else(|| parse_quote!(::boltjson)),
        })
    }

    /// Adds `bound` to all type parameters that are part of certain fields.
    pub fn bind(
        &self,
        generics: &mut Generics,
        bound: &TypeParamBound,
        is_meant: impl Fn(&Field) -> bool,
    ) {
        let shapes: Vec<_> = match &self.content {
            Content::Struct(shape) => vec![shape],
            Content::Enum(variants, _) => variants.iter().map(|variant| &variant.shape).collect(),
        };
        let parameters: Vec<_> = generics.type_params().map(|param| param.ident.clone()).collect();
        let mut used = Vec::new();
        for field in shapes.iter().flat_map(|shape| shape.fields()).filter(|field| is_meant(field))
        {
            // With `T::Item`, it is not `T` that matters.
            if let Type::Path(path) = field.ty
                && path.qself.is_none()
                && path.path.segments.len() > 1
                && parameters.contains(&path.path.segments[0].ident)
            {
                generics.make_where_clause().predicates.push(parse_quote!(#path: #bound));
            } else if !is_marker(field.ty) {
                collect_idents(field.ty.to_token_stream(), &mut used);
            }
        }
        for param in &mut generics.params {
            if let GenericParam::Type(param) = param
                && used.contains(&param.ident)
            {
                param.bounds.push(bound.clone());
            }
        }
    }

    /// Puts finished code where nobody else can see its names. It finds everything
    /// from boltjson in `__json`.
    pub fn wrap(&self, code: TokenStream) -> TokenStream {
        let path = &self.path;
        quote! {
            #[doc(hidden)]
            #[allow(clippy::all, clippy::pedantic, clippy::nursery)]
            #[allow(deprecated, unused, unused_qualifications)]
            const _: () = {
                use #path::__private as __json;
                #code
            };
        }
    }
}

/// `PhantomData<T>` does not need anything from `T`.
fn is_marker(ty: &Type) -> bool {
    match ty {
        Type::Path(path) => path.path.segments.last().is_some_and(|s| s.ident == "PhantomData"),
        _ => false,
    }
}

fn collect_idents(tokens: TokenStream, all: &mut Vec<Ident>) {
    for token in tokens {
        match token {
            TokenTree::Ident(ident) => all.push(ident),
            TokenTree::Group(group) => collect_idents(group.stream(), all),
            _ => {}
        }
    }
}

impl<'a> Shape<'a> {
    fn new(fields: &'a Fields, spelling: Option<Spelling>) -> Result<Self> {
        let all = fields.iter().enumerate();
        let all = all.map(|(i, f)| Field::new(i, f, spelling)).collect::<Result<Vec<_>>>()?;
        Ok(match (fields, &all[..]) {
            (Fields::Unit, _) => Shape::Unit,
            (Fields::Named(_), _) => Shape::Object(all),
            (Fields::Unnamed(_), [one]) if !one.is_skipped() => Shape::Single(all),
            (Fields::Unnamed(_), _) => Shape::List(all),
        })
    }

    fn transparent(self) -> Option<Self> {
        let (Shape::Object(fields) | Shape::List(fields)) = self else { return Some(self) };
        let count = fields.iter().filter(|field| !field.is_skipped()).count();
        (count == 1).then_some(Shape::Single(fields))
    }

    pub fn fields(&self) -> &[Field<'a>] {
        match self {
            Shape::Unit => &[],
            Shape::Single(fields) | Shape::List(fields) | Shape::Object(fields) => fields,
        }
    }
}

impl<'a> Field<'a> {
    fn new(index: usize, field: &'a syn::Field, spelling: Option<Spelling>) -> Result<Self> {
        let attributes = Attributes::new(&field.attrs, Place::Field)?;
        let (member, name) = match &field.ident {
            Some(ident) => {
                let name = ident.unraw().to_string();
                let name = spelling.map_or(name.clone(), |spelling| spelling.field(&name));
                (Member::Named(ident.clone()), name)
            }
            None => {
                let index = Index { index: index as u32, span: Span::call_site() };
                (Member::Unnamed(index), String::new())
            }
        };
        Ok(Field {
            member,
            ty: &field.ty,
            names: attributes.names(name),
            default: attributes.default,
            skip: attributes.skip,
            skip_if: attributes.skip_if,
        })
    }

    /// Neither read nor written.
    pub fn is_skipped(&self) -> bool {
        self.skip.read && self.skip.write
    }
}

impl<'a> Variant<'a> {
    fn new(
        variant: &'a syn::Variant,
        spelling: Option<Spelling>,
        fields: Option<Spelling>,
    ) -> Result<Self> {
        let attributes = Attributes::new(&variant.attrs, Place::Variant)?;
        let name = variant.ident.unraw().to_string();
        let name = spelling.map_or(name.clone(), |spelling| spelling.variant(&name));
        let shape = Shape::new(&variant.fields, attributes.rename_all.or(fields))?;
        if attributes.other && !matches!(shape, Shape::Unit) {
            let text = "only a variant without fields can stand for the others";
            return Err(Error::new_spanned(&variant.ident, text));
        }
        Ok(Variant {
            ident: &variant.ident,
            names: attributes.names(name),
            shape,
            skip: attributes.skip,
            other: attributes.other,
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Place {
    Container,
    Variant,
    Field,
}

/// Everything that `#[json(...)]` and `#[serde(...)]` can say.
struct Attributes {
    write_name: Option<String>,
    read_name: Option<String>,
    aliases: Vec<String>,
    rename_all: Option<Spelling>,
    rename_all_fields: Option<Spelling>,
    default: Default,
    skip: Skip,
    skip_if: Option<ExprPath>,
    tag: Option<String>,
    content: Option<String>,
    untagged: bool,
    transparent: bool,
    strict: bool,
    other: bool,
    path: Option<Path>,
}

impl Attributes {
    fn new(attributes: &[Attribute], place: Place) -> Result<Self> {
        let mut all = Attributes {
            write_name: None,
            read_name: None,
            aliases: Vec::new(),
            rename_all: None,
            rename_all_fields: None,
            default: Default::None,
            skip: Skip::default(),
            skip_if: None,
            tag: None,
            content: None,
            untagged: false,
            transparent: false,
            strict: false,
            other: false,
            path: None,
        };
        // Where both say something, ours is the last word.
        for of in ["serde", "json"] {
            for attribute in attributes.iter().filter(|attribute| attribute.path().is_ident(of)) {
                attribute.parse_nested_meta(|meta| all.add(meta, place, of))?;
            }
        }
        Ok(all)
    }

    fn add(&mut self, meta: ParseNestedMeta, place: Place, of: &str) -> Result<()> {
        use Place::*;

        let name = meta.path.get_ident().map(|ident| ident.unraw().to_string()).unwrap_or_default();
        match (name.as_str(), place) {
            // This is about formats that have names for their types.
            ("rename", Container) => either(&meta, |_, _| Ok(()))?,
            ("rename", _) => either(&meta, |text, skip| {
                if !skip.write {
                    self.write_name = Some(text.value());
                }
                if !skip.read {
                    self.read_name = Some(text.value());
                }
                Ok(())
            })?,
            ("alias", Variant | Field) => self.aliases.push(text(&meta)?.value()),
            ("rename_all", Container | Variant) => {
                self.rename_all = Some(Spelling::new(&text(&meta)?)?);
            }
            ("rename_all_fields", Container) => {
                self.rename_all_fields = Some(Spelling::new(&text(&meta)?)?);
            }
            ("default", Container | Field) => {
                self.default = if meta.input.peek(Token![=]) {
                    Default::Function(Box::new(text(&meta)?.parse()?))
                } else {
                    Default::Trait
                };
            }
            ("skip", Variant | Field) => self.skip = Skip { read: true, write: true },
            ("skip_serializing", Variant | Field) => self.skip.write = true,
            ("skip_deserializing", Variant | Field) => self.skip.read = true,
            ("skip_serializing_if", Field) => self.skip_if = Some(text(&meta)?.parse()?),
            // Text is always borrowed if the type of a field can do that.
            ("borrow", Field) => {
                if meta.input.peek(Token![=]) {
                    text(&meta)?;
                }
            }
            ("tag", Container) => self.tag = Some(text(&meta)?.value()),
            ("content", Container) => self.content = Some(text(&meta)?.value()),
            ("untagged", Container) => self.untagged = true,
            ("transparent", Container) => self.transparent = true,
            ("deny_unknown_fields", Container) => self.strict = true,
            ("other", Variant) => self.other = true,
            ("crate", Container) => {
                let path = text(&meta)?;
                if of == "json" {
                    self.path = Some(path.parse()?);
                }
            }
            // This has no effect on what is read and written.
            ("expecting", Container) => _ = text(&meta)?,
            _ => {
                let text = format!("boltjson does not know what `{name}` means here");
                return Err(meta.error(text));
            }
        }
        Ok(())
    }

    fn names(&self, name: String) -> Names {
        let mut read = vec![self.read_name.clone().unwrap_or_else(|| name.clone())];
        for alias in &self.aliases {
            if !read.contains(alias) {
                read.push(alias.clone());
            }
        }
        Names { write: self.write_name.clone().unwrap_or(name), read }
    }
}

/// The text after an equals sign.
fn text(meta: &ParseNestedMeta) -> Result<LitStr> {
    meta.value()?.parse()
}

/// `name = "..."`, or `name(serialize = "...", deserialize = "...")` with different
/// texts for reading and writing.
fn either(meta: &ParseNestedMeta, mut set: impl FnMut(LitStr, Skip) -> Result<()>) -> Result<()> {
    if meta.input.peek(Token![=]) {
        return set(text(meta)?, Skip::default());
    }
    meta.parse_nested_meta(|inner| {
        if inner.path.is_ident("serialize") {
            set(text(&inner)?, Skip { read: true, write: false })
        } else if inner.path.is_ident("deserialize") {
            set(text(&inner)?, Skip { read: false, write: true })
        } else {
            Err(inner.error("this can only be `serialize` or `deserialize`"))
        }
    })
}
