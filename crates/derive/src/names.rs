//! Changing how names are spelled, for `rename_all`.

use syn::LitStr;

#[derive(Clone, Copy, PartialEq)]
pub enum Spelling {
    Lower,
    Upper,
    Pascal,
    Camel,
    Snake,
    ScreamingSnake,
    Kebab,
    ScreamingKebab,
}

impl Spelling {
    pub fn new(text: &LitStr) -> syn::Result<Spelling> {
        Ok(match text.value().as_str() {
            "lowercase" => Spelling::Lower,
            "UPPERCASE" => Spelling::Upper,
            "PascalCase" => Spelling::Pascal,
            "camelCase" => Spelling::Camel,
            "snake_case" => Spelling::Snake,
            "SCREAMING_SNAKE_CASE" => Spelling::ScreamingSnake,
            "kebab-case" => Spelling::Kebab,
            "SCREAMING-KEBAB-CASE" => Spelling::ScreamingKebab,
            _ => return Err(syn::Error::new(text.span(), "there is no such spelling")),
        })
    }

    /// For the name of a field, which is in `snake_case`.
    pub fn field(self, name: &str) -> String {
        match self {
            Spelling::Lower | Spelling::Snake => name.to_owned(),
            Spelling::Upper | Spelling::ScreamingSnake => name.to_ascii_uppercase(),
            Spelling::Pascal => pascal(name),
            Spelling::Camel => first_lower(&pascal(name)),
            Spelling::Kebab => name.replace('_', "-"),
            Spelling::ScreamingKebab => name.to_ascii_uppercase().replace('_', "-"),
        }
    }

    /// For the name of a variant, which is in `PascalCase`.
    pub fn variant(self, name: &str) -> String {
        match self {
            Spelling::Pascal => name.to_owned(),
            Spelling::Lower => name.to_ascii_lowercase(),
            Spelling::Upper => name.to_ascii_uppercase(),
            Spelling::Camel => first_lower(name),
            Spelling::Snake => snake(name),
            Spelling::ScreamingSnake => snake(name).to_ascii_uppercase(),
            Spelling::Kebab => snake(name).replace('_', "-"),
            Spelling::ScreamingKebab => snake(name).to_ascii_uppercase().replace('_', "-"),
        }
    }
}

fn pascal(name: &str) -> String {
    let mut result = String::new();
    let mut starts = true;
    for c in name.chars() {
        if c == '_' {
            starts = true;
        } else if starts {
            result.push(c.to_ascii_uppercase());
            starts = false;
        } else {
            result.push(c);
        }
    }
    result
}

fn snake(name: &str) -> String {
    let mut result = String::new();
    for (i, c) in name.char_indices() {
        if i > 0 && c.is_uppercase() {
            result.push('_');
        }
        result.push(c.to_ascii_lowercase());
    }
    result
}

fn first_lower(name: &str) -> String {
    let mut characters = name.chars();
    match characters.next() {
        Some(first) => first.to_ascii_lowercase().to_string() + characters.as_str(),
        None => String::new(),
    }
}

/// The text of a JSON string.
pub fn escaped(name: &str) -> String {
    let mut result = String::new();
    for c in name.chars() {
        let short = match c {
            '"' | '\\' => c,
            '\n' => 'n',
            '\r' => 'r',
            '\t' => 't',
            '\u{8}' => 'b',
            '\u{c}' => 'f',
            '\u{0}'..' ' => {
                result.push_str(&format!("\\u{:04x}", c as u32));
                continue;
            }
            _ => {
                result.push(c);
                continue;
            }
        };
        result.extend(['\\', short]);
    }
    result
}
