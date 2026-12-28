//! Repairing texts that are only almost JSON.

use serde_json::Value;

fn repaired(text: &str) -> Value {
    let json = boltjson::repair(text).unwrap_or_else(|error| panic!("{error}: {text}"));
    serde_json::from_str(&json).unwrap_or_else(|error| panic!("{error}: {json} from {text}"))
}

/// Each case is a broken text and what it means.
fn check(cases: &[(&str, &str)]) {
    let mut wrong = 0;
    for (text, expected) in cases {
        let expected: Value = serde_json::from_str(expected).expect(expected);
        let found = repaired(text);
        if found != expected {
            println!("text      {text}\nexpected  {expected}\nfound     {found}\n");
            wrong += 1;
        }
    }
    assert_eq!(wrong, 0, "of {} cases", cases.len());
}

#[test]
fn valid_text_stays_as_it_is() {
    for text in [
        "{}",
        " [1, 2.50, \"a\\u0020\"] ",
        "\"[1, 2\"",
        "null",
        "{\"a\" : {\"b\":[ ]}}\n",
        r#"{"a": "he said \"hi\", \"b\": 1", "c": "{\"x\": 1"}"#,
    ] {
        assert_eq!(boltjson::repair(text).unwrap(), text);
    }
}

/// Texts from real files. Most of them have something in them that looks like JSON, like LaTeX or
/// like a path of Windows, but is not.
const REAL_TEXTS: [&str; 34] = [
    "package main\n\nfunc main() {\n\text := filepath.Ext(name)\n\trace := newRace()\n\tif ext == \"\" {\n\t\treturn\n\t}\n}\n",
    "all:\n\techo hi\n\trm -rf build\n",
    "Q:\tWhat is it?\nA:\tNothing",
    "A:\tParis\nB:\tLondon\nC:\tRome",
    "x\n:\r\n5",
    "a:\n\tb: 1",
    "case x:\n\treturn 5\n",
    "switch {\ncase a:\n\tbreak\n}",
    "1:\tone",
    "if x == 5:\n\ttext = 'a'\n\treturn text",
    "for i in a:\n\tneg = -i\n\tnew = i",
    "x:\n\text = 5",
    "T:\n\tbar()",
    "try:\n\ttop = 5\n\tto = 6\nexcept E:\n\traise",
    "eq = 5\neq2 = 6\nne = 7",
    "Belarussian.\neq Belorussian.",
    "\tright = 5\n\tleft = 6",
    "augroup x\n\tau!\n\tau BufRead *.x setf x\n",
    "a\tau\tb",
    "x\r\n\r\ny\r\n",
    "{ ] } [",
    "```json\n{\"a\": 1}\n```\n",
    "a \\\" b",
    "xmap ]] :<C-U>exe \"normal! gv\"\nxmap [[ :<C-U>exe \"normal! gv\"",
    "let b = '}, ]} /'.s:x\nexec '[{ ?'.s:y",
    "'^\\s*}'\nmatch '^[^#]*[{(]\\s*$'",
    "\"0]\"\tif you type ']'\n '{' is at the start when '{' is at the end",
    "xmap ]] $'<C-\\><C-N>{v:count1}]]m>gv'\nxmap [[ $'<C-\\><C-N>{v:count1}[[m>gv'",
    "self.expect(\"}\")\r\nhandler = {\r\naxis = self.number()\r\n",
    "    }\n        'root': [",
    "} elsif ($options{\"mkdir\"}) {\n    $checked = 1;",
    "  }\n    if (!initialized) {\n        initialized = 1;",
    ")\nTrackedArray([[   1,    0,  408],",
    "]",
];

#[test]
fn valid_documents_stay_the_same_in_longer_texts() {
    for text in REAL_TEXTS {
        let document = serde_json::json!({"path": "x", "content": text, "is_new": true});
        let pretty = serde_json::to_string_pretty(&document).unwrap();
        for document in [document.to_string(), pretty] {
            for around in ["Sure! {}", "```json\n{}\n```", "Here:\n```\n{}\n```\nIs it right?"] {
                let whole = around.replace("{}", &document);
                assert_eq!(boltjson::repair(&whole).unwrap(), document, "in {around:?}");
            }
        }
    }
}

/// An answer ends in the middle of a text if there are too many words in it.
#[test]
fn what_is_there_of_a_document_stays_the_same() {
    for text in REAL_TEXTS {
        let expected = serde_json::json!({"path": "x", "content": text});
        let document = expected.to_string();
        let document = &document[..document.len() - 2];
        for around in ["Sure! {}", "Sure! {}\"", "```json\n{}", "```json\n{}\"", "{}"] {
            assert_eq!(repaired(&around.replace("{}", document)), expected, "in {around:?}");
        }
    }
}

#[test]
fn the_look_stays_the_same() {
    let text = "{\n  // who\n  'name': 'Ann',\n  tags: [\n    \"a\"\n    \"b\",\n  ],\n}\n";
    let json = "{\n  \"name\": \"Ann\",\n  \"tags\": [\n    \"a\",\n    \"b\"\n  ]\n}";
    assert_eq!(boltjson::repair(text).unwrap(), json);
}

#[test]
fn nothing_to_repair() {
    for text in [
        "",
        " \n",
        "Sorry, I cannot do that.",
        "\"Yes\" is what I would say.",
        "```\n```",
        ":",
        "Run this:\n```sh\n5\n```\nOK?",
        "Run this:\n```\nmake all\n```\nOK?",
        "It is ```5``` or so.",
    ] {
        let error = boltjson::repair(text).unwrap_err();
        assert_eq!(error.kind, boltjson::ErrorKind::NoJson, "{text}");
    }
}

#[test]
fn commas() {
    check(&[
        ("[1, 2, 3,]", "[1, 2, 3]"),
        ("[1, 2, 3, ]", "[1, 2, 3]"),
        (r#"{"a": 1, "b": 2,}"#, r#"{"a": 1, "b": 2}"#),
        (r#"{"a": 1,, "b": 2}"#, r#"{"a": 1, "b": 2}"#),
        ("[1,, 2]", "[1, 2]"),
        ("[, 1, 2]", "[1, 2]"),
        (r#"{, "a": 1}"#, r#"{"a": 1}"#),
        (r#"{"a": 1 "b": 2}"#, r#"{"a": 1, "b": 2}"#),
        (r#"{"a": "x" "b": "y"}"#, r#"{"a": "x", "b": "y"}"#),
        ("{\"a\": \"x\"\n\"b\": \"y\"\n}", r#"{"a": "x", "b": "y"}"#),
        (
            r#"{"a": true "b": null "c": [1] "d": {}}"#,
            r#"{"a": true, "b": null, "c": [1], "d": {}}"#,
        ),
        ("[1 2 3]", "[1, 2, 3]"),
        (r#"["a" "b" "c"]"#, r#"["a", "b", "c"]"#),
        ("[\n\"a\"\n\"b\"\n]", r#"["a", "b"]"#),
        (r#"[{"a": 1} {"a": 2}]"#, r#"[{"a": 1}, {"a": 2}]"#),
        (r#"[{"a": 1}{"a": 2}]"#, r#"[{"a": 1}, {"a": 2}]"#),
        ("[[1, 2] [3, 4]]", "[[1, 2], [3, 4]]"),
        (r#"{"a"; 1}"#, r#"["a", 1]"#),
        (r#"{"a": 1; "b": 2}"#, r#"{"a": 1, "b": 2}"#),
        (r#"[{"a": 1{"a": 2}]"#, r#"[{"a": 1}, {"a": 2}]"#),
        (r#"["x"\, "y"\]"#, r#"["x", "y"]"#),
        (r#"{"a"\: 1\, "b"\: \[2\]}"#, r#"{"a": 1, "b": [2]}"#),
    ]);
}

#[test]
fn quotes_around_names() {
    check(&[
        ("{a: 1}", r#"{"a": 1}"#),
        ("{a: 1, b_2: 2, $c: 3, d-e: 4}", r#"{"a": 1, "b_2": 2, "$c": 3, "d-e": 4}"#),
        ("{'a': 1}", r#"{"a": 1}"#),
        ("{`a`: 1}", r#"{"a": 1}"#),
        ("{“a”: 1}", r#"{"a": 1}"#),
        ("{1: 2}", r#"{"1": 2}"#),
        ("{true: false}", r#"{"true": false}"#),
        ("{first name: 'Ann', last name: 'Lee'}", r#"{"first name": "Ann", "last name": "Lee"}"#),
        (r#"{a": 1, "b": 2}"#, r#"{"a": 1, "b": 2}"#),
        (r#"{"a: 1, "b": 2}"#, r#"{"a": 1, "b": 2}"#),
        (r#"{"a: "x", "b": 2}"#, r#"{"a": "x", "b": 2}"#),
        (r#"{"a:"x"}"#, r#"{"a": "x"}"#),
        (r#"{"a": 1, b": 2}"#, r#"{"a": 1, "b": 2}"#),
        (r#"{""a"": ""x""}"#, r#"{"a": "x"}"#),
        (r#"{"the "big" one": 1}"#, r#"{"the \"big\" one": 1}"#),
        // There is no colon after the first name, and no quotes around its value.
        (r#"{"a" x}"#, r#"{"a": "x"}"#),
        (r#"{"a" x, "b": 1}"#, r#"{"a": "x", "b": 1}"#),
        ("{\n  \"a\" x,\n  \"b\": 1\n}", r#"{"a": "x", "b": 1}"#),
        ("{\n  \"a\" x\n  \"b\": 1\n}", r#"{"a": "x", "b": 1}"#),
        (r#"{"a:b": 1}"#, r#"{"a:b": 1}"#),
        ("{\"żółw\": 1, жук: 2, 名: 3}", r#"{"żółw": 1, "жук": 2, "名": 3}"#),
        ("{\"two\nlines\": 1}", r#"{"two\nlines": 1}"#),
        (r#"{"": 1, x: 2}"#, r#"{"": 1, "x": 2}"#),
        (r#"{"first\_name": 1,}"#, r#"{"first_name": 1}"#),
    ]);
}

#[test]
fn colons() {
    check(&[
        (r#"{"a" 1}"#, r#"{"a": 1}"#),
        (r#"{"a" "b"}"#, r#"{"a": "b"}"#),
        (r#"{"a"2}"#, r#"{"a": 2}"#),
        (
            r#"{"a": 1, "b" "x", "c" [1], "d" {"e" 5}}"#,
            r#"{"a": 1, "b": "x", "c": [1], "d": {"e": 5}}"#,
        ),
        (r#"{"a":: 1}"#, r#"{"a": 1}"#),
        (r#"{"a" = 1, b = 'x'}"#, r#"{"a": 1, "b": "x"}"#),
        (r#"{"a" => 1, "b" => [2]}"#, r#"{"a": 1, "b": [2]}"#),
        (r#"{"a": }"#, r#"{"a": null}"#),
        (r#"{"a": , "b": 2}"#, r#"{"a": null, "b": 2}"#),
        ("{\n  \"a\":\n  \"b\": 2\n}", r#"{"a": null, "b": 2}"#),
        ("{:}", "{}"),
        (r#"{"a": 1, : , "b": 2}"#, r#"{"a": 1, "b": 2}"#),
    ]);
}

#[test]
fn quotes_around_strings() {
    check(&[
        ("{'a': 'x', 'b': ['y']}", r#"{"a": "x", "b": ["y"]}"#),
        ("{“a”: “x”}", r#"{"a": "x"}"#),
        ("{„a”: „x”, «b»: «y»}", r#"{"a": "x", "b": "y"}"#),
        ("{‘a’: ‘x’}", r#"{"a": "x"}"#),
        ("{`a`: `x`}", r#"{"a": "x"}"#),
        ("{'a': 'it's fine', 'b': 'don't'}", r#"{"a": "it's fine", "b": "don't"}"#),
        (r#"{'a': 'say "hi"'}"#, r#"{"a": "say \"hi\""}"#),
        (r#"{"a": x}"#, r#"{"a": "x"}"#),
        (r#"{"a": some more words, "b": 1}"#, r#"{"a": "some more words", "b": 1}"#),
        (r#"{"a": one, two and three, "b": 1}"#, r#"{"a": "one, two and three", "b": 1}"#),
        ("[a, b c, d]", r#"["a", "b c", "d"]"#),
        ("{a: hello world!}", r#"{"a": "hello world!"}"#),
        (r#"{"a": x", "b": 1}"#, r#"{"a": "x", "b": 1}"#),
        (r#"[a", "b"]"#, r#"["a", "b"]"#),
        (r#"[a",b"]"#, r#"["a", "b"]"#),
        (r#"[b", b", c"]"#, r#"["b", "b", "c"]"#),
        (r#"["a", b", "c"]"#, r#"["a", "b", "c"]"#),
        (
            "{\n  \"a\": [\n    \"b\",\n    Step 2: \\\"go\\\", then stop\"\n  ],\n  \"c\": 1\n}",
            r#"{"a": ["b", "Step 2: \"go\", then stop"], "c": 1}"#,
        ),
        (r#"["a, b", c d, e", "f"]"#, r#"["a, b", "c d, e", "f"]"#),
        (
            "[\n  \"it's\",\n  what don't,\n  I do\",\n  \"x\"\n]",
            r#"["it's", "what don't", "I do", "x"]"#,
        ),
        (r#"["say \"a\"", say \"b\" too", "c"]"#, r#"["say \"a\"", "say \"b\" too", "c"]"#),
        (r#"{"a": {\"b\": 1, \"c\": [2]}", "d": 3}"#, r#"{"a": "{\"b\": 1, \"c\": [2]}", "d": 3}"#),
        (r#"{"a": ""x", "b": 1}"#, r#"{"a": "x", "b": 1}"#),
        (r#"["f(2)", and this(3)]"#, r#"["f(2)", "and this(3)"]"#),
        (r#"{"a": one. "b": two, three. "c": 1}"#, r#"{"a": "one.", "b": "two, three.", "c": 1}"#),
        (
            "{url: https://example.com/a?b=c&d=e, id: 2}",
            r#"{"url": "https://example.com/a?b=c&d=e", "id": 2}"#,
        ),
        ("[https://example.com/, 2]", r#"["https://example.com/", 2]"#),
        ("{a: call me (now), b: f(x)[0]}", r#"{"a": "call me (now)", "b": "f(x)[0]"}"#),
        (
            "{color: #fff, border: 1px solid #000}",
            r##"{"color": "#fff", "border": "1px solid #000"}"##,
        ),
        (
            "{at: 12:30, date: 2024-10-18T18:35:22.229Z}",
            r#"{"at": "12:30", "date": "2024-10-18T18:35:22.229Z"}"#,
        ),
        (r#"{"a": "x"", "b": 1}"#, r#"{"a": "x", "b": 1}"#),
        (r#"{"a": ""x"", "b": 1}"#, r#"{"a": "x", "b": 1}"#),
        (
            "{\"a\": \"\"\"one\n\"two\", three\"\"\", \"b\": 1}",
            r#"{"a": "one\n\"two\", three", "b": 1}"#,
        ),
        ("{'a': b'x', 'b': u'y', 'c': r'\\d'}", r#"{"a": "x", "b": "y", "c": "\\d"}"#),
        (r#"{"a": \"x\", "b": 1}"#, r#"{"a": "x", "b": 1}"#),
    ]);
}

#[test]
fn quotes_in_strings() {
    check(&[
        (r#"{"a": "he said "hi" to me"}"#, r#"{"a": "he said \"hi\" to me"}"#),
        (
            r#"{"a": "he said "hi", then left", "b": 1}"#,
            r#"{"a": "he said \"hi\", then left", "b": 1}"#,
        ),
        (r#"{"a": "he said "hi"", "b": 1}"#, r#"{"a": "he said \"hi\"", "b": 1}"#),
        (r#"{"a": ""hi" he said", "b": 1}"#, r#"{"a": "\"hi\" he said", "b": 1}"#),
        (r#"["he said "hi" to me", "x"]"#, r#"["he said \"hi\" to me", "x"]"#),
        (
            r#"["What is "JSON", "XML", or "YAML"?", "b"]"#,
            r#"["What is \"JSON\", \"XML\", or \"YAML\"?", "b"]"#,
        ),
        (
            r#"{"q": "What is "JSON", "XML", or "YAML"?", "a": 1}"#,
            r#"{"q": "What is \"JSON\", \"XML\", or \"YAML\"?", "a": 1}"#,
        ),
        (r#"{"tv": "a 24" screen", "b": 1}"#, r#"{"tv": "a 24\" screen", "b": 1}"#),
        (r#"{"tv": "it has 24"", "b": 1}"#, r#"{"tv": "it has 24\"", "b": 1}"#),
        (r#"["a 24" screen", "x"]"#, r#"["a 24\" screen", "x"]"#),
        (
            r#"{"html": "<a href="x" class="y">z</a>", "b": 1}"#,
            r#"{"html": "<a href=\"x\" class=\"y\">z</a>", "b": 1}"#,
        ),
        (
            r#"{"a": "the list [1, "2"] and {"x"}", "b": 1}"#,
            r#"{"a": "the list [1, \"2\"] and {\"x\"}", "b": 1}"#,
        ),
        (
            r#"{"a": "see (the "b") there", "c": ["x"]}"#,
            r#"{"a": "see (the \"b\") there", "c": ["x"]}"#,
        ),
        (r#"{"a": "the "b": field", "c": 1}"#, r#"{"a": "the \"b\": field", "c": 1}"#),
        (r#"{"a": "say "hi"}"#, r#"{"a": "say \"hi\""}"#),
        (r#"{"a": "say "hi", "b": 1}"#, r#"{"a": "say \"hi\"", "b": 1}"#),
        (
            r#"{"a": "say "hi","ho" and "hu"!", "b": 1}"#,
            r#"{"a": "say \"hi\",\"ho\" and \"hu\"!", "b": 1}"#,
        ),
        (
            r#"["a "b" c "d" e, "f" ", "g "h" i", "j"]"#,
            r#"["a \"b\" c \"d\" e, \"f\" ", "g \"h\" i", "j"]"#,
        ),
        (
            r#"{"code": "if s.endswith("}") or s == "]": pass", "b": 1}"#,
            r#"{"code": "if s.endswith(\"}\") or s == \"]\": pass", "b": 1}"#,
        ),
    ]);
}

#[test]
fn json_in_strings() {
    check(&[
        (
            r#"{"name": "f", "arguments": "{"city": "Paris", "unit": "C"}"}"#,
            r#"{"name": "f", "arguments": "{\"city\": \"Paris\", \"unit\": \"C\"}"}"#,
        ),
        (
            r#"{"args": "{"a": [1, 2], "b": {"c": "d"}}", "id": 5}"#,
            r#"{"args": "{\"a\": [1, 2], \"b\": {\"c\": \"d\"}}", "id": 5}"#,
        ),
        (r#"{"list": "["a", "b"]", "id": 5}"#, r#"{"list": "[\"a\", \"b\"]", "id": 5}"#),
        (
            "{\"path\": \"a.py\", \"content\": \"d = {\"a\": \"b\", \"c\": \"d\"}\nprint(d[\"a\"], \"x\")\n\"}",
            r#"{"path": "a.py", "content": "d = {\"a\": \"b\", \"c\": \"d\"}\nprint(d[\"a\"], \"x\")\n"}"#,
        ),
        (r#"{"open": "[", "close": "]", x: 1}"#, r#"{"open": "[", "close": "]", "x": 1}"#),
        (r#"{"open": "{", "close": "}", x: 1}"#, r#"{"open": "{", "close": "}", "x": 1}"#),
        (
            r#"[",", ":", "{", "}", "[", "]", '"', "'"]"#,
            r#"[",", ":", "{", "}", "[", "]", "\"", "'"]"#,
        ),
        // There is a comment in the JSON, or something that only looks like one.
        ("{\"a\": \"{ // one\n\"b\": 1}\", \"c\": 2}", r#"{"a": "{ // one\n\"b\": 1}", "c": 2}"#),
        ("{\n  \"a\": \"{//{\\ }\",\n  \"b\": 1\n}", r#"{"a": "{//{\\ }", "b": 1}"#),
        (
            "{\n  \"a\": \"[ // {\\d}\",\n  \"b\": {\"c\": 1}\n}",
            r#"{"a": "[ // {\\d}", "b": {"c": 1}}"#,
        ),
    ]);
}

#[test]
fn missing_quote_at_the_end() {
    check(&[
        (r#"{"a": "x, "b": 1}"#, r#"{"a": "x", "b": 1}"#),
        (r#"{"a": "x, y, "b": 1}"#, r#"{"a": "x, y", "b": 1}"#),
        (r#"{"a": "x "b": 1}"#, r#"{"a": "x", "b": 1}"#),
        ("{\"a\": \"x\n\"b\": 1}", r#"{"a": "x", "b": 1}"#),
        ("{\"a\": \"x,\n  \"b\": \"y,\n  \"c\": \"z\n}", r#"{"a": "x", "b": "y", "c": "z"}"#),
        (r#"{"a": "x}"#, r#"{"a": "x"}"#),
        (r#"{"a": ["x, "y"]}"#, r#"{"a": ["x", "y"]}"#),
        (r#"{"a": ["x", "y]}"#, r#"{"a": ["x", "y"]}"#),
        ("[\n\"a,\n\"b\"\n]", r#"["a", "b"]"#),
        (r#"{"dir": "C:\new\", "b": 1}"#, r#"{"dir": "C:\\new\\", "b": 1}"#),
        (r#"{"a": "f(x) = {x}}"#, r#"{"a": "f(x) = {x}"}"#),
        (r#"["x,"y"]"#, r#"["x", "y"]"#),
        (r#"[{"a": "x}, {"a": "y"}]"#, r#"[{"a": "x"}, {"a": "y"}]"#),
        (
            "[\n  {\n    \"a\": \"x\n  },\n  {\n    \"a\": \"y\"\n  }\n]",
            r#"[{"a": "x"}, {"a": "y"}]"#,
        ),
        (r#"{"a": ["x", "y], "b": 1}"#, r#"{"a": ["x", "y"], "b": 1}"#),
        (r#"[["a", "b], ["c"]]"#, r#"[["a", "b"], ["c"]]"#),
        (r#"{"a": {"b": "x}, "c": "y"}"#, r#"{"a": {"b": "x"}, "c": "y"}"#),
        (r#"{"a": "x, b: "y"}"#, r#"{"a": "x", "b": "y"}"#),
        ("{\"a\": \"x}```", r#"{"a": "x"}"#),
    ]);
}

#[test]
fn text_that_ends_too_early() {
    check(&[
        ("{", "{}"),
        ("[", "[]"),
        (r#"{"a": "New Yor"#, r#"{"a": "New Yor"}"#),
        (r#"{"a": "New "#, r#"{"a": "New "}"#),
        (r#"{"a": ["x", "y"#, r#"{"a": ["x", "y"]}"#),
        (r#"{"a": ["x", "y","#, r#"{"a": ["x", "y"]}"#),
        (r#"{"a": {"b": [{"c": 1"#, r#"{"a": {"b": [{"c": 1}]}}"#),
        (r#"{"a": 1, "b"#, r#"{"a": 1}"#),
        (r#"{"a": 1, "b""#, r#"{"a": 1}"#),
        (r#"{"a": 1, "b":"#, r#"{"a": 1}"#),
        (r#"{"a": 1, "b": "#, r#"{"a": 1}"#),
        (r#"{"a": "x", "b"#, r#"{"a": "x"}"#),
        (r#"{"a": "x", "b""#, r#"{"a": "x"}"#),
        (r#"{"a": "x", "b":"#, r#"{"a": "x"}"#),
        (r#"{"a": "x","#, r#"{"a": "x"}"#),
        (r#"["x", "y"#, r#"["x", "y"]"#),
        (r#"["x", "y", "#, r#"["x", "y"]"#),
        ("{a: 'x', b", r#"{"a": "x"}"#),
        (r#"{"a": tr"#, r#"{"a": true}"#),
        (r#"{"a": f"#, r#"{"a": false}"#),
        (r#"{"a": nul"#, r#"{"a": null}"#),
        (r#"{"a": No"#, r#"{"a": null}"#),
        (r#"{"a": 12."#, r#"{"a": 12.0}"#),
        (r#"{"a": 12e"#, r#"{"a": 12}"#),
        (r#"{"a": 12e+"#, r#"{"a": 12}"#),
        (r#"{"a": 1, "b": -"#, r#"{"a": 1}"#),
        ("[1, - ", "[1]"),
        (r#"{"a": "say "hi""#, r#"{"a": "say \"hi\""}"#),
        (r#"{"a": "x\"#, r#"{"a": "x"}"#),
        (r#"{"a": "x\u00"#, r#"{"a": "x"}"#),
        (r#"{"a": "x\ud83d"#, r#"{"a": "x"}"#),
        (r#"{"a": "x\ud83d\ude"#, r#"{"a": "x"}"#),
        (r#"{"a": "x\n"#, r#"{"a": "x\n"}"#),
        (r#"{"a": "he said \"hi"#, r#"{"a": "he said \"hi"}"#),
        (r#"{"a": "it's fi"#, r#"{"a": "it's fi"}"#),
        ("{'a': 'x', 'b': [1, 2", r#"{"a": "x", "b": [1, 2]}"#),
    ]);
}

/// Files end with a line break. It is not a part of what was cut off.
#[test]
fn line_breaks_after_a_cut_text() {
    check(&[
        ("{\"a\": \"New Yor\n", r#"{"a": "New Yor"}"#),
        ("{\"a\": \"New Yor\r\n", r#"{"a": "New Yor"}"#),
        ("{\"a\": \"New Yor\n\n  ", r#"{"a": "New Yor"}"#),
        ("{\"a\": \"New \n", r#"{"a": "New "}"#),
        ("[\"x\", \"y\n", r#"["x", "y"]"#),
        ("{\"a\": tr\n", r#"{"a": true}"#),
        ("{\"a\": nul\n", r#"{"a": null}"#),
        ("{\"a\": 12.\n", r#"{"a": 12.0}"#),
        ("{\"a\": \"x\", \"b\n", r#"{"a": "x"}"#),
        ("{\"a\": \"x\\u00\n", r#"{"a": "x"}"#),
        ("{\"a\": \"x\\\n", r#"{"a": "x"}"#),
        // All the others belong to the text.
        ("{\"a\": \"one\ntwo\n", r#"{"a": "one\ntwo"}"#),
        ("{\"a\": \"one\n\n\"}\n", r#"{"a": "one\n\n"}"#),
        (r#"{"a": "one\n"#, r#"{"a": "one\n"}"#),
        ("{\"a\": \"New ", r#"{"a": "New "}"#),
        ("{\"a\": \"New \t", r#"{"a": "New \t"}"#),
    ]);
}

#[test]
fn brackets() {
    check(&[
        (r#"{"a": [1, 2}"#, r#"{"a": [1, 2]}"#),
        (r#"{"a": [1, 2, "b": 3}"#, r#"{"a": [1, 2], "b": 3}"#),
        (r#"{"a": {"b": 1}"#, r#"{"a": {"b": 1}}"#),
        (r#"{"a": 1]"#, r#"{"a": 1}"#),
        ("[1, 2}", "[1, 2]"),
        (r#"{"a": 1}}"#, r#"{"a": 1}"#),
        (r#"{"a": 1}}]}"#, r#"{"a": 1}"#),
        ("[1, 2]]", "[1, 2]"),
        (r#"[{"a": 1, {"a": 2}]"#, r#"[{"a": 1}, {"a": 2}]"#),
        (r#"[{"a": "x" {"a": "y"}]"#, r#"[{"a": "x"}, {"a": "y"}]"#),
        (r#"[{"a": {"b": 1}, {"a": {"b": 2}}]"#, r#"[{"a": {"b": 1}}, {"a": {"b": 2}}]"#),
        (r#"{"a": 1}, "b": 2}"#, r#"{"a": 1, "b": 2}"#),
        (r#"{"a": {"b": 1}}, "c": 2}"#, r#"{"a": {"b": 1}, "c": 2}"#),
        (r#"{"a": [1, 2}, "b": [3, 4}, "c": 5}"#, r#"{"a": [1, 2], "b": [3, 4], "c": 5}"#),
        (r#"{"a": [1, 2]], "b": 3}"#, r#"{"a": [1, 2], "b": 3}"#),
        (r#"[{"a": 1}, "b": 2}, {"a": 3, "b": 4}]"#, r#"[{"a": 1, "b": 2}, {"a": 3, "b": 4}]"#),
        (r#"[{"a": 1}, "a": 2}, {"a": 3}]"#, r#"[{"a": 1}, {"a": 2}, {"a": 3}]"#),
        (r#"["a": 1, "b": 2]"#, r#"[{"a": 1, "b": 2}]"#),
        (r#"{"list": ["a": 1, "b": 2], "c": 3}"#, r#"{"list": [{"a": 1, "b": 2}], "c": 3}"#),
        (r#"{"a": [1], [2], "b": 3}"#, r#"{"a": [1, 2], "b": 3}"#),
        (r#"{"a": ["x"], ["y"], ["z"], "b": 3}"#, r#"{"a": ["x", "y", "z"], "b": 3}"#),
        (
            r#"{"a": [[1, 2], [3, 4]], [5, 6]], "b": 3}"#,
            r#"{"a": [[1, 2], [3, 4], [5, 6]], "b": 3}"#,
        ),
        (r#"{"a": [[1, 2], 3, 4], [5, 6]]}"#, r#"{"a": [[1, 2], [3, 4], [5, 6]]}"#),
        (
            r#"{"a": [["b", "c"], "d", "e"], ["f", "g"], ["h", "i"]]}"#,
            r#"{"a": [["b", "c"], ["d", "e"], ["f", "g"], ["h", "i"]]}"#,
        ),
        (r#"{"a": "x"}, "b" "y"}"#, r#"{"a": "x", "b": "y"}"#),
        // One too many.
        (r#"{"a": [{"b": 1}}, {"b": 2}], "c": 3}"#, r#"{"a": [{"b": 1}, {"b": 2}], "c": 3}"#),
        (
            r#"{"a": [{"b": [1]], "c": 2}, {"b": [3], "c": 4}], "d": 5}"#,
            r#"{"a": [{"b": [1], "c": 2}, {"b": [3], "c": 4}], "d": 5}"#,
        ),
        // The wrong kind.
        (r#"{"a": {"b": 1], "c": 2}"#, r#"{"a": {"b": 1}, "c": 2}"#),
        (r#"{"a": {"b": [1}, "c": 2}, "d": 3}"#, r#"{"a": {"b": [1], "c": 2}, "d": 3}"#),
        (r#"{"a": [[1, 2}, [3, 4]], "b": 5}"#, r#"{"a": [[1, 2], [3, 4]], "b": 5}"#),
        (r#"{"a": [{"b": 1], {"b": 2}], "c": 3}"#, r#"{"a": [{"b": 1}, {"b": 2}], "c": 3}"#),
        (r#"{"a": {"b": 1}, "c": {], "d": 2}"#, r#"{"a": {"b": 1}, "c": {}, "d": 2}"#),
        // Both of them.
        (r#"{"a": [1, 2}, "b": {"c": 3]}, "d": 4}"#, r#"{"a": [1, 2], "b": {"c": 3}, "d": 4}"#),
        (r#"{{"a": 1}}"#, r#"{"a": 1}"#),
        (r#"{"x": {{"a": 1}}, "y": 2,}"#, r#"{"x": {"a": 1}, "y": 2}"#),
        (r#""a": 1, "b": 2}"#, r#"{"a": 1, "b": 2}"#),
        (r#"{"a": (1, 2), "b": 3)"#, r#"{"a": [1, 2], "b": 3}"#),
    ]);
}

#[test]
fn the_indentation_helps() {
    check(&[
        ("{\n  \"x\": {\n    \"a\": 1,\n  \"y\": 4\n}", r#"{"x": {"a": 1}, "y": 4}"#),
        ("{\n  \"x\": {\n    \"a\": [1, 2\n  },\n  \"y\": 4\n}", r#"{"x": {"a": [1, 2]}, "y": 4}"#),
        ("{\n  \"a\": [\n    1,\n    2\n  },\n  \"b\": 3\n}", r#"{"a": [1, 2], "b": 3}"#),
        (
            "{\n  \"x\": {\n    \"a\": [\n      1\n    },\n    \"b\": 2\n  },\n  \"y\": 4\n}",
            r#"{"x": {"a": [1], "b": 2}, "y": 4}"#,
        ),
        (
            "[\n  {\n    \"a\": {\n      \"b\": 1\n  },\n  {\n    \"a\": {\n      \"b\": 2\n    }\n  }\n]",
            r#"[{"a": {"b": 1}}, {"a": {"b": 2}}]"#,
        ),
        (
            "{\n  \"a\": {\n    \"b\": {\n      \"c\": 1\n    }},\n    \"d\": 2\n  }\n}",
            r#"{"a": {"b": {"c": 1}, "d": 2}}"#,
        ),
        (
            "{\n  \"a\": [\n    [1, 2],\n    [3, 4,\n    [5, 6]\n  ],\n  \"b\": 7\n}",
            r#"{"a": [[1, 2], [3, 4], [5, 6]], "b": 7}"#,
        ),
        // It is wrong here, but the brackets are fine.
        (
            "{\n    \"x\": {\n        \"a\": 1,\n    \"b\": 2\n    },\n    \"y\": 3,\n}",
            r#"{"x": {"a": 1, "b": 2}, "y": 3}"#,
        ),
    ]);
}

#[test]
fn words_and_numbers() {
    check(&[
        ("[True, False, None, NONE]", "[true, false, null, null]"),
        (
            "[TRUE, undefined, NaN, Infinity, -Infinity, nil]",
            "[true, null, null, null, null, null]",
        ),
        ("{'a': True, 'b': None}", r#"{"a": true, "b": null}"#),
        ("[trueish, Falsehood, nullify]", r#"["trueish", "Falsehood", "nullify"]"#),
        ("[.5, 5., -.5, +5, +.5, 1.e3]", "[0.5, 5.0, -0.5, 5, 0.5, 1.0e3]"),
        ("[1_000, 0x1F, 0XfF, 1_000.5]", "[1000, 31, 255, 1000.5]"),
        (r#"{"a": 1,000, "b": 1,234,567.89}"#, r#"{"a": 1000, "b": 1234567.89}"#),
        (r#"{"a": 105,12, "b": 007}"#, r#"{"a": "105,12", "b": "007"}"#),
        ("[1/2, 50%, $5, 1.2.3, 10-20, 5 kg]", r#"["1/2", "50%", "$5", "1.2.3", "10-20", "5 kg"]"#),
        ("[2024-01-02, 0789, 1e5, 1E+5, 1e999]", r#"["2024-01-02", "0789", 1e5, 1E+5, "1e999"]"#),
        ("[12345678901234567890123, -0, 0.10,]", "[12345678901234567890123, -0, 0.10]"),
        (
            "{id: 746de9ad-d4ff-4c66-97d7-00a92ad46967}",
            r#"{"id": "746de9ad-d4ff-4c66-97d7-00a92ad46967"}"#,
        ),
    ]);
}

#[test]
fn python() {
    check(&[
        (
            "{'a': (1, 2), 'b': (3,), 'c': (4), 'd': ()}",
            r#"{"a": [1, 2], "b": [3], "c": 4, "d": []}"#,
        ),
        (
            "{'a': {1, 2}, 'b': {'x', 'y'}, 'c': {'z'}}",
            r#"{"a": [1, 2], "b": ["x", "y"], "c": ["z"]}"#,
        ),
        (
            "{'a': set(), 'b': dict(), 'c': dict(x=1, y='z')}",
            r#"{"a": [], "b": {}, "c": {"x": 1, "y": "z"}}"#,
        ),
        ("[Decimal('1.50'), UUID('5c'), Point(x=1, y=2)]", r#"["1.50", "5c", {"x": 1, "y": 2}]"#),
        ("[('a', 1), ('b', 2)]", r#"[["a", 1], ["b", 2]]"#),
        ("(1, 'a')", r#"[1, "a"]"#),
        ("OrderedDict([('a', 1)])", r#"[["a", 1]]"#),
        ("{'a': datetime.now(), 'b': 1}", r#"{"a": "datetime.now()", "b": 1}"#),
        ("{'a': 'one '\n      'two', 'b': 'x' 'y'}", r#"{"a": "one two", "b": "xy"}"#),
        (
            "{'a': '{\"b\": 1, '\n      '\"c\": [\"x\", '\n      '\"y\"]}'}",
            r#"{"a": "{\"b\": 1, \"c\": [\"x\", \"y\"]}"}"#,
        ),
    ]);
}

#[test]
fn javascript() {
    check(&[
        ("const x = {a: 1, b: [2, 3],};", r#"{"a": 1, "b": [2, 3]}"#),
        ("callback({\"a\": 1});", r#"{"a": 1}"#),
        (r#"{_id: ObjectId("5"), n: NumberLong(7)}"#, r#"{"_id": "5", "n": 7}"#),
        ("{a: 'x' + 'y', b: \"1\" +\n \"2\"}", r#"{"a": "xy", "b": "12"}"#),
        ("{a: /x[0-9]{2,3}/, b: 1}", r#"{"a": "/x[0-9]{2,3}/", "b": 1}"#),
        ("[1, 2, 3, ...]", "[1, 2, 3]"),
        ("[1, ..., 9]", "[1, 9]"),
        (r#"{"a": 1, ...}"#, r#"{"a": 1}"#),
        ("[…]", "[]"),
        (r#"{"a": "...", ...}"#, r#"{"a": "..."}"#),
    ]);
}

#[test]
fn comments() {
    check(&[
        ("{\"a\": 1, // one\n\"b\": 2 /* two */}", r#"{"a": 1, "b": 2}"#),
        ("/* first */ {\"a\": 1}", r#"{"a": 1}"#),
        ("// first\n{\"a\": /* x */ 1}", r#"{"a": 1}"#),
        ("{\"a\": 1, # one\n\"b\": 2 #two\n}", r#"{"a": 1, "b": 2}"#),
        ("[1, // one ]\n 2]", "[1, 2]"),
        (r#"{"a": {"b": 1 // comment }, "c": 2}"#, r#"{"a": {"b": 1}, "c": 2}"#),
        (r#"{"a": "/* no */", "b": "// no", c: 1}"#, r#"{"a": "/* no */", "b": "// no", "c": 1}"#),
        (r#"{"a": 1 /* not closed"#, r#"{"a": 1}"#),
        (r#"{"x": 1, some words "y": 2}"#, r#"{"x": 1, "y": 2}"#),
        (r#"{"x": 1, some words, "y": 2}"#, r#"{"x": 1, "y": 2}"#),
        (r#"{"x": "a", some words "y": "b "c", d"}"#, r#"{"x": "a", "y": "b \"c\", d"}"#),
        (r#"{"x": "a" words, "y": "b"}"#, r#"{"x": "a", "y": "b"}"#),
        (r#"{"x": "a" words}"#, r#"{"x": "a"}"#),
        (r#"{"x": ["a","b" words],"y": ["c"]}"#, r#"{"x": ["a", "b", "words"], "y": ["c"]}"#),
    ]);
}

#[test]
fn escapes() {
    check(&[
        ("{\"a\": \"one\ntwo\tthree\"}", r#"{"a": "one\ntwo\tthree"}"#),
        (r#"{"a": "it\'s"}"#, r#"{"a": "it's"}"#),
        (r#"{"a": "\x41\x62"}"#, r#"{"a": "Ab"}"#),
        ("{\"a\": \"one\\\ntwo\"}", r#"{"a": "one\ntwo"}"#),
        (r#"{"a": "\d+\.\d*", b: 1}"#, r#"{"a": "\\d+\\.\\d*", "b": 1}"#),
        (r#"{"a": "\bword\b \w"}"#, r#"{"a": "\\bword\\b \\w"}"#),
        (
            r#"{"a": "$\alpha \times \beta = \frac{1}{2} \neq \nu$"}"#,
            r#"{"a": "$\\alpha \\times \\beta = \\frac{1}{2} \\neq \\nu$"}"#,
        ),
        (r#"{"a": "\(x^2\)\nnew line\tand tab"}"#, r#"{"a": "\\(x^2\\)\nnew line\tand tab"}"#),
        (r#"{"a": "C:\Users\bob\new\test.txt"}"#, r#"{"a": "C:\\Users\\bob\\new\\test.txt"}"#),
        (r#"{"a": "C:\\Users\\bob", b: 1}"#, r#"{"a": "C:\\Users\\bob", "b": 1}"#),
        (r#"{"a": "Q:\nWhy?\nA:\nSo", b: 1}"#, r#"{"a": "Q:\nWhy?\nA:\nSo", "b": 1}"#),
        (r#"{"a": "\ud83d\ude00 \u263a", b: 1}"#, r#"{"a": "😀 ☺", "b": 1}"#),
        (r#"{"a": "\ud83d alone \ude00"}"#, "{\"a\": \"\u{fffd} alone \u{fffd}\"}"),
        (r#"{"a": "\u12", "b": "\uzzzz"}"#, r#"{"a": "\\u12", "b": "\\uzzzz"}"#),
        (r#"{"a": "snake\_case"}"#, r#"{"a": "snake_case"}"#),
        ("{\"a\": \"\u{1}\u{8}\u{c}\"}", r#"{"a": "\u0001\b\f"}"#),
        // These are valid without the text around them, but nobody means a form feed here.
        (r#"Here: {"a": "\frac{1}{2} \times 2"}"#, r#"{"a": "\\frac{1}{2} \\times 2"}"#),
        (r#"Here: {"a": "C:\new\folder"}"#, r#"{"a": "C:\\new\\folder"}"#),
        (r#"Here: {"a": "one\ntwo\tthree \\frac"}"#, r#"{"a": "one\ntwo\tthree \\frac"}"#),
        (r#"Here: {"a": "C:\temp"}"#, r#"{"a": "C:\\temp"}"#),
        (r#"Here: {"a": "c:\test\results.txt"}"#, r#"{"a": "c:\\test\\results.txt"}"#),
        (r#"Here: {"a": "a \neq b"}"#, r#"{"a": "a \\neq b"}"#),
        (r#"Here: {"a": "5 \text{ m/s}"}"#, r#"{"a": "5 \\text{ m/s}"}"#),
        (r#"Here: {"a": "e^{-t/\tau}"}"#, r#"{"a": "e^{-t/\\tau}"}"#),
    ]);
}

/// Each case is what stands between the quotes of a string, and what it means. Without the second
/// one, it means all that is there.
fn check_strings(cases: &[(&str, Option<&str>)]) {
    let mut wrong = 0;
    for &(text, expected) in cases {
        let expected = expected.unwrap_or(text);
        let document = format!("Here you are:\n```json\n{{\"a\": \"{text}\", \"b\": 1}}\n```");
        let found = repaired(&document);
        if found != serde_json::json!({"a": expected, "b": 1}) {
            println!("text      {text}\nexpected  {expected:?}\nfound     {found}\n");
            wrong += 1;
        }
    }
    assert_eq!(wrong, 0, "of {} cases", cases.len());
}

#[test]
fn backslashes_in_paths() {
    check_strings(&[
        (r"C:\Users\bob\Lib\test\test_dtrace.py", None),
        (r"Python312\Lib\test\test_dtrace.py", None),
        (r"C:\Users\bob\Lib\site-packages\pip\_internal\cli.py", None),
        (r"pip\_vendor\rich\_cell_widths.py", None),
        (r"flask\__init__.py", None),
        (r"a.io-1949cf8c6b5b557f\r-efi-7.2.0\src\lib.rs", None),
        (r"Git\usr\share\vim\indent\r.vim", None),
        (r"libc\src\new\netbsd\mod.rs", None),
        (r"C:\Program Files\nodejs\npm.cmd", None),
        (r"C:\Program Files (x86)\new\x.cmd", None),
        (r"C:\temp\", None),
        (r"C:\x86\x509.rs", None),
        (r"\\server\share\new\file.txt", None),
        (r"\\?\C:\new\file.txt", None),
        (r"\\.\pipe\name \d", None),
        // The end of a line can be directly after it, or directly before it.
        (r"See src\type_traits.rs.\n\nNext, x\d", Some("See src\\type_traits.rs.\n\nNext, x\\d")),
        (r"The files:\nsrc\app.py\nsrc\lib.py", Some("The files:\nsrc\\app.py\nsrc\\lib.py")),
        (
            r"zoneinfo\America\Toronto\nzoneinfo\America\New_York",
            Some("zoneinfo\\America\\Toronto\nzoneinfo\\America\\New_York"),
        ),
        (r"one\ntwo\nsrc\main.rs", Some("one\ntwo\nsrc\\main.rs")),
        (r"one\ntwo\nthree\nfour\dir\main.rs", Some("one\ntwo\nthree\nfour\\dir\\main.rs")),
        (r"one\ntwo\nthree and four\new\dir", Some("one\ntwo\nthree and four\\new\\dir")),
        (r"src\main.rs\tnew", Some("src\\main.rs\tnew")),
        (r"cd C:\Users\bob\nthen run it.\nOK", Some("cd C:\\Users\\bob\nthen run it.\nOK")),
        (r"C:\temp\nDone \d", Some("C:\\temp\nDone \\d")),
        // These are no paths, but lists.
        (r"a:\tfirst\nb:\tsecond \d", Some("a:\tfirst\nb:\tsecond \\d")),
        (r"Capitals:\nA:\tParis\nC:\tRome \d", Some("Capitals:\nA:\tParis\nC:\tRome \\d")),
        (r"Words:\nb:\tone\nc:\ttwo \d", Some("Words:\nb:\tone\nc:\ttwo \\d")),
        (r"Q:\twhat? \d", Some("Q:\twhat? \\d")),
        // What is in a path says nothing about the others.
        (r"C:\x\n_a.json has (\alpha)\ne 5", None),
        (r"C:\x\t_a.json has (\alpha)\to 5", None),
    ]);
}

#[test]
fn backslashes_in_code() {
    check_strings(&[
        (
            r"import re\n\ni = 0\nm = re.match('\d+', x)\nu = 5\nnot x\nto = 3\n",
            Some("import re\n\ni = 0\nm = re.match('\\d+', x)\nu = 5\nnot x\nto = 3\n"),
        ),
        (r"import re\ni = 0\ne = 5\nm = '\d'\n", Some("import re\ni = 0\ne = 5\nm = '\\d'\n")),
        (
            r"lo = 1\nmid = 2\n\tto = 3\n\ttan = 5\n\\d \w",
            Some("lo = 1\nmid = 2\n\tto = 3\n\ttan = 5\n\\d \\w"),
        ),
        (r"a.\ne.g. \d", Some("a.\ne.g. \\d")),
        (r"one\d\ntwo", Some("one\\d\ntwo")),
        (r"if x:\n\to = 5 \d", Some("if x:\n\to = 5 \\d")),
        (r"\\d+ \w", Some(r"\d+ \w")),
        (r"^\\.\d+$", Some(r"^\.\d+$")),
        // Which quote is open says if it needs a backslash.
        (r"print('it\'s') \d", None),
        (r"print('it\'s')", None),
        (r"if x == '\'': pass", None),
        (r"it\'s \d", Some(r"it's \d")),
        (r"it\'s", Some("it's")),
        (r"He said \'hi\'.", Some("He said 'hi'.")),
        (r"it's about \'x\'", Some("it's about 'x'")),
        (r"say 'x\nand \'y\'", Some("say 'x\nand 'y'")),
        // These are two, because the other one has nobody doubled either.
        (r"path.replace('\\', '/') \d", None),
        (r"/^[\x20-\x7e]+$/ and \x41", None),
        (r"[^\x41]", None),
        (r"[a-z\x41-\x43]", None),
        (r"A-\x41", Some("A-A")),
        // Templates of JavaScript go over many lines.
        (r"const a = `\n  Use \`x\`.\n`;", Some("const a = `\n  Use \\`x\\`.\n`;")),
        (r"a(`\n${b.map((c) => `\`${c}\``)}\n`)", Some("a(`\n${b.map((c) => `\\`${c}\\``)}\n`)")),
        (r"Use \`x\` and \`y\`.", Some("Use `x` and `y`.")),
        (r"```js\nconst a = \`x\`;\n```", Some("```js\nconst a = `x`;\n```")),
        (r"\`\`\`js\nconst a = \`x\`;\n\`\`\`", Some("```js\nconst a = `x`;\n```")),
        (r"path.replace('\\', '/') \\d \w", Some(r"path.replace('\', '/') \d \w")),
        (r"[^\\] \d", None),
        (r"[^/\\]+\.py", None),
        // Characters by their number.
        (r"\x1b[31mred\x1b[0m", None),
        (r"b'\xc3\xa9'", None),
        (r"b'\x41'", None),
        (r"The byte `\xff` is wrong.", None),
        (r"\x3cb\x3e", Some("<b>")),
        (r"caf\xe9", Some("café")),
        // Markdown.
        (r"snake\_case and \_\_init\_\_", Some("snake_case and __init__")),
        (r"/\_.*/", None),
        // The command of a shell goes on, but not the string of a program.
        (r"docker run \\\n  -p 80", Some("docker run \\\n  -p 80")),
        ("docker run \\\n  -p 80", None),
        ("docker run \\\r\n  -p 80", None),
        ("one\\\ntwo", Some("one\ntwo")),
    ]);
}

#[test]
fn backslashes_in_latex() {
    check_strings(&[
        (r"$\nu = \alpha$", None),
        (r"E = h\nu and \alpha", None),
        (r"\frac{h\nu}{2}", None),
        (r"x \to \infty, \tan x", None),
        (r"A^\top \neq B", None),
        (r"\boxed{5}", None),
        (r"\frac{1}{2}\ne\frac{1}{3}", None),
        (r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}", None),
        (
            r"The frequency \nu is \alpha.\n\nNext line.",
            Some("The frequency \\nu is \\alpha.\n\nNext line."),
        ),
        (r"p \nmid q \in X\nThe rest", Some("p \\nmid q \\in X\nThe rest")),
        (r"a.\ne.g. \alpha", Some("a.\ne.g. \\alpha")),
        (r"\alpha\nnot \beta", Some("\\alpha\nnot \\beta")),
    ]);
}

#[test]
fn thought_tags_in_strings_are_data() {
    for tag in ["</think>", "</thinking>", "</reasoning>"] {
        for value in [
            serde_json::json!({"x": tag, "y": [1, 2]}),
            serde_json::json!([format!("an escaped quote \"{tag}\""), [1]]),
            serde_json::json!([{"x": "a backslash \\"}, tag, {"z": 2}]),
        ] {
            let document = value.to_string();
            for prefix in ["Here is JSON: ", "Thoughts: [0]</thinking>", "<think>[0]</think>"] {
                assert_eq!(repaired(&format!("{prefix}{document}")), value);
            }
            assert_eq!(repaired(&format!("```json\n{document}\n```")), value);
        }
    }
}

#[test]
fn json_in_a_longer_text() {
    check(&[
        ("```json\n{\"a\": 1}\n```", r#"{"a": 1}"#),
        ("```\n{\"a\": 1}\n```", r#"{"a": 1}"#),
        ("```{\"a\": 1}```", r#"{"a": 1}"#),
        ("```json {\"a\": 1} ```", r#"{"a": 1}"#),
        ("Sure! Here it is:\n\n```json\n{\"a\": 1,}\n```\n\nAnything else?", r#"{"a": 1}"#),
        ("Here is the JSON: {\"a\": [1, 2,]} I hope {this} helps!", r#"{"a": [1, 2]}"#),
        (
            "Here is the JSON: {\n  \"items\": [\n    {\"id\": 1},\n    {\"id\": 2}\n  ]\n}\nDone.",
            r#"{"items": [{"id": 1}, {"id": 2}]}"#,
        ),
        ("The numbers:\n[1, 2, 3]", "[1, 2, 3]"),
        ("As [1] and [2] say: {\"a\": 1}", r#"{"a": 1}"#),
        ("[as requested] Here: {\"a\": 1}", r#"{"a": 1}"#),
        ("Use {\"a\": \"...\"} like this:\n```json\n{\"a\": \"real\"}\n```", r#"{"a": "real"}"#),
        ("<think>Maybe {\"a\": 0}?</think>\n{\"a\": 1}", r#"{"a": 1}"#),
        (r#"<think>{"draft": "unfinished</think>{"answer": 42}"#, r#"{"answer": 42}"#),
        ("<reasoning>[\"unfinished</reasoning>\n[1,2]", "[1,2]"),
        // Not even if there is more of it in the thoughts.
        (
            "<think>Maybe\n```json\n{\"a\": [1, 2, 3], \"b\": \"a long text\"}\n```\nNo.</think>\n{\"a\": 1}",
            r#"{"a": 1}"#,
        ),
        ("<reasoning>{\"a\": [1, 2, 3], \"b\": {}}</reasoning> {\"a\": 1}", r#"{"a": 1}"#),
        ("Thoughts: [1, 2, 3, 4]</thinking>[5]", "[5]"),
        ("Thoughts: [1, 2] or [I don't know]</thinking>[5]", "[5]"),
        ("<think>It is {\"a\": 1}</think> Done.", r#"{"a": 1}"#),
        // The same words can be in a string of the answer.
        (
            r#"Answer: {"note": "close </think> then {\"b\": 2}", "a": 1}"#,
            r#"{"note": "close </think> then {\"b\": 2}", "a": 1}"#,
        ),
        (
            r#"Answer: {"note": "close </think> then {\"b\": 2}", "a": 1,}"#,
            r#"{"note": "close </think> then {\"b\": 2}", "a": 1}"#,
        ),
        (
            r#"<think>Is it {"a": 0}?</think> Yes: {"a": "</think> [1]", "b": "</reasoning> [2]"}"#,
            r#"{"a": "</think> [1]", "b": "</reasoning> [2]"}"#,
        ),
        (r#"Is it {"a": "</think> [0]"}? No.</think> {"a": 1}"#, r#"{"a": 1}"#),
        (
            r#"Answer: {"note": "a </think> then {\"b\": 2"#,
            r#"{"note": "a </think> then {\"b\": 2"}"#,
        ),
        (
            r#"Answer: {'note': 'a </think> then {b}', 'a': 1}"#,
            r#"{"note": "a </think> then {b}", "a": 1}"#,
        ),
        (
            r#"Answer: {'note': 'a </think> then {b', 'a': 1}"#,
            r#"{"note": "a </think> then {b", "a": 1}"#,
        ),
        ("Answer: {“note”: “a </think> then [b]”}", r#"{"note": "a </think> then [b]"}"#),
        (r#"Answer: [{"a": "</think>"}, {"b": 1}]"#, r#"[{"a": "</think>"}, {"b": 1}]"#),
        (
            r#"<think>Is it {"a": "</think>"}?</think> {"a": "</think> {"}"#,
            r#"{"a": "</think> {"}"#,
        ),
        (r#"Maybe {it doesn't} or {"a": 0}</think>{"a": 1}"#, r#"{"a": 1}"#),
        // Here, the thoughts just stop in the middle of something.
        (r#"<think>Maybe {"a": "x</think>{"a": 1}"#, r#"{"a": 1}"#),
        (r#"Maybe {"a": </think>{"a": 1}"#, r#"{"a": 1}"#),
        ("Result: {name: \"x\", ok: True}", r#"{"name": "x", "ok": true}"#),
        ("{\n\"a\" \"x\",\n\"b\": {\"c\": 1}\n}", r#"{"a": "x", "b": {"c": 1}}"#),
        ("{\"a\" [{\"b\": 1}], \"c\": 2}", r#"{"a": [{"b": 1}], "c": 2}"#),
        ("{\"a\": 1}\nNote: \"a\" is the first letter.", r#"{"a": 1}"#),
        ("{\"a\": \"x\"} is the \"answer\".", r#"{"a": "x"}"#),
        ("```json\n{\"a\": \"x\n```\nThis is \"it\".", r#"{"a": "x"}"#),
        (
            "{\"code\": \"```python\nprint(\"x\")\n```\", \"b\": 1}",
            r#"{"code": "```python\nprint(\"x\")\n```", "b": 1}"#,
        ),
        (
            "```json\n{\"code\": \"```python\nprint(1)\n```\", \"b\": 1}\n```",
            r#"{"code": "```python\nprint(1)\n```", "b": 1}"#,
        ),
        (
            "{\"code\": ```python\nprint(\"x\")\n```, \"b\": 1}",
            r#"{"code": "print(\"x\")\n", "b": 1}"#,
        ),
        ("\u{feff}{\"a\": 1}", r#"{"a": 1}"#),
        ("json\n{\"a\": 1}", r#"{"a": 1}"#),
        ("\"{\"a\": 1}\"", r#"{"a": 1}"#),
        // This is a number, only a very large one.
        (
            "Here: [\"a \", 1e400, [\"b\"], 1e400, \" c\"]",
            r#"["a ", "1e400", ["b"], "1e400", " c"]"#,
        ),
    ]);
}

/// There are no quotes around the first name and the first value, so the bracket of the object is
/// not as clear as the one of the list in it.
#[test]
fn objects_that_start_without_quotes() {
    let ann = r#"{"name": "Ann", "tags": ["a", "b"]}"#;
    check(&[
        ("{\n  name: Ann,\n  \"tags\": [\"a\", \"b\"]\n}", ann),
        ("{\n  name: Ann\n  \"tags\": [\"a\", \"b\"]\n}", ann),
        ("{\n  name: Ann,\n  tags: [\"a\", \"b\"]\n}", ann),
        ("{\n  name: Ann,\n  \"tags\": [\"a\", \"b\"\n}", ann),
        ("{\n  name: Ann,\n  \"tags\": [\"a\", \"b", ann),
        ("{name: Ann, \"tags\": [\"a\", \"b\"]}", ann),
        ("{name: Ann, tags: [\"a\", \"b\"]}", ann),
        ("Here it is: {name: Ann, \"tags\": [\"a\", \"b\"]} Done.", ann),
        ("Here it is: {name: Ann,\n \"tags\": [\n  \"a\",\n  \"b\"\n ]\n}\nDone.", ann),
        ("Here it is:\n```\n{\n  name: Ann,\n  \"tags\": [\"a\", \"b\"]\n}\n```", ann),
        (
            "{\n  first name: Ann, the great, \n  \"tags\": [\"a\"]\n}",
            r#"{"first name": "Ann, the great", "tags": ["a"]}"#,
        ),
        (
            "{name: Ann, \"smile\": \":}\", \"tags\": [\"a\"]}",
            r#"{"name": "Ann", "smile": ":}", "tags": ["a"]}"#,
        ),
        // This only says what the real one looks like.
        (
            "{\n  name: string,\n  tags: string[]\n}\n\n{\"name\": \"Ann\", \"tags\": [\"a\", \"b\"]}",
            ann,
        ),
        (
            "```\n{\n  name: string,\n  tags: string[]\n}\n```\nHere:\n```json\n{\"name\": \"Ann\", \"tags\": [\"a\", \"b\"]}\n```",
            ann,
        ),
        (
            "interface Person {\n  name: string;\n  \"tags\": string[];\n}\n\n{\"name\": \"Ann\", \"tags\": [\"a\", \"b\"]}",
            ann,
        ),
        ("body {color: red; margin: 0} and {\"name\": \"Ann\", \"tags\": [\"a\", \"b\"]}", ann),
    ]);
}

#[test]
fn several_documents() {
    check(&[
        ("{\"a\": 1}\n{\"a\": 2}\n{\"a\": 3}\n", r#"[{"a": 1}, {"a": 2}, {"a": 3}]"#),
        ("{\"a\": 1}, {\"a\": 2}", r#"[{"a": 1}, {"a": 2}]"#),
        ("[1, 2][3, 4]", "[[1, 2], [3, 4]]"),
        (
            "First:\n```json\n{\"tool\": 1}\n```\nThen:\n```json\n{\"tool\": 2}\n```\n",
            r#"[{"tool": 1}, {"tool": 2}]"#,
        ),
        ("Take ```json {\"a\": 1} ``` and ```json [2] ``` too.", r#"[{"a": 1}, [2]]"#),
    ]);
}

#[test]
fn single_values() {
    check(&[
        ("True", "true"),
        ("None", "null"),
        ("'text'", r#""text""#),
        ("\"New Yor", r#""New Yor""#),
        ("\"she said \"no\"\"", r#""she said \"no\"""#),
        ("1_000", "1000"),
        ("```json\n\"text\"\n```", r#""text""#),
        ("```\nTrue\n```", "true"),
        ("```42```", "42"),
        ("4,", "4"),
        ("done(5);", "5"),
        ("NumberLong(\"7\")", "\"7\""),
        ("move(1, 'left')", r#"[1, "left"]"#),
        ("1, 2, 3", "[1, 2, 3]"),
        ("\"a\", \"b\"]", r#"["a", "b"]"#),
        ("\"a\"\n\"b\"\n", r#"["a", "b"]"#),
        ("\"a\", \"b", r#"["a", "b"]"#),
        (r#"\"text\""#, r#""text""#),
        ("&quot;text&quot;", r#""text""#),
        // Models are asked for one word or number as well, and then they talk about it.
        ("Here it is:\n```json\n\"text\"\n```\nAnything else?", r#""text""#),
        ("Sure!\n\n```\nTrue\n```", "true"),
        ("The answer:\n  ```json\n  42\n  ```\nIt is 6 * 7.", "42"),
        ("```json\n5\n```\nand\n```json\n\"six\"\n```\n", r#"[5, "six"]"#),
        ("Use\n```python\n5\n```\nand you get\n```json\n\"six\"\n```", r#""six""#),
        ("```json\n5\n```\nor\n```json\n{\"a\": 1}\n```", r#"{"a": 1}"#),
    ]);
}

#[test]
fn documents_in_disguise() {
    check(&[
        (r#"{\"a\": \"b\", \"c\": [1, \"d\"]}"#, r#"{"a": "b", "c": [1, "d"]}"#),
        (r#"{\n  \"a\": \"one\\ntwo\"\n}"#, r#"{"a": "one\ntwo"}"#),
        (r#"{\\\"a\\\": 1}"#, r#"{"a": 1}"#),
        (r#"{\n  "a": 1,\n  "b": 2\n}"#, r#"{"a": 1, "b": 2}"#),
        ("{&quot;a&quot;: &quot;x &amp; y&quot;}", r#"{"a": "x & y"}"#),
        ("{\"a\": \"&quot;x&quot;\", b: 1}", r#"{"a": "&quot;x&quot;", "b": 1}"#),
        ("｛“a”：“x”，“b”：［1，2］｝", r#"{"a": "x", "b": [1, 2]}"#),
    ]);
}
