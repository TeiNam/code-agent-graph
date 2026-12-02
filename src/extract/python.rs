//! Python 추출기: FastAPI 엔드포인트, import, SQL 문자열, DB 헬퍼 호출.

use super::python_routes::{endpoints, Include, Route};
use super::sql::{analyze_sql, is_sql};
use super::tree::{children, line, load, named_children, text};
use crate::model::{Confidence, KnownTables, Problem, ProblemKind, RepoFacts, TableUse};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use tree_sitter::Node;

const HTTP_METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];
const HELPER_METHODS: [&str; 4] = ["select", "insert", "update", "delete"];

/// import 로 묶인 이름이 가리키는 것.
#[derive(Debug, Clone)]
pub(super) enum Binding {
    Symbol { file: String, name: String },
    Module { file: String },
}

/// 파일 하나에서 읽은 것.
#[derive(Debug, Default)]
pub(super) struct PyFile {
    pub path: String,
    pub bindings: HashMap<String, Binding>,
    pub imports: Vec<String>,
    /// (변수 이름, 자기 접두)
    pub routers: Vec<(String, String)>,
    pub includes: Vec<Include>,
    pub routes: Vec<Route>,
    pub uses: Vec<TableUse>,
    pub problems: Vec<Problem>,
}

struct Context<'a> {
    source: &'a str,
    files: &'a BTreeSet<&'a str>,
    known: &'a KnownTables,
}

pub fn extract(root: &Path, files: &[String], known: &KnownTables) -> RepoFacts {
    let python_files: Vec<&String> = files.iter().filter(|f| f.ends_with(".py")).collect();
    let file_set: BTreeSet<&str> = python_files.iter().map(|f| f.as_str()).collect();
    let language = tree_sitter_python::LANGUAGE.into();
    let parsed: Vec<PyFile> = python_files
        .iter()
        .map(|file| match load(root, file, &language) {
            Ok((source, tree, problem)) => {
                let context = Context {
                    source: &source,
                    files: &file_set,
                    known,
                };
                let mut out = PyFile {
                    path: file.to_string(),
                    problems: problem.into_iter().collect(),
                    ..PyFile::default()
                };
                visit(tree.root_node(), &context, "", &mut out);
                out
            }
            Err(problem) => PyFile {
                path: file.to_string(),
                problems: vec![problem],
                ..PyFile::default()
            },
        })
        .collect();
    to_facts(parsed)
}

fn to_facts(parsed: Vec<PyFile>) -> RepoFacts {
    let (found, route_problems) = endpoints(&parsed);
    RepoFacts {
        files: parsed.iter().map(|f| f.path.clone()).collect(),
        imports: parsed
            .iter()
            .flat_map(|f| f.imports.iter().map(|to| (f.path.clone(), to.clone())))
            .collect(),
        endpoints: found,
        table_uses: parsed.iter().flat_map(|f| f.uses.clone()).collect(),
        problems: parsed
            .iter()
            .flat_map(|f| f.problems.clone())
            .chain(route_problems)
            .collect(),
        ..RepoFacts::default()
    }
}

fn visit(node: Node, context: &Context, function: &str, out: &mut PyFile) {
    match node.kind() {
        "import_statement" => return plain_import(node, context, out),
        "import_from_statement" => return from_import(node, context, out),
        "string" | "concatenated_string" => return sql_string(node, context, function, out),
        "assignment" => router_assignment(node, context, out),
        "call" => {
            include_call(node, context, out);
            helper_call(node, context, function, out);
        }
        "decorated_definition" => routes(node, context, out),
        _ => {}
    }
    let inner = if node.kind() == "function_definition" {
        node.child_by_field_name("name")
            .map(|name| text(name, context.source))
            .unwrap_or(function)
    } else {
        function
    };
    for child in children(node) {
        visit(child, context, inner, out);
    }
}

// ---- import ----

/// 점으로 나눈 모듈 경로에 해당하는 파일(`a/b.py` 또는 `a/b/__init__.py`).
fn module_file(files: &BTreeSet<&str>, parts: &[String]) -> Option<String> {
    let joined = parts.join("/");
    let candidates = if joined.is_empty() {
        vec!["__init__.py".to_string()]
    } else {
        vec![format!("{joined}.py"), format!("{joined}/__init__.py")]
    };
    candidates
        .into_iter()
        .find(|candidate| files.contains(candidate.as_str()))
}

fn dotted(node: Node, source: &str) -> Vec<String> {
    text(node, source).split('.').map(str::to_string).collect()
}

fn add_import(out: &mut PyFile, file: &str) {
    if file != out.path && !out.imports.iter().any(|existing| existing == file) {
        out.imports.push(file.to_string());
    }
}

/// `import a.b` / `import a.b as x`
fn plain_import(node: Node, context: &Context, out: &mut PyFile) {
    for item in named_children(node) {
        let (name_node, alias) = match item.kind() {
            "aliased_import" => (
                item.child_by_field_name("name"),
                item.child_by_field_name("alias"),
            ),
            _ => (Some(item), None),
        };
        let Some(name_node) = name_node else { continue };
        let parts = dotted(name_node, context.source);
        let Some(file) = module_file(context.files, &parts) else {
            continue;
        };
        add_import(out, &file);
        let local = alias
            .map(|a| text(a, context.source).to_string())
            .or_else(|| (parts.len() == 1).then(|| parts[0].clone()));
        if let Some(local) = local {
            out.bindings.insert(local, Binding::Module { file });
        }
    }
}

/// `from a.b import c as d` / `from .x import y`
fn from_import(node: Node, context: &Context, out: &mut PyFile) {
    let Some(module_node) = node.child_by_field_name("module_name") else {
        return;
    };
    let base = module_parts(module_node, context, &out.path);
    let module = module_file(context.files, &base);
    if let Some(file) = &module {
        add_import(out, file);
    }
    let mut cursor = node.walk();
    for item in node.children_by_field_name("name", &mut cursor) {
        let (name_node, alias) = match item.kind() {
            "aliased_import" => (
                item.child_by_field_name("name"),
                item.child_by_field_name("alias"),
            ),
            _ => (Some(item), None),
        };
        let Some(name_node) = name_node else { continue };
        let name = text(name_node, context.source).to_string();
        let local = alias
            .map(|a| text(a, context.source).to_string())
            .unwrap_or_else(|| name.clone());
        let submodule = module_file(context.files, &[base.clone(), vec![name.clone()]].concat());
        if let Some(file) = submodule {
            add_import(out, &file);
            out.bindings.insert(local, Binding::Module { file });
        } else if let Some(file) = &module {
            let file = file.clone();
            out.bindings.insert(local, Binding::Symbol { file, name });
        }
    }
}

/// `from` 뒤 모듈의 레포 기준 경로 조각. 상대 import 는 현재 파일의 폴더에서 푼다.
fn module_parts(module_node: Node, context: &Context, current: &str) -> Vec<String> {
    if module_node.kind() != "relative_import" {
        return dotted(module_node, context.source);
    }
    let raw = text(module_node, context.source);
    let dots = raw.chars().take_while(|ch| *ch == '.').count();
    let rest = &raw[dots..];
    let mut parts: Vec<String> = current.split('/').map(str::to_string).collect();
    parts.pop(); // 파일 이름
    for _ in 1..dots {
        parts.pop();
    }
    parts.extend(
        rest.split('.')
            .filter(|p| !p.is_empty())
            .map(str::to_string),
    );
    parts
}

// ---- 문자열과 호출 인자 ----

/// 문자열 리터럴의 내용. f-string 의 `{…}` 는 공백 하나로 바꾼다.
pub(super) fn string_value(node: Node, source: &str) -> Option<String> {
    match node.kind() {
        "string" => Some(
            children(node)
                .into_iter()
                .map(|part| match part.kind() {
                    "string_content" => text(part, source),
                    "interpolation" => " ",
                    _ => "",
                })
                .collect(),
        ),
        "concatenated_string" => Some(
            named_children(node)
                .into_iter()
                .filter_map(|part| string_value(part, source))
                .collect(),
        ),
        _ => None,
    }
}

/// (위치 인자들, 키워드 인자들)
fn arguments<'t>(call: Node<'t>, source: &str) -> (Vec<Node<'t>>, Vec<(String, Node<'t>)>) {
    let Some(list) = call.child_by_field_name("arguments") else {
        return (Vec::new(), Vec::new());
    };
    let mut positional = Vec::new();
    let mut keyword = Vec::new();
    for argument in named_children(list) {
        if argument.kind() == "keyword_argument" {
            let name = argument.child_by_field_name("name");
            let value = argument.child_by_field_name("value");
            if let (Some(name), Some(value)) = (name, value) {
                keyword.push((text(name, source).to_string(), value));
            }
        } else if argument.kind() != "comment" {
            positional.push(argument);
        }
    }
    (positional, keyword)
}

/// `X.method(...)` 호출이면 (X 의 텍스트, method 이름).
fn method_call<'a>(call: Node, source: &'a str) -> Option<(&'a str, &'a str)> {
    let function = call.child_by_field_name("function")?;
    if function.kind() != "attribute" {
        return None;
    }
    let object = function.child_by_field_name("object")?;
    let attribute = function.child_by_field_name("attribute")?;
    Some((text(object, source), text(attribute, source)))
}

fn keyword_string(keyword: &[(String, Node)], name: &str, source: &str) -> Option<String> {
    keyword
        .iter()
        .find(|(key, _)| key == name)
        .and_then(|(_, value)| string_value(*value, source))
}

// ---- 라우터 ----

/// `NAME = APIRouter(prefix="…")`
fn router_assignment(node: Node, context: &Context, out: &mut PyFile) {
    let (Some(left), Some(right)) = (
        node.child_by_field_name("left"),
        node.child_by_field_name("right"),
    ) else {
        return;
    };
    if left.kind() != "identifier" || right.kind() != "call" {
        return;
    }
    let callee = right
        .child_by_field_name("function")
        .map(|f| text(f, context.source))
        .unwrap_or("");
    if callee != "APIRouter" && !callee.ends_with(".APIRouter") {
        return;
    }
    let (_, keyword) = arguments(right, context.source);
    let prefix = keyword_string(&keyword, "prefix", context.source).unwrap_or_default();
    out.routers
        .push((text(left, context.source).to_string(), prefix));
}

/// `P.include_router(C, prefix="…")`
fn include_call(node: Node, context: &Context, out: &mut PyFile) {
    let Some((parent, method)) = method_call(node, context.source) else {
        return;
    };
    if method != "include_router" {
        return;
    }
    let (positional, keyword) = arguments(node, context.source);
    let Some(child) = positional.first() else {
        return;
    };
    out.includes.push(Include {
        parent: parent.to_string(),
        child: text(*child, context.source).to_string(),
        prefix: keyword_string(&keyword, "prefix", context.source).unwrap_or_default(),
    });
}

/// `@R.get("/path")` 가 붙은 함수.
fn routes(node: Node, context: &Context, out: &mut PyFile) {
    let handler = node
        .child_by_field_name("definition")
        .and_then(|definition| definition.child_by_field_name("name"))
        .map(|name| text(name, context.source).to_string())
        .unwrap_or_default();
    for decorator in children(node)
        .into_iter()
        .filter(|c| c.kind() == "decorator")
    {
        let Some(call) = decorator.named_child(0).filter(|c| c.kind() == "call") else {
            continue;
        };
        let Some((router, method)) = method_call(call, context.source) else {
            continue;
        };
        if !HTTP_METHODS.contains(&method) {
            continue;
        }
        let (positional, _) = arguments(call, context.source);
        let path = positional
            .first()
            .and_then(|first| string_value(*first, context.source));
        out.routes.push(Route {
            router: router.to_string(),
            method: method.to_ascii_uppercase(),
            path,
            handler: handler.clone(),
            line: line(decorator),
        });
    }
}

// ---- DB 사용 ----

fn sql_string(node: Node, context: &Context, function: &str, out: &mut PyFile) {
    let Some(value) = string_value(node, context.source) else {
        return;
    };
    if !is_sql(&value) {
        return;
    }
    for found in analyze_sql(&value, context.known) {
        out.uses.push(TableUse {
            file: out.path.clone(),
            function: function.to_string(),
            line: line(node),
            table: found.table,
            columns: found.columns,
            write: found.write,
            confidence: found.confidence,
        });
    }
}

/// `X.select("table", …)` 같은 DB 헬퍼 호출. 첫 인자가 알려진 테이블 이름일 때만.
fn helper_call(node: Node, context: &Context, function: &str, out: &mut PyFile) {
    let Some((_, method)) = method_call(node, context.source) else {
        return;
    };
    if !HELPER_METHODS.contains(&method) {
        return;
    }
    let (positional, keyword) = arguments(node, context.source);
    let Some(table) = positional
        .first()
        .and_then(|first| string_value(*first, context.source))
    else {
        return;
    };
    let Some(table_columns) = context.known.0.get(&table) else {
        return;
    };
    let values = positional.iter().chain(keyword.iter().map(|(_, v)| v));
    let columns = values
        .filter(|value| value.kind() == "dictionary")
        .flat_map(|dictionary| dictionary_keys(*dictionary, context.source))
        .filter(|key| table_columns.contains(key))
        .fold(Vec::new(), |mut seen: Vec<String>, key| {
            if !seen.contains(&key) {
                seen.push(key);
            }
            seen
        });
    out.uses.push(TableUse {
        file: out.path.clone(),
        function: function.to_string(),
        line: line(node),
        table,
        columns,
        write: method != "select",
        confidence: Confidence::High,
    });
}

fn dictionary_keys(dictionary: Node, source: &str) -> Vec<String> {
    named_children(dictionary)
        .into_iter()
        .filter(|pair| pair.kind() == "pair")
        .filter_map(|pair| pair.child_by_field_name("key"))
        .filter_map(|key| string_value(key, source))
        .collect()
}

pub(super) fn route_problem(file: &str, route: &Route) -> Problem {
    Problem {
        kind: ProblemKind::ParseFailure,
        file: file.to_string(),
        line: route.line,
        what: format!(
            "엔드포인트 경로가 문자열 리터럴이 아님: {} {}",
            route.method, route.handler
        ),
    }
}
