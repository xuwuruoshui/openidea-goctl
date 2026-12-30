# Goctl for OpenIDEA

[中文](README_CN.md)

[go-zero](https://go-zero.dev) support for [OpenIDEA](https://openidea.sh), modelled on
[goctl-intellij](https://github.com/zeromicro/goctl-intellij) and
[goctl-vscode](https://github.com/zeromicro/goctl-vscode). A community plugin, not published by the go-zero team.

## `.api` files

- Highlighting, structure view, folding and comments.
- Completion of types (also from imported files), keywords, live templates (`syntax`, `import`, `info`,
  `type`, `types`, `service`, `@server`, `@handler`, `@doc`, `get`, `post`, …) and field tags (`json`, `form`, `path`, …).
- Go to Declaration on a type or an import; on a type's declaration it lists the usages.
- While typing: duplicate types and fields, unresolved types, unreadable imports.
- On open and save: the first error of `goctl api validate`, such as a syntax error or an import cycle.
- Reformat Code with `goctl api format`: choose it in **Settings › Editor › Code Style › Formatter › Plugin formatters**.
- **File › New**: an empty API file or a full example.

## Generating code

Right-click a file in the editor or the project view:

| File | Command |
| --- | --- |
| `.api` | `goctl api go` |
| `.proto` | `goctl rpc protoc` |
| `.sql` | `goctl model mysql ddl` |

The plugin asks for the output folder and runs goctl in a terminal tab. Save the file first: goctl reads it from disk.
Naming style, templates (`--home`, `--remote`, `--branch`) and the model options are in the plugin's settings.

## Permissions

- `process:goctl` (high risk): runs [goctl](https://go-zero.dev/docs/tasks/installation/goctl) to format, check and generate.
  It must be on `PATH` when you allow the plugin; pick another executable in **Settings › Plugins**. No other program is started
  by the plugin; goctl itself runs `protoc` and, for `--remote`, `git`.
- `project.read`: reads imported `.api` files and reports problems.
- `events`: checks a file when it is opened or saved.

## Building

```sh
cargo test
openidea-plugin build
```

MIT licensed. The `.api` file icon is traced from the go-zero logo (MIT, © zeromicro).
