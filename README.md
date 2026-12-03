# real-graph

![Rust](https://img.shields.io/badge/Rust-1.99-orange.svg)

[![Buy Me A Coffee](https://img.shields.io/badge/Buy%20Me%20A%20Coffee-FFDD00?style=for-the-badge&logo=buy-me-a-coffee&logoColor=black)](https://buymeacoffee.com/teinam)

English | [한국어](README.ko.md)

A code graph for AI coding agents. real-graph indexes your repositories into an embedded graph database and answers two questions without the agent re-reading the code:

1. **What is in this file?** `outline` returns every symbol with its signature, line range, the tables it reads and writes, and who calls it.
2. **What else must I check if I change this?** `impact` returns the callers of a function, the frontend calls behind an endpoint, the code that reads a column, across repositories.

It is a CLI, an MCP server, and a plugin for both Claude Code and Codex. The graph is stored in [Relate](https://github.com/relatedb/relate), an embedded graph database, so there is no server to run.

> CLI and tool output is written in Korean. The labels are explained in [Reading the output](#reading-the-output).

## Contents

- [How it works](#how-it-works)
- [Install](#install)
- [Quick start](#quick-start)
- [Commands](#commands)
- [MCP tools](#mcp-tools)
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
 *.jsx *.mjs *.cjs *.rs        calls, SQL          Endpoint, ApiCall,  search, note
 *.sql                                             Table, Column
```

- **Parse.** Each file is parsed with tree-sitter. Nothing is compiled or executed, and no language server is needed. Indexing this repository (58 files, about 800 symbols) takes about one second.
- **Resolve.** A reference becomes a confirmed link only when it resolves for certain: same file, an import, `self`/`this`, or a receiver whose type is written in the code. A method call on a receiver of unknown type is kept by name and reported as a name-only match, so nothing is silently dropped.
- **Connect across repositories.** A frontend `axios`/`fetch` call is paired with the backend endpoint that has the same method and path. SQL strings are tied to the tables and columns in your schema files.
- **Stay fresh.** Queries check whether files changed since the last index and re-index first.
- **Remember.** Notes (rules, pitfalls, review comments) attach to a file, symbol, endpoint, table or column and come back with every later `impact` on that target.

## Install

real-graph needs Rust 1.99 or newer. Install the binary first: the plugin's MCP server runs `real-graph serve`, so `real-graph` must be on your `PATH`.

```bash
cargo install --git https://github.com/TeiNam/code-agent-real-graph   # from GitHub
cargo install --path .                                            # from a clone
real-graph --version
```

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

Both plugins add the `real-graph` skill (when to call which tool) and five MCP tools. If the tools do not appear, check that `real-graph --version` works in the same shell.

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
real-graph search receiver_key   # find a target by part of its name
```

`outline` on a file:

```
real-graph/src/notes.rs
  pub const SEARCH_LIMIT: usize = 50                    :17  검색 결과 최대 개수.
      used by 1곳: src/notes.rs::search
  pub enum NoteKind                                     :21-26
      used by 12곳: src/notes.rs::NoteKind.as_str, src/notes.rs::NoteKind.from_str, src/notes.rs::add_note, …
    pub fn as_str(self) -> &'static str                 :29-36
        uses    src/notes.rs::NoteKind
        used by 1곳: src/notes.rs::add_note
  fn strings(values: &[String]) -> Value                :72-74
      uses    src/store.rs::list, src/store.rs::s
      수신자 미상 호출  collect, map, iter
      used by 2곳: src/notes.rs::akeys_of, src/notes.rs::notes_for
```

`impact` on a function:

```
대상: real-graph/src/extract/tree.rs::line

따라 확인할 곳 (이 대상에 의존)
  real-graph
    src/extract/python.rs::routes:513  [function]  USES → src/extract/tree.rs::line
    src/extract/rust_symbols.rs::Builder.add:133  [method]  USES → src/extract/tree.rs::line
    src/extract/python.rs::visit:126  [function]  USES → src/extract/python.rs::routes
    …
```

## Commands

| Command | What it does |
|---|---|
| `real-graph add <path>` | Registers a git repository, or a folder with `repos.txt`, as an app and indexes it |
| `real-graph add --app <name> <path>...` | Groups repositories that live in different folders into one app |
| `real-graph index` | Re-indexes the app. Queries do this on their own when files changed |
| `real-graph impact <target>` | Shows what depends on the target and what the target depends on |
| `real-graph outline <file\|folder\|repo:name>` | File: each symbol's signature, line range, tables, callers and callees. Folder or repository: top-level symbol names per file |
| `real-graph search <text>` | Finds files, symbols, endpoints, tables and columns by part of a name or path |
| `real-graph note <text> --on <target> --kind <kind>` | Attaches a note. `--on` can repeat. Kinds: `rule`, `pitfall`, `review`, `summary` |
| `real-graph forget <id>` | Deletes a note |
| `real-graph status` | Repository state, symbol count, everything that could not be resolved, notes whose target is gone |
| `real-graph serve` | Runs as a stdio MCP server |

The app is chosen from the folder you run the command in. Pass `--app <name>` to query another one. The graph lives in `~/.real-graph/`; set `REAL_GRAPH_HOME` to move it.

## MCP tools

| Tool | When the agent calls it |
|---|---|
| `outline` | Before opening a file. Read only the line range it needs afterwards |
| `impact` | Before changing a function, endpoint, request or response model, schema or SQL |
| `search` | When the exact target name is not known. The result's target goes straight into `impact` |
| `note` | After learning a rule or pitfall that is not in the code |
| `forget` | When a note is wrong or stale |

The bundled skill (`skills/real-graph/SKILL.md`) tells the agent when to call each one and which parts of a result to verify by hand.

## Targets

| Target | Example |
|---|---|
| File | `be/services/auth_service.py` |
| Symbol (function, method, class, component) | `be/services/auth_service.py::AuthService.get_me` |
| Symbol inside an inline Rust module | `src/lib.rs::tests.it_works` |
| Endpoint | `"GET /api/v2/auth/me"` |
| Table, column | `user`, `user.nickname` |
| Repository, app | `repo:be`, `app` |

A symbol target gives a narrower answer than its file.

## Reading the output

| Label | Meaning |
|---|---|
| `따라 확인할 곳 (이 대상에 의존)` | Places that depend on the target. Check these when you change it |
| `이 대상이 의존하는 곳` | What the target itself depends on |
| `uses` / `used by N곳` | Confirmed links out of and into a symbol |
| `reads` / `writes` | Tables and columns a symbol reads or writes |
| `수신자 미상 호출` | Method calls whose receiver type is unknown, kept by name |
| `(이름만 일치)` | Name-only match: a call to a method with this name on an unknown receiver. Read the line to confirm |
| `(심볼 미상)` | The file imports the target's module as a whole, so which symbol it uses is unknown |
| `(확신 낮음)`, `(컬럼 미상)` | SQL assembled at run time: the table is known, the columns are not |
| `⚠ 낡음` | The repository changed and could not be re-indexed (another process is writing) |
| `범위` | Which commit was indexed and how many things were left unresolved. If a count is not zero, that many links may be missing |

## What is extracted

| Stack | Extracted |
|---|---|
| Python (`*.py`) | Functions, classes, methods and module-level upper-case constants, including those defined under `if`, `try` and `with`; signature, line range, first docstring line; uses, inheritance, overrides |
| FastAPI | Endpoints with `APIRouter` and `include_router` prefixes joined, and their handlers |
| TypeScript, JavaScript, React (`*.ts`, `*.tsx`, `*.js`, `*.jsx`, `*.mjs`, `*.cjs`) | Functions, classes, methods, interfaces, types, enums, exported constants, components, hooks; JSX and type annotations count as uses |
| Node.js CommonJS | `require('./a')` as a module, destructured, or `.name`; `module.exports = { … }`, `module.exports = X`, `exports.f = …`, `module.exports = require(…)` |
| axios, fetch | API calls with `baseURL`, paired with backend endpoints |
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
- **Rust.** No endpoints (axum, actix) or HTTP calls (reqwest). `#[path]` modules and `macro_rules!` bodies are not read. Methods of an `impl` written in a different file from its type are not attached to the type. An inherent method and a trait method with the same name on one type share one symbol. Dependency renames in `Cargo.toml` are not followed.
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
| `src/impact.rs`, `src/outline.rs`, `src/notes.rs` | Queries |
| `src/mcp.rs` | MCP server |
| `.claude-plugin/`, `.codex-plugin/`, `.agents/plugins/`, `.mcp.json`, `skills/` | Plugin and marketplace manifests |
| `docs/superpowers/specs/` | Design documents (Korean) |
| `docs/acceptance/` | Measured results on real repositories (Korean) |

Symbol extraction rules follow [codegraph](https://github.com/colbymchenry/codegraph) (MIT); see `NOTICE`. No code was copied.
