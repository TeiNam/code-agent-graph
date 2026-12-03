# real-graph

![Rust](https://img.shields.io/badge/Rust-1.99-orange.svg)
![License](https://img.shields.io/badge/License-MIT-green.svg)

[![Buy Me A Coffee](https://img.shields.io/badge/Buy%20Me%20A%20Coffee-FFDD00?style=for-the-badge&logo=buy-me-a-coffee&logoColor=black)](https://buymeacoffee.com/teinam)

English | [한국어](README.ko.md)

A code graph for AI coding agents. real-graph indexes your repositories into an embedded graph database and answers two questions without the agent re-reading the code:

1. **What is in this file?** `outline` returns every symbol with its signature, line range, the tables it reads and writes, and who calls it.
2. **What else must I check if I change this?** `impact` returns the callers of a function, the frontend calls behind an endpoint, the code that reads a column, across repositories.

It is a CLI, an MCP server, and a plugin for both Claude Code and Codex. The graph is stored in [Relate](https://github.com/relatedb/relate), an embedded graph database, so there is no server to run.

> CLI and tool output is written in Korean. The labels are explained in [Reading the output](#reading-the-output).

## Contents

- [How it works](#how-it-works)
- [Measured effect](#measured-effect)
- [Install](#install)
- [Quick start](#quick-start)
- [Commands](#commands)
- [MCP tools](#mcp-tools)
- [Hooks](#hooks)
- [Targets](#targets)
- [Reading the output](#reading-the-output)
- [What is extracted](#what-is-extracted)
- [How references are resolved](#how-references-are-resolved)
- [Limits](#limits)
- [Apps, repositories and checkouts](#apps-repositories-and-checkouts)
- [Development](#development)

## How it works

```
repositories ──tree-sitter──▶ facts ──resolve──▶ graph (Relate) ──▶ CLI / MCP tools
 *.py *.ts *.tsx *.js          symbols, imports,   File, Symbol,       outline, impact,
 *.jsx *.mjs *.cjs *.rs        calls, SQL          Endpoint, ApiCall,  source, search,
 *.sql                                             Table, Column       note
```

- **Parse.** Each file is parsed with tree-sitter. Nothing is compiled or executed, and no language server is needed. Indexing this repository (58 files, about 800 symbols) takes about one second.
- **Resolve.** A reference becomes a confirmed link only when it resolves for certain: same file, an import, `self`/`this`, or a receiver whose type is written in the code. A method call on a receiver of unknown type is kept by name and reported as a name-only match, so nothing is silently dropped.
- **Connect across repositories.** A frontend `axios`/`fetch` call is paired with the backend endpoint that has the same method and path. SQL strings are tied to the tables and columns in your schema files.
- **Stay fresh.** Queries check whether files changed since the last index and re-index first.
- **Remember.** Notes (rules, pitfalls, review comments) attach to a file, symbol, endpoint, table or column and come back with every later `impact` on that target and `outline` of that file. A note older than its file is flagged so it can be checked instead of trusted.

## Measured effect

Measured on three of the author's own projects (Rust, Python + TypeScript, Tauri), with Claude Code on Sonnet, running the same task with and without real-graph. Tokens are total input tokens (new + cache read).

| Task | Tokens vs. without | Runs |
|---|---|---|
| Questions about how the code works (fresh index, no notes) | −29.7%, turns −37%, time −17% | 9 questions × 4 |
| Questions after an initial analysis (reading stored notes) | −12.5% | 9 questions × 2 |
| Edit: change a function with many callers (33 call sites) | −24.3% | 4 vs. 4 |
| Edit: add a field across many files (backend + frontend, TS + Rust) | about the same (−1%) | 2 tasks, 4 vs. 4 |

- It seems to help most when you ask how something works or where it is: 8 of the 9 questions used fewer tokens.
- For edits, the gain is small or none, but nothing got worse: all 24 edit runs compiled at the same rate with and without (`cargo check`, `tsc`), and both conditions missed the same test fixture once.
- The initial analysis that fills the notes cost about 4.1M tokens, so stored notes pay off only after roughly 30 questions per project. Notes are rarely written on their own during work.
- Runs vary by 30–50% within the same condition; read the edit numbers as "no loss" rather than a precise gain. Answer content was not graded (only that cited `file:line` exist), and large repositories (thousands of files) and Codex were not measured.

## Install

real-graph needs Rust 1.99 or newer. Install the binary first: the plugin's MCP server runs `real-graph serve`, so `real-graph` must be on your `PATH`.

```bash
cargo install --git https://github.com/TeiNam/code-agent-real-graph   # from GitHub
cargo install --path .                                            # from a clone
real-graph --version
```

`cargo install` puts the binary in `~/.cargo/bin`. If that folder is not on your `PATH`, add it or link the binary into one that is.

### Claude Code plugin

This repository is both the plugin and its marketplace. Inside Claude Code:

```
/plugin marketplace add TeiNam/code-agent-real-graph
/plugin install real-graph@real-graph
```

Claude Code 2.1.275 or newer can do it in one line: `/plugin install real-graph --marketplace TeiNam/code-agent-real-graph`. To try it from a clone without installing, run `claude --plugin-dir /path/to/code-agent-real-graph`.

### Codex plugin

```bash
codex plugin marketplace add TeiNam/code-agent-real-graph
codex plugin add real-graph@real-graph
```

A local clone works too: `codex plugin marketplace add /path/to/code-agent-real-graph`. Check the result with `codex plugin list --marketplace real-graph` and `codex mcp list`.

Both plugins add the `real-graph` skill (when to call which tool) and seven MCP tools. The Claude Code plugin also installs three [hooks](#hooks); the Codex plugin does not ship them. If the tools do not appear, check that `real-graph --version` works in the same shell.

### MCP server only

Any MCP client can run the server over stdio without the plugin. For Codex, add this to `~/.codex/config.toml`:

```toml
[mcp_servers.real-graph]
command = "real-graph"
args = ["serve"]
```

## Quick start

```bash
cd ~/projects/my-app             # a git repository, or a folder with repos.txt
real-graph add .                 # register it as an app and index it
real-graph outline src/notes.rs  # structure without opening the file
real-graph impact src/extract/tree.rs::line   # who depends on this function
real-graph impact user.nickname  # who reads or writes this column
real-graph explore "how does the hook gate Read"  # the source of the relevant symbols in one call
real-graph source src/hook.rs::cwd_of         # the body of one symbol
real-graph search receiver_key   # find a target by part of its name
```

`outline` on a file:

```
real-graph/src/source.rs
  pub const MAX_LINES: usize = 300  :11  한 심볼에서 돌려주는 최대 줄 수.
      used by 1곳: body
  fn body(store: &mut Store, app: &AppRef, cwd: &Path, raw: &str) -> Result<String>  :13-45
      uses    MAX_LINES, src/graph.rs::symbol_name, src/graph.rs::uid, src/impact.rs::Target, …
      수신자 미상 호출  context, first, max, join, …
      used by 1곳: source
  pub fn source(store: &mut Store, app: &AppRef, cwd: &Path, targets: &[String]) -> Result<String>  :48-57  심볼들의 본문. 하나라도 찾지 못하면 오류다.
      uses    body, src/registry.rs::AppRef, src/store.rs::Store
      used by 1곳: src/ops.rs::source
```

`impact` on a function. Each caller comes with the code of the calling line, so there is nothing left to grep:

```
대상: real-graph/src/extract/tree.rs::line

직접 의존 17곳 (고치면 함께 확인)
  real-graph
    src/extract/python.rs
      :176 report_unresolved  | line: line(node),
      :513 routes  | line: line(decorator),
      …
    src/extract/rust_symbols.rs
      :133 Builder.add  | line: line(node),
    …

간접 의존 202곳
  real-graph 202곳: src/extract/mod.rs, src/extract/python.rs, … 외 파일 18개
```

`source` on a symbol. It returns that body only, not the file:

```
real-graph/src/hook.rs::cwd_of  :65-68
65  pub fn cwd_of(payload: &str) -> Option<String> {
66      let parsed: Payload = serde_json::from_str(payload).ok()?;
67      (!parsed.cwd.is_empty()).then_some(parsed.cwd)
68  }
```

## Commands

| Command | What it does |
|---|---|
| `real-graph add <path>` | Registers a git repository, or a folder with `repos.txt`, as an app and indexes it |
| `real-graph add --app <name> <path>...` | Groups repositories that live in different folders into one app |
| `real-graph index` | Re-indexes the app. Queries do this on their own when files changed |
| `real-graph impact <target>...` | Direct dependents with the calling line of code, indirect dependents as counts per file, and what the target uses |
| `real-graph impact --full <target>` | The same layout without the caps: every name-only match, every file reached indirectly with its count, everything the target uses |
| `real-graph explore <question or names>` | Picks the relevant symbols and returns their source with line numbers, grouped by file (up to 16,000 characters), with what they call, who uses them and related notes. Naming a route also brings its handler and the frontend code that calls it. Naming a folder spreads the output over the files in it, and asking about the schema or naming a table lists tables with their columns |
| `real-graph source <file::symbol>...` | The body of each symbol with line numbers (at most 300 lines each) |
| `real-graph outline <file\|folder\|repo:name>...` | File: each symbol's signature, line range, tables, callers and callees. Folder or repository: the exported signatures of each file, falling back to names when the folder is large |
| `real-graph search <text>` | Finds files, symbols, endpoints, tables and columns by part of a name or path, and notes whose text contains every word of the query |
| `real-graph note <text> --on <target> --kind <kind>` | Attaches a note. `--on` can repeat. Kinds: `rule`, `pitfall`, `review`, `summary` |
| `real-graph forget <id>` | Deletes a note |
| `real-graph status` | Repository state, symbol count, everything that could not be resolved, notes whose target is gone |
| `real-graph serve` | Runs as a stdio MCP server |
| `real-graph hook <session-start\|prompt\|pre-read>` | Called by the plugin hooks. Reads the hook payload on stdin |

The app is chosen from the folder you run the command in. Pass `--app <name>` to query another one. The graph lives in `~/.real-graph/`; set `REAL_GRAPH_HOME` to move it.

## MCP tools

| Tool | When the agent calls it |
|---|---|
| `outline` | Before opening a file. Read only the line range it needs afterwards |
| `explore` | First. How something works, a flow, or before an edit. Give a question or a bag of names and get the relevant source in one call |
| `source` | To read one function or class instead of the file. Takes several targets at once |
| `impact` | To find who uses something, and before changing a function, endpoint, request or response model, schema or SQL. `full: true` is only for the full list of indirectly reached files and name-only matches; direct callers are already complete without it |
| `search` | When the exact target name is not known. The result's target goes straight into `impact` |
| `note` | After reading code: what a file or function does (`summary`), and rules, pitfalls and review comments that are not in the code |
| `forget` | When a note is wrong or stale |

The bundled skill (`skills/real-graph/SKILL.md`) tells the agent when to call each one and which parts of a result to verify by hand.

## Hooks

Installing the tools is not enough: in our measurements an agent that only had the MCP tools never called them. The Claude Code plugin therefore ships three hooks (`hooks/hooks.json`). They do nothing outside a registered app or when `real-graph` is not on `PATH`.

| Hook | What it does |
|---|---|
| `SessionStart` | Tells the agent that the folder is indexed, which tool answers which question, and to leave a note after reading code |
| `UserPromptSubmit` | When the request names an indexed file, the answer is looked up before the agent starts: the callers of a symbol of that file if the request names one, otherwise the outline of a large file. Notes left by earlier work are added when at least two words of the request appear in them (up to five notes), even if the request names no file. When the request names a symbol but no file, the source of that symbol and of what it calls is added. At most two files and 12,000 characters per request (4,000 when the request asks for an edit, since injected text is re-read on every later turn). When the injection is cut, it says the list is partial and tells the agent to check the rest with `impact` or `explore`. This removes the turns spent finding and calling the tools |
| `PreToolUse` on `Read` | When the agent reads 200 lines or more of an indexed file, the first attempt returns the file's outline (with its notes) instead. A ranged read, a small file, or the same read repeated in the same session goes through |

## Targets

| Target | Example |
|---|---|
| File | `be/services/auth_service.py` |
| Symbol (function, method, class, component) | `be/services/auth_service.py::AuthService.get_me` |
| Symbol inside an inline Rust module | `src/lib.rs::tests.it_works` |
| Endpoint | `"GET /api/v2/auth/me"` |
| Tauri command | `"TAURI settings_get"` |
| Table, column | `user`, `user.nickname` |
| Repository, app | `repo:be`, `app` |

A symbol target gives a narrower answer than its file.

## Reading the output

| Label | Meaning |
|---|---|
| `직접 의존 N곳 (고치면 함께 확인)` | Places that use the target directly. `:15 name \| code` is the line, the symbol there, and the code on that line |
| `간접 의존 N곳` | Places that reach the target through others, as counts per repository and file |
| `텍스트 확인` | The target's name searched as plain text. Lines already in the list are counted; the rest (definition, imports, comments, a second call in the same caller) are shown, so there is no need to grep again |
| `이 대상이 쓰는 것` | What the target itself uses |
| `기록` | Notes attached to the target, or to the file and its symbols |
| `기록 뒤 파일이 바뀜` | The file changed after the note was written. Check the note and `forget` it if it is wrong |
| `uses` / `used by N곳` | Confirmed links out of and into a symbol. Left out when a file's outline passes 80 lines; ask `impact` for one symbol instead |
| `reads` / `writes` | Tables and columns a symbol reads or writes |
| `수신자 미상 호출` | Method calls whose receiver type is unknown, kept by name |
| `(이름만 일치)` | Name-only match: a call to a method with this name on an unknown receiver. Read the line to confirm |
| `(심볼 미상)` | The file imports the target's module as a whole, so which symbol it uses is unknown |
| `(확신 낮음)`, `(컬럼 미상)` | SQL assembled at run time: the table is known, the columns are not |
| `⚠ 낡음` | The repository changed and could not be re-indexed (another process is writing) |
| `범위` | Which commit was indexed. `--full` and `status` add how many things were left unresolved |

## What is extracted

| Stack | Extracted |
|---|---|
| Python (`*.py`) | Functions, classes, methods and module-level upper-case constants, including those defined under `if`, `try` and `with`; signature, line range, first docstring line; uses, inheritance, overrides |
| FastAPI | Endpoints with `APIRouter` and `include_router` prefixes joined, and their handlers |
| TypeScript, JavaScript, React (`*.ts`, `*.tsx`, `*.js`, `*.jsx`, `*.mjs`, `*.cjs`) | Functions, classes, methods, interfaces, types, enums, exported constants, components, hooks; JSX and type annotations count as uses |
| Node.js CommonJS | `require('./a')` as a module, destructured, or `.name`; `module.exports = { … }`, `module.exports = X`, `exports.f = …`, `module.exports = require(…)` |
| axios, fetch | API calls with `baseURL`, paired with backend endpoints. An object of HTTP methods over a fetch wrapper in the same file (`const api = { get: (path) => request(path) }`) counts as a client |
| Tauri | `#[tauri::command]` functions in Rust paired with `invoke("name")` calls in the frontend, so a command reaches the screens that call it |
| Rust (`*.rs`) | Functions, structs, enums, traits, `impl` methods, type aliases, `const` and `static`; `use` and `mod` paths, sibling crates in the same repository, `impl Trait for` as inheritance, calls inside macro arguments |
| MySQL (`*.sql`, SQL strings in Python and Rust) | Tables and columns, and which symbol reads or writes them; helper calls such as `db.select("table", …)` |

Repositories in any other stack can still be registered and carry notes.

## How references are resolved

Confirmed links:

- a name defined in the same file, or imported (including aliases, re-exports, barrels and `export *`);
- `self.m()`, `this.m()`, `Self::m()`, including methods inherited from a base class or a trait's default method;
- `module.f()` on an imported module, `Type::f()` and `crate::a::f()` paths in Rust;
- a receiver whose type is written in the code: an annotated parameter or variable, `x = Repo()`, `let x = Repo::new()`, a struct or class field. Rust `&`, `Box`, `Arc` and `Rc` are unwrapped, except that `clone()` on them stays with the wrapper;
- a method of a typed receiver passed as a value (`register(svc.get_me)`).

Everything else is kept, never guessed: an unknown receiver becomes a name-only match, a whole-module import becomes a file-level link, and anything unparseable is counted in `status`.

## Limits

- **No type inference.** A local variable that shadows a module-level name can produce a wrong link. Receiver types are collected by name inside the enclosing function or class.
- **Common method names get long.** `repo.save()` with an unknown `repo` appears under every method named `save` as a name-only match.
- **Run-time SQL is known only to the table.** f-strings and concatenated SQL link with low confidence and no columns. Tables without a `CREATE TABLE` in a schema file are reported in `status`.
- **Rust.** No HTTP endpoints (axum, actix) or HTTP calls (reqwest); Tauri commands are the exception. `#[path]` modules and `macro_rules!` bodies are not read. Methods of an `impl` written in a different file from its type are not attached to the type. An inherent method and a trait method with the same name on one type share one symbol. Dependency renames in `Cargo.toml` are not followed.
- **Node.js.** No Express routes. Functions defined inline in `module.exports = { f() {…} }` are not symbols. `module.exports` inside a condition or function is ignored. A `require` bound to the same local name in two functions of one file is treated as one binding. `package.json` `main` is not read. `*.min.js` is skipped.
- **One repository belongs to one app.** Registering a folder that already belongs to another app is an error.
- **One writer at a time.** A query that arrives while another process is writing answers with a stale warning.
- No vector similarity between projects, and no automatic warning when a file is edited.

## Apps, repositories and checkouts

An app is one or more repositories that change together. `real-graph add <folder>` reads `repos.txt` in that folder (one repository folder per line, optionally followed by its remote URL; `#` starts a comment) or treats the folder as a single repository. `real-graph add --app <name> <path>...` groups repositories that are not under one folder.

Worktrees and second clones are indexed separately, because different branches hold different code. Notes are attached to the project identified by its remote URL, so a note written in one checkout shows up in the others.

## Development

```bash
cargo test
cargo fmt
cargo clippy --all-targets -- -D warnings
claude plugin validate .
```

Layout:

| Path | Contents |
|---|---|
| `src/extract/` | One extractor per language, plus the shared resolver (`resolve.rs`) and SQL analysis (`sql.rs`) |
| `src/index.rs`, `src/graph.rs`, `src/store.rs` | Indexing and the Relate store |
| `src/impact.rs`, `src/impact_brief.rs`, `src/outline.rs`, `src/source.rs`, `src/notes.rs` | Queries |
| `src/hook.rs`, `hooks/` | Claude Code hooks |
| `src/mcp.rs` | MCP server |
| `.claude-plugin/`, `.codex-plugin/`, `.agents/plugins/`, `.mcp.json`, `skills/` | Plugin and marketplace manifests |
| `docs/superpowers/specs/` | Design documents (Korean) |
| `docs/acceptance/` | Measured results on real repositories (Korean) |

Symbol extraction rules follow [codegraph](https://github.com/colbymchenry/codegraph) (MIT); see `NOTICE`. No code was copied.

## License

[MIT](LICENSE)
