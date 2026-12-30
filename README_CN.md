# OpenIDEA 的 Goctl 插件

[English](README.md)

为 [OpenIDEA](https://openidea.sh) 提供 [go-zero](https://go-zero.dev) 支持，功能参照
[goctl-intellij](https://github.com/zeromicro/goctl-intellij) 和
[goctl-vscode](https://github.com/zeromicro/goctl-vscode)。这是社区插件，并非 go-zero 官方发布。

## `.api` 文件

- 高亮、结构视图、折叠、注释。
- 补全类型（含导入文件中的类型）、关键字、实时模板（`syntax`、`import`、`info`、`type`、`types`、`service`、
  `@server`、`@handler`、`@doc`、`get`、`post` 等）和字段标签（`json`、`form`、`path` 等）。
- 在类型或 import 上“转到声明”；在类型声明处则列出用法。
- 输入时检查：重复的类型和字段、未定义的类型、无法读取的 import。
- 打开和保存时检查：显示 `goctl api validate` 的第一个错误，如语法错误、循环引用。
- 用 `goctl api format` 格式化：在 **设置 › 编辑器 › 代码样式 › 格式化工具 › 插件格式化工具** 中选择本插件。
- **文件 › 新建**：空 API 文件或完整示例。

## 生成代码

在编辑器或项目视图中右键文件：

| 文件 | 命令 |
| --- | --- |
| `.api` | `goctl api go` |
| `.proto` | `goctl rpc protoc` |
| `.sql` | `goctl model mysql ddl` |

插件会询问输出目录，然后在终端标签页中运行 goctl。goctl 读取磁盘上的文件，请先保存。
命名风格、模板（`--home`、`--remote`、`--branch`）和 model 选项在插件设置中配置。

## 权限

- `process:goctl`（高风险）：运行 [goctl](https://go-zero.dev/docs/tasks/installation/goctl) 来格式化、检查和生成代码。
  允许插件运行时 goctl 必须在 `PATH` 中，也可以在 **设置 › 插件** 中另选可执行文件。插件不启动其他程序；
  goctl 自己会运行 `protoc`，使用 `--remote` 时还会运行 `git`。
- `project.read`：读取导入的 `.api` 文件并报告问题。
- `events`：在文件打开或保存时检查。

## 构建

```sh
cargo test
openidea-plugin build
```

MIT 许可证。`.api` 文件图标由 go-zero 标志转换为矢量图（MIT，© zeromicro）。
