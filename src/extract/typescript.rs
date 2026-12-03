//! TypeScript·JavaScript 추출기: axios·fetch 호출과 import.

use super::resolve::{resolve, Binding, FileScope};
use super::tree::{children, line, load, named_children, text};
use super::typescript_calls::{api_calls, Argument, Callee, RawCall};
use super::typescript_commonjs as commonjs;
use super::typescript_symbols::{scope, Declared};
use super::typescript_wrappers as wrappers;
use crate::model::{Problem, ProblemKind, RepoFacts, TAURI_METHOD};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use tree_sitter::Node;

// shortcut: 이름이 `invoke` 인 함수 호출을 Tauri 로 본다(import 는 확인하지 않는다), 다른 `invoke` 가 섞여 보이면 import 를 본다
const TAURI_INVOKE: &str = "invoke";
pub(super) const HTTP_METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];
const MODULE_SUFFIXES: [&str; 11] = [
    "",
    ".ts",
    ".tsx",
    ".js",
    ".jsx",
    ".mjs",
    ".cjs",
    "/index.ts",
    "/index.tsx",
    "/index.js",
    "/index.jsx",
];
/// 이 추출기가 읽는 확장자.
const SCRIPT_EXTENSIONS: [&str; 6] = [".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs"];
/// 사람이 쓴 소스가 아닌 묶음 파일.
const MINIFIED_SUFFIX: &str = ".min.js";
/// 풀리지 않으면 외부 패키지가 아니라 "놓친 import" 로 보고할 접두.
const ALIAS_PREFIXES: [&str; 5] = ["./", "../", "@/", "~/", "src/"];
/// ESM 식으로 적은 확장자. 그 파일이 없으면 실제 파일은 `.ts`·`.tsx` 다.
const EMITTED_EXTENSIONS: [&str; 2] = [".js", ".jsx"];
/// 코드가 아닌 import. 풀리지 않아도 놓친 것이 아니다.
const ASSET_EXTENSIONS: [&str; 16] = [
    "css", "scss", "sass", "less", "svg", "png", "jpg", "jpeg", "gif", "webp", "ico", "json", "md",
    "woff", "woff2", "txt",
];
/// 이름 없는 `export default axios.create(…)` 를 가리키는 이름.
const ANONYMOUS_DEFAULT: &str = "default";

/// import 한 이름이 원래 파일에서 무엇이었나.
#[derive(Debug, Clone)]
pub(super) enum Imported {
    Default,
    Named(String),
}

/// 파일 하나에서 읽은 것.
#[derive(Debug, Default)]
pub(super) struct TsFile {
    pub path: String,
    pub imports: Vec<String>,
    /// 지역 이름 → (파일, 원래 이름)
    pub bindings: HashMap<String, (String, Imported)>,
    /// `const X = axios.create({ baseURL })` 의 (X, baseURL). baseURL 이 리터럴이 아니면 `None`.
    pub clients: Vec<(String, Option<String>)>,
    pub default_export: Option<String>,
    /// 기본 내보내기가 `module.exports = X` 로 정해졌다(`require` 가 X 를 돌려준다).
    pub is_commonjs_default: bool,
    /// `const v = C.getUri()` 의 v → C
    pub uri_vars: HashMap<String, String>,
    pub calls: Vec<RawCall>,
    pub problems: Vec<Problem>,
    /// `import * as ns` / `export * as ns from` 의 ns → 파일
    pub namespaces: HashMap<String, String>,
    /// `const x = require('./a')` 의 x → 파일
    pub requires: HashMap<String, String>,
    /// `export * from './x'` 로 통째로 재내보내는 파일.
    pub star_sources: Vec<String>,
    pub dynamic_imports: Vec<String>,
    /// 심볼·상속·아직 안 풀린 참조.
    pub scope: FileScope,
}

pub(super) struct Context<'a> {
    pub source: &'a str,
    files: &'a BTreeSet<&'a str>,
    /// 심볼을 시작하는 노드의 id → 심볼 이름.
    owners: &'a HashMap<usize, String>,
}

/// 파일의 import 를 해석기가 아는 모양으로 옮긴다. `defaults` 는 `module.exports = X` 로 내보내는 파일들.
fn file_scope(file: &TsFile, defaults: &BTreeSet<&str>) -> FileScope {
    // `require` 로 받은 것은 저쪽이 `module.exports = X` 면 X, 아니면(ESM 포함) 모듈 전체다.
    let required = file.requires.iter().map(|(local, source)| {
        let file = source.clone();
        let binding = match defaults.contains(source.as_str()) {
            true => Binding::Default { file },
            false => Binding::Module { file },
        };
        (local.clone(), binding)
    });
    let imported = file.bindings.iter().map(|(local, (source, imported))| {
        let file = source.clone();
        let binding = match imported {
            Imported::Default => Binding::Default { file },
            Imported::Named(name) => Binding::Symbol {
                file,
                name: name.clone(),
            },
        };
        (local.clone(), binding)
    });
    let namespaces = file
        .namespaces
        .iter()
        .map(|(local, file)| (local.clone(), Binding::Module { file: file.clone() }));
    FileScope {
        path: file.path.clone(),
        bindings: imported.chain(namespaces).chain(required).collect(),
        star_sources: file.star_sources.clone(),
        default_export: file.default_export.clone(),
        dynamic_imports: file.dynamic_imports.clone(),
        ..file.scope.clone()
    }
}

pub fn extract(root: &Path, files: &[String]) -> RepoFacts {
    let ts_files: Vec<&String> = files
        .iter()
        .filter(|f| {
            SCRIPT_EXTENSIONS
                .iter()
                .any(|extension| f.ends_with(extension))
        })
        .filter(|f| !f.ends_with(MINIFIED_SUFFIX))
        .collect();
    let file_set: BTreeSet<&str> = ts_files.iter().map(|f| f.as_str()).collect();
    let parsed: Vec<TsFile> = ts_files
        .iter()
        .map(|file| parse_file(root, file, &file_set))
        .collect();
    let (calls, call_problems) = api_calls(&parsed);
    let defaults: BTreeSet<&str> = parsed
        .iter()
        .filter(|f| f.is_commonjs_default)
        .map(|f| f.path.as_str())
        .collect();
    let resolved = resolve(parsed.iter().map(|f| file_scope(f, &defaults)).collect());
    RepoFacts {
        symbols: resolved.symbols,
        links: resolved.links,
        opaque_imports: resolved.opaque_imports,
        star_reexports: resolved.star_reexports,
        files: parsed.iter().map(|f| f.path.clone()).collect(),
        imports: parsed
            .iter()
            .flat_map(|f| f.imports.iter().map(|to| (f.path.clone(), to.clone())))
            .collect(),
        api_calls: calls,
        problems: parsed
            .iter()
            .flat_map(|f| f.problems.clone())
            .chain(call_problems)
            .collect(),
        ..RepoFacts::default()
    }
}

fn parse_file(root: &Path, file: &str, files: &BTreeSet<&str>) -> TsFile {
    // JavaScript 는 TSX 문법으로 읽는다(JSX 를 `.js` 에 쓰는 코드가 많다).
    let language = if file.ends_with(".ts") {
        tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()
    } else {
        tree_sitter_typescript::LANGUAGE_TSX.into()
    };
    let empty = TsFile {
        path: file.to_string(),
        ..TsFile::default()
    };
    match load(root, file, &language) {
        Ok((source, tree, problem)) => {
            let Declared { scope, owners } = scope(tree.root_node(), &source, file);
            let context = Context {
                source: &source,
                files,
                owners: &owners,
            };
            let mut out = TsFile {
                problems: problem.into_iter().collect(),
                ..empty
            };
            visit(tree.root_node(), &context, "", &mut out);
            let wrapped = wrappers::find(tree.root_node(), &source);
            let is_wrapper_fetch = |call: &RawCall| {
                let Argument::Literal(url) = &call.argument else {
                    return false;
                };
                let own = (call.function.clone(), url.clone());
                matches!(call.callee, Callee::Fetch) && wrapped.wrappers.contains(&own)
            };
            TsFile {
                scope,
                calls: out
                    .calls
                    .iter()
                    .filter(|c| !is_wrapper_fetch(c))
                    .cloned()
                    .collect(),
                clients: [out.clients.clone(), wrapped.clients].concat(),
                ..out
            }
        }
        Err(problem) => TsFile {
            problems: vec![problem],
            ..empty
        },
    }
}

fn visit(node: Node, context: &Context, function: &str, out: &mut TsFile) {
    match node.kind() {
        "import_statement" => return import_statement(node, context, out),
        "export_statement" => export_statement(node, context, out),
        "variable_declarator" => declarator(node, context, out),
        // 조건문·함수 안의 `module.exports = …` 는 항상 실행되는 내보내기가 아니다.
        "expression_statement" if node.parent().is_some_and(|p| p.kind() == "program") => {
            commonjs::exports(node, context, out)
        }
        "call_expression" => call(node, context, function, out),
        _ => {}
    }
    // `function` 은 감싸는 심볼 이름이다(모듈 수준이면 빈 문자열).
    let inner = context
        .owners
        .get(&node.id())
        .map(String::as_str)
        .unwrap_or(function);
    for child in children(node) {
        visit(child, context, inner, out);
    }
}

// ---- 리터럴 ----

/// 문자열·템플릿 리터럴의 내용(따옴표 제외). 템플릿의 `${…}` 는 그대로 둔다.
pub(super) fn literal(node: Node, source: &str) -> Option<String> {
    let raw = text(node, source);
    match node.kind() {
        // 닫히지 않은 문자열은 끝이 글자 경계가 아닐 수 있다.
        "string" | "template_string" if raw.len() >= 2 => {
            raw.get(1..raw.len() - 1).map(str::to_string)
        }
        _ => None,
    }
}

fn object_value<'t>(object: Node<'t>, key: &str, source: &str) -> Option<Node<'t>> {
    named_children(object)
        .into_iter()
        .filter(|pair| pair.kind() == "pair")
        .find(|pair| {
            pair.child_by_field_name("key")
                .is_some_and(|k| text(k, source).trim_matches(['\'', '"']) == key)
        })
        .and_then(|pair| pair.child_by_field_name("value"))
}

pub(super) fn call_arguments<'t>(call: Node<'t>) -> Vec<Node<'t>> {
    call.child_by_field_name("arguments")
        .map(named_children)
        .unwrap_or_default()
        .into_iter()
        .filter(|argument| argument.kind() != "comment")
        .collect()
}

/// 호출 대상. 문법이 `await c.get<T>(…)` 를 `(await c.get)<T>(…)` 로 묶으므로 `await` 는 벗긴다.
fn callee_of(call: Node) -> Option<Node> {
    let function = call.child_by_field_name("function")?;
    if function.kind() == "await_expression" {
        return function.named_child(0);
    }
    Some(function)
}

/// `X.method(...)` 이면 (X, method). X 는 `this.http` 같은 식일 수도 있다.
fn member_call<'a>(call: Node, source: &'a str) -> Option<(&'a str, &'a str)> {
    let function = callee_of(call)?;
    if function.kind() != "member_expression" {
        return None;
    }
    let object = function.child_by_field_name("object")?;
    let property = function.child_by_field_name("property")?;
    Some((text(object, source), text(property, source)))
}

/// `axios.create({ baseURL })` 호출이면 그 baseURL. 리터럴이 아니면 안쪽이 `None`.
fn created_client(call: Node, source: &str) -> Option<Option<String>> {
    if call.kind() != "call_expression" || member_call(call, source) != Some(("axios", "create")) {
        return None;
    }
    let base = call_arguments(call)
        .first()
        .filter(|options| options.kind() == "object")
        .and_then(|options| object_value(*options, "baseURL", source));
    Some(match base {
        Some(base) => literal(base, source),
        None => Some(String::new()),
    })
}

// ---- import ----

fn add_import(out: &mut TsFile, file: &str) {
    if file != out.path && !out.imports.iter().any(|existing| existing == file) {
        out.imports.push(file.to_string());
    }
}

/// 지정자가 가리킬 수 있는 레포 기준 경로들(확장자 붙이기 전).
fn specifier_bases(current: &str, specifier: &str) -> Vec<String> {
    if specifier.starts_with("./") || specifier.starts_with("../") {
        let mut parts: Vec<&str> = current.split('/').collect();
        parts.pop();
        for segment in specifier.split('/') {
            match segment {
                "." | "" => {}
                ".." if parts.pop().is_none() => return Vec::new(),
                ".." => {}
                other => parts.push(other),
            }
        }
        return vec![parts.join("/")];
    }
    if let Some(rest) = specifier
        .strip_prefix("@/")
        .or(specifier.strip_prefix("~/"))
    {
        // 흔한 관례: `@/` 와 `~/` 는 `src/` 를 가리킨다.
        return vec![format!("src/{rest}")];
    }
    // tsconfig 의 `baseUrl`(`.` 또는 `src`)과 `@components/…` 식 `paths` 관례.
    let bare = specifier.strip_prefix('@').unwrap_or(specifier);
    vec![
        specifier.to_string(),
        format!("src/{specifier}"),
        bare.to_string(),
        format!("src/{bare}"),
    ]
}

/// 지정자를 레포 안 파일로 푼다.
fn resolve_specifier(files: &BTreeSet<&str>, current: &str, specifier: &str) -> Option<String> {
    specifier_bases(current, specifier)
        .iter()
        .flat_map(|base| {
            let stripped = EMITTED_EXTENSIONS
                .iter()
                .find_map(|extension| base.strip_suffix(extension));
            [Some(base.as_str()), stripped].into_iter().flatten()
        })
        .flat_map(|base| {
            MODULE_SUFFIXES
                .iter()
                .map(move |suffix| format!("{base}{suffix}"))
        })
        .find(|candidate| files.contains(candidate.as_str()))
}

/// 풀리지 않은 지정자가 외부 패키지가 아니라 레포 안을 가리키는 것으로 보이는가.
fn looks_local(files: &BTreeSet<&str>, specifier: &str) -> bool {
    let path = specifier.split('?').next().unwrap_or(specifier);
    let extension = path
        .rsplit('/')
        .next()
        .and_then(|name| name.rsplit_once('.'));
    if extension.is_some_and(|(_, ext)| ASSET_EXTENSIONS.contains(&ext)) {
        return false;
    }
    if ALIAS_PREFIXES.iter().any(|prefix| path.starts_with(prefix)) {
        return true;
    }
    let first = path.trim_start_matches('@').split('/').next().unwrap_or("");
    let (at_root, under_src) = (format!("{first}/"), format!("src/{first}/"));
    files
        .iter()
        .any(|file| file.starts_with(&at_root) || file.starts_with(&under_src))
}

/// import 를 기록하고 푼 파일을 돌려준다. 레포 안을 가리키는데 못 풀면 `Problem` 을 남긴다.
pub(super) fn record_import(
    node: Node,
    specifier: &str,
    context: &Context,
    out: &mut TsFile,
) -> Option<String> {
    let resolved = resolve_specifier(context.files, &out.path, specifier);
    match &resolved {
        Some(file) => add_import(out, file),
        None if looks_local(context.files, specifier) => {
            out.problems.push(Problem {
                kind: ProblemKind::UnresolvedImport,
                file: out.path.clone(),
                line: line(node),
                what: format!("import 를 풀지 못함: {specifier}"),
            });
        }
        None => {}
    }
    resolved
}

fn import_statement(node: Node, context: &Context, out: &mut TsFile) {
    let Some(specifier) = node
        .child_by_field_name("source")
        .and_then(|s| literal(s, context.source))
    else {
        return;
    };
    let Some(file) = record_import(node, &specifier, context, out) else {
        return;
    };
    let Some(clause) = children(node)
        .into_iter()
        .find(|c| c.kind() == "import_clause")
    else {
        return;
    };
    for item in named_children(clause) {
        match item.kind() {
            "identifier" => {
                let local = text(item, context.source).to_string();
                out.bindings
                    .insert(local, (file.clone(), Imported::Default));
            }
            "named_imports" => named_imports(item, &file, context, out),
            "namespace_import" => namespace(item, &file, context, out),
            _ => {}
        }
    }
}

/// `* as ns`
fn namespace(node: Node, file: &str, context: &Context, out: &mut TsFile) {
    if let Some(name) = named_children(node).first() {
        let local = text(*name, context.source).to_string();
        out.namespaces.insert(local, file.to_string());
    }
}

fn named_imports(node: Node, file: &str, context: &Context, out: &mut TsFile) {
    for specifier in named_children(node) {
        let Some(name) = specifier.child_by_field_name("name") else {
            continue;
        };
        let original = text(name, context.source).to_string();
        let local = specifier
            .child_by_field_name("alias")
            .map(|alias| text(alias, context.source).to_string())
            .unwrap_or_else(|| original.clone());
        let imported = if original == "default" {
            Imported::Default
        } else {
            Imported::Named(original)
        };
        out.bindings.insert(local, (file.to_string(), imported));
    }
}

/// `export … from './x'`(배럴 파일)과 `export default X`.
fn export_statement(node: Node, context: &Context, out: &mut TsFile) {
    if let Some(specifier) = node
        .child_by_field_name("source")
        .and_then(|s| literal(s, context.source))
    {
        // `export { default as api } from './client'`: 이 파일의 `api` 는 저쪽의 것이다.
        if let Some(file) = record_import(node, &specifier, context, out) {
            let parts = children(node);
            for part in &parts {
                match part.kind() {
                    "export_clause" => named_imports(*part, &file, context, out),
                    "namespace_export" => namespace(*part, &file, context, out),
                    _ => {}
                }
            }
            let is_star = parts.iter().any(|c| c.kind() == "*")
                && !parts.iter().any(|c| c.kind() == "namespace_export");
            if is_star && file != out.path {
                out.star_sources.push(file);
            }
        }
    }
    let is_default = children(node).iter().any(|c| c.kind() == "default");
    // `export default function Name` / `export default class Name`
    let declared = node
        .child_by_field_name("declaration")
        .filter(|_| is_default)
        .and_then(|declaration| declaration.child_by_field_name("name"));
    if let Some(name) = declared {
        out.default_export = Some(text(name, context.source).to_string());
        return;
    }
    let Some(value) = node.child_by_field_name("value").filter(|_| is_default) else {
        return;
    };
    if value.kind() == "identifier" {
        out.default_export = Some(text(value, context.source).to_string());
    } else if let Some(base) = created_client(value, context.source) {
        out.clients.push((ANONYMOUS_DEFAULT.to_string(), base));
        out.default_export = Some(ANONYMOUS_DEFAULT.to_string());
    }
}

// ---- 선언과 호출 ----

/// `const X = axios.create({ baseURL })` 와 `const v = C.getUri()`.
fn declarator(node: Node, context: &Context, out: &mut TsFile) {
    let (Some(name), Some(value)) = (
        node.child_by_field_name("name"),
        node.child_by_field_name("value"),
    ) else {
        return;
    };
    if name.kind() != "identifier" || value.kind() != "call_expression" {
        return;
    }
    let local = text(name, context.source).to_string();
    if let Some(base) = created_client(value, context.source) {
        out.clients.push((local, base));
    } else if let Some((client, "getUri")) = member_call(value, context.source) {
        out.uri_vars.insert(local, client.to_string());
    }
}

fn call(node: Node, context: &Context, function: &str, out: &mut TsFile) {
    let Some(callee) = callee_of(node) else {
        return;
    };
    let arguments = call_arguments(node);
    let first = arguments.first().copied();
    let raw = |callee: Callee, method: String| RawCall {
        callee,
        method,
        argument: first
            .and_then(|argument| literal(argument, context.source))
            .map(Argument::Literal)
            .unwrap_or(Argument::Other),
        function: function.to_string(),
        line: line(node),
    };
    if text(callee, context.source) == "require" {
        if let Some(specifier) = first.and_then(|a| literal(a, context.source)) {
            commonjs::require(node, &specifier, context, out);
        }
    } else if callee.kind() == "import" {
        // 동적 import: `lazy(() => import('./pages/X'))`
        if let Some(specifier) = first.and_then(|a| literal(a, context.source)) {
            let imported = record_import(node, &specifier, context, out);
            out.dynamic_imports
                .extend(imported.filter(|file| *file != out.path));
        }
    } else if text(callee, context.source) == "fetch" {
        let method = arguments
            .get(1)
            .filter(|options| options.kind() == "object")
            .and_then(|options| object_value(*options, "method", context.source))
            .and_then(|value| literal(value, context.source))
            .map(|method| method.to_ascii_uppercase())
            .unwrap_or_else(|| "GET".to_string());
        out.calls.push(raw(Callee::Fetch, method));
    } else if text(callee, context.source) == TAURI_INVOKE {
        out.calls
            .push(raw(Callee::Invoke, TAURI_METHOD.to_string()));
    } else if let Some((object, method)) = member_call(node, context.source) {
        if HTTP_METHODS.contains(&method) {
            let callee = Callee::Client(object.to_string());
            out.calls.push(raw(callee, method.to_ascii_uppercase()));
        }
    }
}
