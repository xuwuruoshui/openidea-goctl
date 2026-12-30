mod api;
#[cfg(test)]
mod tests;

use api::{Api, BUILTINS, Kind, Name, parse};
use openidea_plugin::diagnostics::DiagnosticsProvider;
use openidea_plugin::language_features::{FormatOptions, LanguageFeatures};
use openidea_plugin::providers::{CompletionItem, CompletionKind, Document, Providers};
use openidea_plugin::syntax::{Fold, Symbol, SymbolKind, SyntaxProvider, Token, bracket_folds};
use openidea_plugin::{
    Diagnostic, Error, Event, Invocation, Location, LogLevel, Plugin, Position, Range, Severity, TextEdit, host,
    register_plugin, text,
};
use std::collections::HashMap;

#[derive(Default)]
struct Goctl;

register_plugin!(Goctl, syntax, providers, diagnostics, language_features);

// --- commands and checks that run goctl --------------------------------------

impl Plugin for Goctl {
    fn run_command(&mut self, id: &str, ctx: &Invocation, _arg: Option<&str>) -> Result<Option<String>, Error> {
        let extension = match id {
            "gen-api" => ".api",
            "gen-rpc" => ".proto",
            "gen-model" => ".sql",
            _ => return Err(Error::NotFound(format!("command {id}"))),
        };
        let file = ctx
            .selected_paths()
            .into_iter()
            .next()
            .or_else(|| ctx.editor().map(|e| e.path()))
            .filter(|p| p.to_lowercase().ends_with(extension))
            .ok_or_else(|| Error::Failed(format!("open or select a {extension} file first")))?;
        let (dir, name) = file.rsplit_once(['/', '\\']).ok_or("the file has no folder")?;
        let out = host::pick_directory("Output directory", Some(dir))?.ok_or(Error::Cancelled)?;

        let mut args: Vec<String> = Vec::new();
        match id {
            "gen-api" => args.extend(["api", "go", "--api", &file, "--dir", &out].map(String::from)),
            "gen-rpc" => {
                let pb = ask("Directory for the generated .pb.go files", &format!("{out}/pb"))?;
                args.extend(["rpc", "protoc", &file].map(String::from));
                args.push(format!("--proto_path={dir}"));
                args.push(format!("--go_out={pb}"));
                args.push(format!("--go-grpc_out={pb}"));
                args.push(format!("--zrpc_out={out}"));
            }
            _ => {
                let database = ask("Database name", &name[..name.len() - extension.len()])?;
                args.extend(["model", "mysql", "ddl", "--src", &file, "--dir", &out].map(String::from));
                args.extend(["--database".into(), database]);
                if host::setting_bool("modelCache") == Some(true) {
                    args.push("--cache".into());
                    flag(&mut args, "--prefix", "modelCachePrefix");
                }
                flag(&mut args, "--ignore-columns", "modelIgnoreColumns");
            }
        }
        flag(&mut args, "--style", "style");
        if flag(&mut args, "--remote", "templateRemote") {
            flag(&mut args, "--branch", "templateBranch");
        } else {
            flag(&mut args, "--home", "templateHome");
        }
        host::open_terminal("goctl", "goctl", &args)?;
        Ok(None)
    }

    fn handle_events(&mut self, events: &[Event], _ctx: &Invocation) {
        for event in events {
            if let Event::FileOpened(path) | Event::FileSaved(path) = event
                && path.ends_with(".api")
                && let Err(e) = validate(path)
            {
                host::log(LogLevel::Warn, &format!("goctl api validate {path}: {e}"));
            }
        }
    }
}

fn ask(prompt: &str, value: &str) -> Result<String, Error> {
    host::input(prompt, Some(value))?.filter(|v| !v.trim().is_empty()).ok_or(Error::Cancelled)
}

/// Adds `name <setting>` unless the setting is empty.
fn flag(args: &mut Vec<String>, name: &str, setting: &str) -> bool {
    let value = host::setting_string(setting).unwrap_or_default();
    let value = value.trim();
    if !value.is_empty() {
        args.extend([name.to_owned(), value.to_owned()]);
    }
    !value.is_empty()
}

/// Publishes the first error `goctl api validate` finds: syntax, import cycles, …
fn validate(path: &str) -> Result<(), Error> {
    let project = host::project_of(path).ok_or_else(|| Error::NotFound(path.into()))?;
    let args = ["api", "validate", "--api", path].map(String::from);
    let out = project.run_process("goctl", &args, None)?;
    let text = project.read_file(path)?;
    let problem = if out.status == Some(0) { None } else { goctl_error(&format!("{}\n{}", out.stderr, out.stdout)) };
    let items: Vec<_> = problem.and_then(|e| goctl_diagnostic(&e, path, &text)).into_iter().collect();
    host::publish_diagnostics(path, &items)
}

/// The error line of goctl's output, without colours.
fn goctl_error(output: &str) -> Option<String> {
    let mut plain = String::new();
    let mut parts = output.split("\u{1b}[");
    plain.push_str(parts.next()?);
    for part in parts {
        plain.push_str(part.split_once('m').map_or("", |(_, rest)| rest));
    }
    let mut lines = plain.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.clone().next()?;
    Some(lines.find_map(|l| l.strip_prefix("Error: ")).unwrap_or(first).to_owned())
}

/// `[kind: ]file.api 2:8 message` as a problem of `path`.
fn goctl_diagnostic(error: &str, path: &str, text: &str) -> Option<Diagnostic> {
    // Files with only types are normal, and the rest is reported while typing.
    let known = ["missing service", "missing input", "unresolved type", "duplicate type expression", "not defined"];
    if known.iter().any(|m| error.contains(m)) {
        return None;
    }
    let words: Vec<&str> = error.split(' ').collect();
    let place = words.iter().enumerate().skip(1).find_map(|(i, w)| {
        let (line, column) = w.split_once(':')?;
        Some((i, line.parse::<u32>().ok()?, column.parse::<u32>().ok()?))
    });
    let mut range = Range::default();
    let mut message = error.to_owned();
    if let Some((i, line, column)) = place {
        let api = parse(text);
        let file = words[i - 1].rsplit(['/', '\\']).next().unwrap_or_default();
        if path.ends_with(file) {
            let at = text::offset(text, Position::new(line.saturating_sub(1), column.saturating_sub(1)))?;
            let end = api.tokens.iter().find(|t| t.range.contains(&at)).map_or(at, |t| t.range.end);
            range = span(text, at..end);
            message = words[i + 1..].join(" ");
        } else if let Some(import) = api.imports.iter().find(|n| n.text.ends_with(file)) {
            range = span(text, import.range.clone());
        }
    }
    let mut problem = Diagnostic::new(range, Severity::Error, message);
    problem.source = Some("goctl".into());
    Some(problem)
}

impl LanguageFeatures for Goctl {
    fn format(&mut self, doc: &Document, range: Option<Range>, _: FormatOptions) -> Result<Vec<TextEdit>, Error> {
        if range.is_some() {
            return Err("goctl can only format a whole file".into());
        }
        let args = ["api", "format", "--stdin"].map(String::from);
        let out = match host::project_of(&doc.path) {
            Some(project) => project.run_process("goctl", &args, Some(&doc.text))?,
            None => host::run_process("goctl", &args, Some(&doc.text))?,
        };
        if out.status != Some(0) || out.stdout.trim().is_empty() {
            let message = goctl_error(&out.stderr).unwrap_or_else(|| "goctl api format failed".into());
            return Err(Error::Failed(message));
        }
        // goctl prints one newline more than it writes to a file.
        let formatted = format!("{}\n", out.stdout.trim_end());
        if formatted == doc.text {
            return Ok(Vec::new());
        }
        Ok(vec![TextEdit { range: span(&doc.text, 0..doc.text.len()), text: formatted }])
    }
}

// --- files and their imports -------------------------------------------------

struct File {
    path: String,
    text: String,
    api: Api,
}

/// Parsed files by path, read at most once per request.
#[derive(Default)]
struct Files(HashMap<String, Option<File>>);

impl Files {
    fn with(doc: &Document) -> Self {
        let path = slashes(&doc.path);
        let file = File { path: path.clone(), text: doc.text.clone(), api: parse(&doc.text) };
        Self(HashMap::from([(path, Some(file))]))
    }

    fn get(&mut self, path: &str) -> Option<&File> {
        self.0
            .entry(path.to_owned())
            .or_insert_with(|| {
                let text = host::project_of(path)?.read_file(path).ok()?;
                Some(File { path: path.to_owned(), api: parse(&text), text })
            })
            .as_ref()
    }

    /// `path` and everything it imports, and whether all of it could be read.
    fn closure(&mut self, path: &str) -> (Vec<String>, bool) {
        let mut paths = vec![path.to_owned()];
        let mut complete = true;
        let mut next = 0;
        while next < paths.len() {
            let path = paths[next].clone();
            next += 1;
            match self.get(&path) {
                Some(file) => {
                    for import in &file.api.imports {
                        let target = resolve(&path, &import.text);
                        if !paths.contains(&target) {
                            paths.push(target);
                        }
                    }
                }
                None => complete = false,
            }
        }
        (paths, complete)
    }
}

fn slashes(path: &str) -> String {
    path.replace('\\', "/")
}

/// The file an import names, relative to the importing file's folder.
fn resolve(from: &str, import: &str) -> String {
    let import = slashes(import);
    if import.starts_with('/') || import.get(1..3) == Some(":/") {
        return import;
    }
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in import.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

fn span(text: &str, range: std::ops::Range<usize>) -> Range {
    Range { start: text::position(text, range.start), end: text::position(text, range.end) }
}

fn location(file: &File, range: &std::ops::Range<usize>, like: &str) -> Location {
    // Answer with the separators the IDE uses.
    let path = if like.contains('\\') { file.path.replace('/', "\\") } else { file.path.clone() };
    Location { path, range: span(&file.text, range.clone()) }
}

// --- editor features ---------------------------------------------------------

impl DiagnosticsProvider for Goctl {
    fn diagnostics(&mut self, doc: &Document) -> Vec<Diagnostic> {
        let path = slashes(&doc.path);
        let mut files = Files::with(doc);
        let (paths, complete) = files.closure(&path);
        let mut declared: HashMap<String, usize> = HashMap::new();
        for path in &paths {
            for ty in files.get(path).iter().flat_map(|f| &f.api.types) {
                *declared.entry(ty.name.text.clone()).or_default() += 1;
            }
        }
        let api = parse(&doc.text);
        let error = |name: &Name, message: String| {
            Diagnostic::new(span(&doc.text, name.range.clone()), Severity::Error, message)
        };
        let mut out = Vec::new();
        for ty in api.types.iter().filter(|t| declared[&t.name.text] > 1) {
            out.push(error(&ty.name, format!("Duplicate type {}", ty.name.text)));
        }
        for field in &api.duplicate_fields {
            out.push(error(field, format!("Duplicate field {}", field.text)));
        }
        for import in &api.imports {
            if host::project_of(&path).is_some() && files.get(&resolve(&path, &import.text)).is_none() {
                out.push(error(import, format!("Cannot read {}", import.text)));
            }
        }
        if complete {
            for name in api.refs.iter().filter(|r| !declared.contains_key(&r.text)) {
                out.push(error(name, format!("Unresolved type {}", name.text)));
            }
        }
        out
    }
}

impl Providers for Goctl {
    /// A type's declaration; on the declaration itself, its usages.
    fn definition(&mut self, doc: &Document, at: Position) -> Vec<Location> {
        let Some(at) = text::offset(&doc.text, at) else { return Vec::new() };
        let here = |r: &std::ops::Range<usize>| r.start <= at && at <= r.end;
        let path = slashes(&doc.path);
        let mut files = Files::with(doc);
        let api = parse(&doc.text);

        if let Some(import) = api.imports.iter().find(|i| here(&i.range)) {
            let target = resolve(&path, &import.text);
            return files.get(&target).map(|f| location(f, &(0..0), &doc.path)).into_iter().collect();
        }
        if let Some(name) = api.refs.iter().find(|r| here(&r.range)) {
            let (paths, _) = files.closure(&path);
            return paths
                .iter()
                .filter_map(|p| {
                    let file = files.get(p)?;
                    let ty = file.api.types.iter().find(|t| t.name.text == name.text)?;
                    Some(location(file, &ty.name.range, &doc.path))
                })
                .collect();
        }
        let Some(ty) = api.types.iter().find(|t| here(&t.name.range)) else { return Vec::new() };
        let mut users = vec![path.clone()];
        if let Some(found) = host::project_of(&doc.path).and_then(|p| p.find_files("**/*.api", 1000).ok()) {
            users.extend(found.iter().map(|p| slashes(p)).filter(|p| *p != path));
        }
        users.retain(|user| files.closure(user).0.contains(&path));
        let mut out = Vec::new();
        for user in users {
            if let Some(file) = files.get(&user) {
                let refs = file.api.refs.iter().filter(|r| r.text == ty.name.text);
                out.extend(refs.map(|r| location(file, &r.range, &doc.path)));
            }
        }
        out
    }

    fn completion(&mut self, doc: &Document, at: Position, _trigger: Option<&str>) -> Vec<CompletionItem> {
        let Some(at) = text::offset(&doc.text, at) else { return Vec::new() };
        let mut files = Files::with(doc);
        let api = parse(&doc.text);
        let inside = api.tokens.iter().find(|t| t.range.start < at && at < t.range.end);
        let in_type = api.types.iter().any(|t| t.range.contains(&at));
        let line = &doc.text[doc.text[..at].rfind('\n').map_or(0, |i| i + 1)..at];
        let mut words = line.split_whitespace();
        let field = words.next().unwrap_or_default();
        // `Name Type ` or `` Name Type ` ``: a tag may follow.
        let tag = in_type && (words.count() >= 2 || (line.ends_with([' ', '\t']) && line.split_whitespace().count() == 2));

        let mut out = Vec::new();
        match inside.map(|t| t.kind) {
            Some(Kind::Comment) => return out,
            Some(Kind::Str) => {
                if tag && doc.text[inside.unwrap().range.start..].starts_with('`') {
                    out.extend(tags(field, ""));
                }
                return out;
            }
            _ if tag => out.extend(tags(field, "`")),
            _ => {}
        }
        for word in ["returns", "map", "interface{}"] {
            out.push(CompletionItem::new(word, CompletionKind::Keyword));
        }
        out.extend(BUILTINS.iter().map(|t| CompletionItem::new(t, CompletionKind::Keyword)));
        let (paths, _) = files.closure(&slashes(&doc.path));
        for path in paths {
            for ty in files.get(&path).iter().flat_map(|f| &f.api.types) {
                out.push(CompletionItem::new(&ty.name.text, CompletionKind::Struct));
            }
        }
        out
    }
}

/// `json:"userName"` and the like for a field `UserName`.
fn tags<'a>(field: &'a str, quote: &'a str) -> impl Iterator<Item = CompletionItem> + 'a {
    let mut chars = field.trim_end_matches(',').chars();
    let name: String = chars.next().into_iter().flat_map(char::to_lowercase).chain(chars).collect();
    ["json", "form", "path", "header", "xml"].into_iter().map(move |tag| {
        let mut item = CompletionItem::new(tag, CompletionKind::Snippet);
        item.detail = Some(format!("{tag}:\"{name}\""));
        item.insert_text = format!("{quote}{tag}:\"${{1:{name}}}\"{quote}$0");
        item.snippet = true;
        item
    })
}

impl SyntaxProvider for Goctl {
    fn highlights(&mut self, _language: &str, text: &str) -> Vec<Token> {
        parse(text).tokens.into_iter().map(|t| Token { range: t.range, kind: t.highlight }).collect()
    }

    fn outline(&mut self, _language: &str, text: &str) -> Vec<Symbol> {
        let api = parse(text);
        let mut out: Vec<Symbol> = Vec::new();
        for ty in api.types {
            let parent = Some(out.len());
            out.push(symbol(ty.name.text, SymbolKind::Struct, ty.range, ty.name.range, None));
            for f in ty.fields {
                out.push(symbol(f.text, SymbolKind::Field, f.range.clone(), f.range, parent));
            }
        }
        for service in api.services {
            let parent = Some(out.len());
            out.push(symbol(service.name.text, SymbolKind::Module, service.range, service.name.range, None));
            for route in service.routes {
                let mut s = symbol(route.label, SymbolKind::Method, route.range.clone(), route.range, parent);
                s.detail = route.handler.map(|h| h.text);
                out.push(s);
            }
        }
        out
    }

    fn folding(&mut self, _language: &str, text: &str) -> Vec<Fold> {
        let skip: Vec<_> = api::lex(text)
            .into_iter()
            .filter(|t| matches!(t.kind, Kind::Str | Kind::Comment))
            .map(|t| t.range)
            .collect();
        let mut folds = bracket_folds(text, b'{', b'}', &skip);
        folds.extend(bracket_folds(text, b'(', b')', &skip));
        folds
    }
}

fn symbol(
    name: String,
    kind: SymbolKind,
    range: std::ops::Range<usize>,
    name_range: std::ops::Range<usize>,
    parent: Option<usize>,
) -> Symbol {
    Symbol { name, detail: None, kind, range, name_range, parent }
}
