use super::*;
use openidea_plugin::ProcessOutput;
use openidea_plugin::mock::MockHost;
use openidea_plugin::syntax::Highlight;

const MAIN: &str = "syntax = \"v1\"\nimport \"sub/base.api\"\ntype (\n\tReq {\n\t\tBase\n\t\tId, Num int64 `path:\"id\"` // {\n\t\tTags map[string][]*Tag `json:\"tags\"`\n\t\tAt time.Time\n\t}\n\tTag struct {\n\t\tName string\n\t}\n)\n@server (\n\tprefix: /v1\n)\nservice user-api {\n\t@doc \"get\"\n\t@handler getUser\n\tget /users/:id/type (Req) returns ([]Tag)\n\t@handler ping\n\tget /ping\n}\n";
const BASE: &str = "type Base {\n\tTrace string\n}\n";

fn doc(text: &str) -> Document {
    Document { path: "/project/main.api".into(), language: "goctl-api".into(), version: 1, text: text.into() }
}

fn project() -> MockHost {
    let host = MockHost::install().with_capabilities(&["project.read", "events", "process:goctl"]);
    host.set_project_root(Some("/project"));
    host.add_file("/project/main.api", MAIN);
    host.add_file("/project/sub/base.api", BASE);
    host
}

fn at(text: &str, needle: &str) -> Position {
    text::position(text, text.find(needle).unwrap())
}

fn messages(text: &str) -> Vec<String> {
    Goctl.diagnostics(&doc(text)).into_iter().map(|d| d.message).collect()
}

#[test]
fn parses_types_routes_and_refs() {
    let api = parse(MAIN);
    let refs: Vec<_> = api.refs.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(refs, ["Base", "Tag", "Req", "Tag"]);
    let fields: Vec<_> = api.types[0].fields.iter().map(|f| f.text.as_str()).collect();
    assert_eq!(fields, ["Base", "Id", "Num", "Tags", "At"]);
    assert_eq!(api.services[0].name.text, "user-api");
    let routes: Vec<_> =
        api.services[0].routes.iter().map(|r| (r.label.as_str(), r.handler.as_ref().unwrap().text.as_str())).collect();
    assert_eq!(routes, [("get /users/:id/type", "getUser"), ("get /ping", "ping")]);
}

#[test]
fn survives_every_truncation_without_overlapping_tokens() {
    let text = format!("{MAIN}\"\\é\" `é /* é");
    for end in (0..=text.len()).filter(|&i| text.is_char_boundary(i)) {
        let api = parse(&text[..end]);
        for t in &api.tokens {
            let _ = &text[t.range.clone()];
        }
        assert!(api.tokens.windows(2).all(|w| w[0].range.end <= w[1].range.start));
        Goctl.outline("goctl-api", &text[..end]);
    }
}

#[test]
fn highlights_and_folds() {
    let tokens = Goctl.highlights("goctl-api", MAIN);
    let kind = |needle: &str| tokens.iter().find(|t| t.range.start == MAIN.find(needle).unwrap()).unwrap().kind;
    assert_eq!(kind("type ("), Highlight::Keyword);
    assert_eq!(kind("type (Req"), Highlight::StringSpecial, "a path segment");
    assert_eq!(kind("Req"), Highlight::Type);
    assert_eq!(kind("getUser"), Highlight::Function);
    let folds: Vec<_> = SyntaxProvider::folding(&mut Goctl, "goctl-api", MAIN).iter().map(|f| (f.start_line, f.end_line)).collect();
    assert_eq!(folds, [(3, 8), (9, 11), (16, 22), (2, 12), (13, 15)], "the brace in the comment is skipped");
}

#[test]
fn checks_types_across_imports() {
    let host = project();
    assert_eq!(messages(MAIN), [""; 0]);
    assert_eq!(messages("type A {\n\tX Nope\n\tX int\n}\ntype A {\n}\n"), [
        "Duplicate type A",
        "Duplicate type A",
        "Duplicate field X",
        "Unresolved type Nope"
    ]);
    assert_eq!(messages("import \"sub/base.api\"\ntype Base {\n}\n"), ["Duplicate type Base"]);
    assert_eq!(messages("import \"gone.api\"\ntype A {\n\tB\n}\n"), ["Cannot read gone.api"], "types are unknown while an import is missing");
    host.add_file("/project/sub/loop.api", "import \"../main.api\"\n");
    assert_eq!(messages("import \"sub/loop.api\"\ntype A {\n}\n"), [""; 0], "cycles end");
}

#[test]
fn navigates_to_declarations_imports_and_usages() {
    let _host = project();
    let go = |path: &str, text: &str, needle: &str| -> Vec<(String, u32)> {
        let doc = Document { path: path.into(), ..doc(text) };
        Goctl.definition(&doc, at(text, needle)).into_iter().map(|l| (l.path, l.range.start.line)).collect()
    };
    let (main, base) = ("/project/main.api", "/project/sub/base.api");
    assert_eq!(go(main, MAIN, "Base\n"), [(base.into(), 0)]);
    assert_eq!(go(main, MAIN, "Tag)"), [(main.into(), 9)]);
    assert_eq!(go(main, MAIN, "sub/base"), [(base.into(), 0)]);
    assert_eq!(go(main, MAIN, "Tag struct"), [(main.into(), 6), (main.into(), 19)]);
    assert_eq!(go(base, BASE, "Base"), [(main.into(), 4)], "used by a file that imports it");
}

#[test]
fn completes_types_and_tags() {
    let _host = project();
    let labels = |text: &str, needle: &str| -> Vec<(String, String)> {
        let mut p = at(text, needle);
        p.character += needle.len() as u32;
        Goctl.completion(&doc(text), p, None).into_iter().map(|i| (i.label, i.insert_text)).collect()
    };
    let has = |items: &[(String, String)], label: &str| items.iter().any(|(l, _)| l == label);
    let types = labels(MAIN, "returns ([]");
    assert!(has(&types, "Base") && has(&types, "Tag") && has(&types, "string") && !has(&types, "json"));
    assert!(labels(MAIN, "// ").is_empty());
    let text = "type A {\n\tUserName string \n\tB int ``\n}\n";
    assert!(labels(text, "UserName string ").contains(&("json".into(), "`json:\"${1:userName}\"`$0".into())));
    assert!(labels(text, "B int `").contains(&("json".into(), "json:\"${1:b}\"$0".into())));
    assert!(!has(&labels(text, "UserName str"), "json"));
}

#[test]
fn places_goctl_errors() {
    let out = "\u{1b}[31mError: bad.api 2:6 syntax error: expected 'IDENT', got '{'\u{1b}[0m\nUsage:\n";
    let error = goctl_error(out).unwrap();
    let d = goctl_diagnostic(&error, "/p/bad.api", "a\ntype {\n").unwrap();
    assert_eq!((d.range.start, d.range.end), (Position::new(1, 5), Position::new(1, 6)));
    assert_eq!(d.message, "syntax error: expected 'IDENT', got '{'");
    let d = goctl_diagnostic(&error, "/p/main.api", "\nimport \"x/bad.api\"\n").unwrap();
    assert_eq!(d.range.start, Position::new(1, 7), "shown on the import");
    assert!(goctl_diagnostic("missing service", "/p/a.api", "").is_none());
}

#[test]
fn validates_on_save_and_clears() {
    let host = project();
    host.on_process("goctl", |args, _| {
        assert_eq!(args[..3], ["api", "validate", "--api"]);
        Ok(ProcessOutput { status: Some(1), stdout: String::new(), stderr: "Error: main.api 1:1 bad".into() })
    });
    let save = [Event::FileSaved("/project/main.api".into())];
    Goctl.handle_events(&save, &host.invocation());
    assert_eq!(host.diagnostics()["/project/main.api"][0].message, "bad");
    host.on_process("goctl", |_, _| Ok(ProcessOutput { status: Some(0), stdout: String::new(), stderr: String::new() }));
    Goctl.handle_events(&save, &host.invocation());
    assert!(host.diagnostics().get("/project/main.api").is_none_or(|d| d.is_empty()));
}

#[test]
fn formats_the_unsaved_text() {
    let host = project();
    let options = || FormatOptions { tab_size: 4, insert_spaces: false };
    host.on_process("goctl", |_, stdin| {
        let ok = stdin == Some("a");
        let (status, stdout, stderr) = if ok { (0, "b\n\n", "") } else { (1, "", "x 1:1 bad") };
        Ok(ProcessOutput { status: Some(status), stdout: stdout.into(), stderr: stderr.into() })
    });
    assert_eq!(Goctl.format(&doc("a"), None, options()).unwrap()[0].text, "b\n");
    assert!(Goctl.format(&doc("broken"), None, options()).is_err());
}

#[test]
fn generates_with_settings() {
    let host = MockHost::install().with_capabilities(&["project.read", "events", "process:goctl"]);
    host.set_project_root(Some("/project"));
    let run = |file: &str, id: &str, answers: &[&str]| {
        host.add_file(file, "");
        host.select_paths(&[file]);
        for a in answers {
            host.answer_next_prompt(Some(&[a]));
        }
        Goctl.run_command(id, &host.invocation(), None)?;
        Ok::<_, Error>(host.terminals().last().unwrap().args.join(" "))
    };
    host.set_setting("style", "\"go_zero\"");
    assert_eq!(
        run("/project/a.api", "gen-api", &["/project/out"]).unwrap(),
        "api go --api /project/a.api --dir /project/out --style go_zero"
    );
    assert_eq!(
        run("/project/p/a.proto", "gen-rpc", &["/project/out", "/project/out/pb"]).unwrap(),
        "rpc protoc /project/p/a.proto --proto_path=/project/p --go_out=/project/out/pb --go-grpc_out=/project/out/pb --zrpc_out=/project/out --style go_zero"
    );
    host.set_setting("modelCache", "true");
    host.set_setting("templateHome", "\"/tpl\"");
    assert_eq!(
        run("/project/user.sql", "gen-model", &["/project/model", "shop"]).unwrap(),
        "model mysql ddl --src /project/user.sql --dir /project/model --database shop --cache --style go_zero --home /tpl"
    );
    assert!(run("/project/user.sql", "gen-api", &[]).is_err(), "wrong file type");
}

/// `API_CORPUS=<folder with .api files> cargo test corpus -- --ignored --nocapture`
/// prints what the plugin reports for real files, to compare with goctl.
#[test]
#[ignore = "needs API_CORPUS"]
fn corpus() {
    let host = MockHost::install();
    let root = slashes(&std::env::var("API_CORPUS").unwrap());
    host.set_project_root(Some(&root));
    let (mut dirs, mut files) = (vec![std::path::PathBuf::from(&root)], Vec::new());
    while let Some(dir) = dirs.pop() {
        for path in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "api") {
                let (path, text) = (slashes(path.to_str().unwrap()), std::fs::read_to_string(&path).unwrap());
                host.add_file(&path, &text);
                files.push(Document { path, ..doc(&text) });
            }
        }
    }
    for doc in files {
        for d in Goctl.diagnostics(&doc) {
            println!("REPORT {}:{} {}", doc.path, d.range.start.line + 1, d.message);
        }
    }
}
