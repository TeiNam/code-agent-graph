//! TypeScript 추출기: axios·fetch 호출과 import.

use super::tree::{children, line, load, named_children, text};
use super::typescript_calls::{api_calls, Argument, Callee, RawCall};
use crate::model::{Problem, ProblemKind, RepoFacts};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use tree_sitter::Node;

const HTTP_METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];
const MODULE_SUFFIXES: [&str; 5] = ["", ".ts", ".tsx", "/index.ts", "/index.tsx"];
/// 풀리지 않으면 외부 패키지가 아니라 "놓친 import" 로 보고할 접두.
const ALIAS_PREFIXES: [&str; 3] = ["@/", "~/", "src/"];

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
    /// `const X = axios.create({ baseURL })` 의 (X, 접두)
    pub clients: Vec<(String, String)>,
    pub default_export: Option<String>,
    /// `const v = C.getUri()` 의 v → C
    pub uri_vars: HashMap<String, String>,
    pub calls: Vec<RawCall>,
    pub problems: Vec<Problem>,
}

struct Context<'a> {
    source: &'a str,
    files: &'a BTreeSet<&'a str>,
}

pub fn extract(root: &Path, files: &[String]) -> RepoFacts {
    let ts_files: Vec<&String> = files
        .iter()
        .filter(|f| f.ends_with(".ts") || f.ends_with(".tsx"))
        .collect();
    let file_set: BTreeSet<&str> = ts_files.iter().map(|f| f.as_str()).collect();
    let parsed: Vec<TsFile> = ts_files
        .iter()
        .map(|file| parse_file(root, file, &file_set))
        .collect();
    let (calls, call_problems) = api_calls(&parsed);
    RepoFacts {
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
    let language = if file.ends_with(".tsx") {
        tree_sitter_typescript::LANGUAGE_TSX.into()
    } else {
        tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()
    };
    let empty = TsFile {
        path: file.to_string(),
        ..TsFile::default()
    };
    match load(root, file, &language) {
        Ok((source, tree, problem)) => {
            let context = Context {
                source: &source,
                files,
            };
            let mut out = TsFile {
                problems: problem.into_iter().collect(),
                ..empty
            };
            visit(tree.root_node(), &context, "", &mut out);
            out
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
        "call_expression" => call(node, context, function, out),
        _ => {}
    }
    let inner = function_name(node, context.source).unwrap_or(function);
    for child in children(node) {
        visit(child, context, inner, out);
    }
}

/// 이 노드가 이름 있는 함수를 시작하면 그 이름.
fn function_name<'a>(node: Node, source: &'a str) -> Option<&'a str> {
    match node.kind() {
        "function_declaration" | "method_definition" => {
            node.child_by_field_name("name").map(|n| text(n, source))
        }
        "variable_declarator" => {
            let value = node.child_by_field_name("value")?;
            matches!(value.kind(), "arrow_function" | "function_expression")
                .then(|| node.child_by_field_name("name"))
                .flatten()
                .map(|n| text(n, source))
        }
        _ => None,
    }
}

// ---- 리터럴 ----

/// 문자열·템플릿 리터럴의 내용(따옴표 제외). 템플릿의 `${…}` 는 그대로 둔다.
pub(super) fn literal(node: Node, source: &str) -> Option<String> {
    let raw = text(node, source);
    match node.kind() {
        "string" | "template_string" if raw.len() >= 2 => Some(raw[1..raw.len() - 1].to_string()),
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

fn call_arguments<'t>(call: Node<'t>) -> Vec<Node<'t>> {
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

/// `X.method(...)` 이면 (X, method). X 가 단순 식별자일 때만.
fn member_call<'a>(call: Node, source: &'a str) -> Option<(&'a str, &'a str)> {
    let function = callee_of(call)?;
    if function.kind() != "member_expression" {
        return None;
    }
    let object = function.child_by_field_name("object")?;
    let property = function.child_by_field_name("property")?;
    (object.kind() == "identifier").then(|| (text(object, source), text(property, source)))
}

// ---- import ----

fn add_import(out: &mut TsFile, file: &str) {
    if file != out.path && !out.imports.iter().any(|existing| existing == file) {
        out.imports.push(file.to_string());
    }
}

/// 지정자를 레포 안 파일로 푼다.
fn resolve_specifier(files: &BTreeSet<&str>, current: &str, specifier: &str) -> Option<String> {
    let base = if specifier.starts_with("./") || specifier.starts_with("../") {
        let mut parts: Vec<&str> = current.split('/').collect();
        parts.pop();
        for segment in specifier.split('/') {
            match segment {
                "." | "" => {}
                ".." => {
                    parts.pop()?;
                }
                other => parts.push(other),
            }
        }
        parts.join("/")
    } else if let Some(rest) = specifier
        .strip_prefix("@/")
        .or(specifier.strip_prefix("~/"))
    {
        // 흔한 관례: `@/` 와 `~/` 는 `src/` 를 가리킨다.
        format!("src/{rest}")
    } else if specifier.starts_with("src/") {
        specifier.to_string()
    } else {
        return None;
    };
    MODULE_SUFFIXES
        .iter()
        .map(|suffix| format!("{base}{suffix}"))
        .find(|candidate| files.contains(candidate.as_str()))
}

/// import 를 기록하고 푼 파일을 돌려준다. 별칭인데 못 풀면 `Problem` 을 남긴다.
fn record_import(
    node: Node,
    specifier: &str,
    context: &Context,
    out: &mut TsFile,
) -> Option<String> {
    let resolved = resolve_specifier(context.files, &out.path, specifier);
    match &resolved {
        Some(file) => add_import(out, file),
        None if ALIAS_PREFIXES.iter().any(|p| specifier.starts_with(p)) => {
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
            _ => {}
        }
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
        record_import(node, &specifier, context, out);
    }
    let is_default = children(node).iter().any(|c| c.kind() == "default");
    if let Some(value) = node.child_by_field_name("value") {
        if is_default && value.kind() == "identifier" {
            out.default_export = Some(text(value, context.source).to_string());
        }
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
    match member_call(value, context.source) {
        Some(("axios", "create")) => {
            let base = call_arguments(value)
                .first()
                .filter(|options| options.kind() == "object")
                .and_then(|options| object_value(*options, "baseURL", context.source))
                .and_then(|base| literal(base, context.source))
                .unwrap_or_default();
            out.clients.push((local, base));
        }
        Some((client, "getUri")) => {
            out.uri_vars.insert(local, client.to_string());
        }
        _ => {}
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
    if callee.kind() == "import" {
        // 동적 import: `lazy(() => import('./pages/X'))`
        if let Some(specifier) = first.and_then(|a| literal(a, context.source)) {
            record_import(node, &specifier, context, out);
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
    } else if let Some((object, method)) = member_call(node, context.source) {
        if HTTP_METHODS.contains(&method) {
            let callee = Callee::Client(object.to_string());
            out.calls.push(raw(callee, method.to_ascii_uppercase()));
        }
    }
}
