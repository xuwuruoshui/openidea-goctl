//! A tolerant parser for goctl `.api` files: enough structure for the editor
//! features. goctl itself reports syntax errors.

use openidea_plugin::syntax::Highlight;
use std::ops::Range;

pub const METHODS: [&str; 9] = ["get", "post", "put", "delete", "patch", "head", "options", "connect", "trace"];
pub const BUILTINS: [&str; 21] = [
    "string", "bool", "int", "int8", "int16", "int32", "int64", "uint", "uint8", "uint16", "uint32", "uint64",
    "float32", "float64", "complex64", "complex128", "byte", "rune", "uintptr", "any", "error",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ident,
    Number,
    /// `"…"` or `` `…` ``
    Str,
    Comment,
    /// `@server`, `@doc`, `@handler`
    At,
    Punct,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: Kind,
    pub range: Range<usize>,
    pub highlight: Highlight,
}

#[derive(Clone, Debug)]
pub struct Name {
    pub text: String,
    pub range: Range<usize>,
}

#[derive(Clone, Debug)]
pub struct TypeDecl {
    pub name: Name,
    pub range: Range<usize>,
    pub fields: Vec<Name>,
}

#[derive(Clone, Debug)]
pub struct Route {
    pub handler: Option<Name>,
    /// `get /users/:id`
    pub label: String,
    pub range: Range<usize>,
}

#[derive(Clone, Debug)]
pub struct Service {
    pub name: Name,
    pub range: Range<usize>,
    pub routes: Vec<Route>,
}

#[derive(Clone, Debug, Default)]
pub struct Api {
    pub tokens: Vec<Token>,
    /// Import paths; the range includes the quotes.
    pub imports: Vec<Name>,
    pub types: Vec<TypeDecl>,
    pub services: Vec<Service>,
    /// Uses of declared (non-builtin) types.
    pub refs: Vec<Name>,
    pub duplicate_fields: Vec<Name>,
}

pub fn lex(text: &str) -> Vec<Token> {
    let b = text.as_bytes();
    let word = |c: u8| c == b'_' || c.is_ascii_alphanumeric() || c >= 0x80;
    let until = |from: usize, f: &dyn Fn(u8) -> bool| b[from..].iter().position(|&c| f(c)).map_or(b.len(), |n| from + n);
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let (kind, end, highlight) = match c {
            b'/' if b.get(i + 1) == Some(&b'/') => (Kind::Comment, until(i, &|c| c == b'\n'), Highlight::Comment),
            b'/' if b.get(i + 1) == Some(&b'*') => {
                (Kind::Comment, text[i + 2..].find("*/").map_or(b.len(), |n| i + n + 4), Highlight::Comment)
            }
            b'`' => (Kind::Str, (until(i + 1, &|c| c == b'`') + 1).min(b.len()), Highlight::String),
            b'"' => {
                let mut end = i + 1;
                while end < b.len() && b[end] != b'"' && b[end] != b'\n' {
                    end += if b[end] == b'\\' && b.get(end + 1).is_some_and(|&c| c != b'\n') { 2 } else { 1 };
                }
                // An escaped multi-byte character may leave `end` inside it.
                while !text.is_char_boundary(end.min(b.len())) {
                    end += 1;
                }
                (Kind::Str, if b.get(end) == Some(&b'"') { end + 1 } else { end.min(b.len()) }, Highlight::String)
            }
            b'@' => (Kind::At, until(i + 1, &|c| !word(c)), Highlight::Attribute),
            c if c.is_ascii_digit() => (Kind::Number, until(i, &|c| !word(c)), Highlight::Number),
            c if word(c) => (Kind::Ident, until(i, &|c| !word(c)), Highlight::Variable),
            _ => (Kind::Punct, i + 1, Highlight::Punctuation),
        };
        out.push(Token { kind, range: i..end, highlight });
        i = end;
    }
    out
}

pub fn parse(text: &str) -> Api {
    let tokens = lex(text);
    let code = (0..tokens.len()).filter(|&i| tokens[i].kind != Kind::Comment).collect();
    let mut p = Parser { text, code, at: 0, api: Api { tokens, ..Api::default() } };
    p.file();
    p.api
}

struct Parser<'a> {
    text: &'a str,
    /// Indices of the tokens that aren't comments.
    code: Vec<usize>,
    at: usize,
    api: Api,
}

impl<'a> Parser<'a> {
    fn token(&self, ahead: usize) -> Option<&Token> {
        self.code.get(self.at + ahead).map(|&i| &self.api.tokens[i])
    }

    fn peek(&self, ahead: usize) -> &'a str {
        self.token(ahead).map_or("", |t| &self.text[t.range.clone()])
    }

    fn is(&self, kind: Kind) -> bool {
        self.token(0).is_some_and(|t| t.kind == kind)
    }

    fn start(&self) -> usize {
        self.token(0).map_or(self.text.len(), |t| t.range.start)
    }

    /// End of the token before the current one.
    fn end(&self) -> usize {
        self.at.checked_sub(1).map_or(0, |i| self.api.tokens[self.code[i]].range.end)
    }

    /// Whether the current token is on the line where the previous one ended.
    fn same_line(&self) -> bool {
        self.token(0).is_some() && !self.text[self.end()..self.start()].contains('\n')
    }

    fn bump(&mut self, highlight: Option<Highlight>) -> Name {
        let Some(&i) = self.code.get(self.at) else {
            return Name { text: String::new(), range: self.text.len()..self.text.len() };
        };
        self.at += 1;
        let token = &mut self.api.tokens[i];
        if let Some(h) = highlight {
            token.highlight = h;
        }
        Name { text: self.text[token.range.clone()].into(), range: token.range.clone() }
    }

    fn eat(&mut self, text: &str) -> bool {
        let found = self.peek(0) == text;
        if found {
            self.at += 1;
        }
        found
    }

    fn file(&mut self) {
        while let Some(token) = self.token(0) {
            let kind = token.kind;
            match self.peek(0) {
                "syntax" => {
                    self.bump(Some(Highlight::Keyword));
                }
                "import" => {
                    self.bump(Some(Highlight::Keyword));
                    let group = self.eat("(");
                    while self.is(Kind::Str) {
                        let path = self.bump(None);
                        let text = path.text.trim_matches(['"', '`']).to_owned();
                        self.api.imports.push(Name { text, range: path.range });
                        if !group {
                            break;
                        }
                    }
                }
                "info" => {
                    self.bump(Some(Highlight::Keyword));
                    self.pairs();
                }
                "type" => {
                    self.bump(Some(Highlight::Keyword));
                    if self.eat("(") {
                        while self.is(Kind::Ident) {
                            self.type_decl();
                        }
                        self.eat(")");
                    } else if self.is(Kind::Ident) {
                        self.type_decl();
                    }
                }
                "service" => self.service(),
                _ if kind == Kind::At => {
                    self.bump(None);
                    self.pairs();
                }
                _ => {
                    self.bump(None);
                }
            }
        }
    }

    /// `( key: value … )`, highlighting the keys.
    fn pairs(&mut self) {
        if !self.eat("(") {
            return;
        }
        while self.token(0).is_some() && !self.eat(")") {
            let key = self.is(Kind::Ident) && self.peek(1) == ":" && !self.same_line();
            self.bump(key.then_some(Highlight::Property));
        }
    }

    fn type_decl(&mut self) {
        let name = self.bump(Some(Highlight::Type));
        self.eat("=");
        let fields = self.data_type();
        self.api.types.push(TypeDecl { range: name.range.start..self.end(), name, fields });
    }

    /// Returns the fields when the type is a struct.
    fn data_type(&mut self) -> Vec<Name> {
        loop {
            match self.peek(0) {
                "*" => {
                    self.bump(None);
                }
                // `[]T`, `[3]T`, `[...]T`
                "[" => {
                    while self.token(0).is_some() && !self.eat("]") {
                        self.bump(None);
                    }
                }
                "map" if self.peek(1) == "[" => {
                    self.bump(Some(Highlight::Keyword));
                    self.bump(None);
                    self.data_type();
                    self.eat("]");
                }
                "struct" => {
                    self.bump(Some(Highlight::Keyword));
                }
                "interface" => {
                    self.bump(Some(Highlight::Keyword));
                    if self.eat("{") {
                        self.eat("}");
                    }
                    return Vec::new();
                }
                "{" => return self.fields(),
                _ => {
                    if self.is(Kind::Ident) {
                        self.type_ref();
                    }
                    return Vec::new();
                }
            }
        }
    }

    fn type_ref(&mut self) -> Name {
        let name = self.bump(Some(Highlight::Type));
        if self.eat(".") {
            // `time.Time`: declared in Go, not here.
            self.bump(Some(Highlight::Type));
        } else if !BUILTINS.contains(&name.text.as_str()) {
            self.api.refs.push(name.clone());
        }
        name
    }

    fn fields(&mut self) -> Vec<Name> {
        self.eat("{");
        let mut fields: Vec<Name> = Vec::new();
        while self.token(0).is_some() && !self.eat("}") {
            let first = fields.len();
            if self.eat("*") {
                if self.is(Kind::Ident) {
                    let name = self.type_ref();
                    fields.push(name);
                }
            } else if self.is(Kind::Ident) {
                self.at += 1;
                let embedded = !self.same_line() || self.is(Kind::Str) || matches!(self.peek(0), "}" | ".");
                self.at -= 1;
                if embedded {
                    let name = self.type_ref();
                    fields.push(name);
                } else {
                    loop {
                        let name = self.bump(Some(Highlight::Property));
                        fields.push(name);
                        if !self.eat(",") || !self.is(Kind::Ident) {
                            break;
                        }
                    }
                    self.data_type();
                }
            } else {
                self.bump(None);
            }
            for i in first..fields.len() {
                if fields[..i].iter().any(|f| f.text == fields[i].text) {
                    self.api.duplicate_fields.push(fields[i].clone());
                }
            }
        }
        fields
    }

    fn service(&mut self) {
        let start = self.bump(Some(Highlight::Keyword)).range.start;
        let from = self.start();
        while self.token(0).is_some() && self.peek(0) != "{" && self.same_line() {
            self.bump(Some(Highlight::Namespace));
        }
        let to = self.end().max(from);
        let name = Name { text: self.text[from..to].trim().into(), range: from..to };
        let mut routes = Vec::new();
        if self.eat("{") {
            let mut handler = None;
            while self.token(0).is_some() && !self.eat("}") {
                match self.peek(0) {
                    "@handler" => {
                        self.bump(None);
                        if self.is(Kind::Ident) {
                            handler = Some(self.bump(Some(Highlight::Function)));
                        }
                    }
                    "@doc" => {
                        self.bump(None);
                        self.pairs();
                    }
                    m if METHODS.contains(&m) => {
                        let route = self.route(handler.take());
                        routes.push(route);
                    }
                    _ => {
                        self.bump(None);
                    }
                }
            }
        }
        self.api.services.push(Service { name, range: start..self.end(), routes });
    }

    fn route(&mut self, handler: Option<Name>) -> Route {
        let method = self.bump(Some(Highlight::Keyword));
        let path = self.start();
        if self.peek(0) == "/" && self.same_line() {
            // The path is one run without spaces.
            self.bump(Some(Highlight::StringSpecial));
            while self.start() == self.end() && !matches!(self.peek(0), "(" | "") {
                self.bump(Some(Highlight::StringSpecial));
            }
        }
        let path = if self.end() > path { &self.text[path..self.end()] } else { "" };
        self.body();
        if self.peek(0) == "returns" {
            self.bump(Some(Highlight::Keyword));
            self.body();
        }
        Route { handler, label: format!("{} {path}", method.text), range: method.range.start..self.end() }
    }

    fn body(&mut self) {
        if self.eat("(") {
            self.data_type();
            self.eat(")");
        }
    }
}
