//! Python 추출기: FastAPI 엔드포인트, import, SQL 문자열, DB 헬퍼 호출.

use super::python_routes::{endpoints, Include, Route};
use super::python_symbols::{scope, symbol_name};
use super::resolve::{resolve, Binding, FileScope};
use super::sql::{analyze_dynamic_sql, analyze_sql, is_sql, names_a_table};
use super::tree::{children, line, load, named_children, text};
use crate::model::{Confidence, KnownTables, Problem, ProblemKind, RepoFacts, TableUse};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use tree_sitter::Node;

const HTTP_METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];
const HELPER_METHODS: [&str; 4] = ["select", "insert", "update", "delete"];

/// 동적 import 함수. 첫 인자가 모듈 경로 문자열이다.
const DYNAMIC_IMPORTERS: [&str; 3] = ["importlib.import_module", "import_module", "__import__"];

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
    /// `from x import *` 로 통째로 가져온 파일.
    pub star_sources: Vec<String>,
    pub dynamic_imports: Vec<String>,
    /// 심볼·상속·아직 안 풀린 참조.
    pub scope: FileScope,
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
                    scope: scope(tree.root_node(), &source, file),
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
    let resolved = resolve(
        parsed
            .iter()
            .map(|f| FileScope {
                path: f.path.clone(),
                bindings: f.bindings.clone(),
                star_sources: f.star_sources.clone(),
                dynamic_imports: f.dynamic_imports.clone(),
                ..f.scope.clone()
            })
            .collect(),
    );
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
        "string" | "concatenated_string" => {
            sql_string(node, context, function, out);
            return;
        }
        "binary_operator" if sql_string(node, context, function, out) => return,
        "assignment" => router_assignment(node, context, out),
        "call" => {
            dynamic_import(node, context, out);
            include_call(node, context, out);
            helper_call(node, context, function, out);
        }
        "decorated_definition" => routes(node, context, out),
        _ => {}
    }
    // `function` 은 감싸는 심볼 이름이다(모듈 수준이면 빈 문자열).
    let owned = symbol_name(node, context.source);
    let inner = owned.as_deref().unwrap_or(function);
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
    let at_root = candidates
        .into_iter()
        .find(|candidate| files.contains(candidate.as_str()));
    if at_root.is_some() || joined.is_empty() {
        return at_root;
    }
    // 패키지 루트가 레포 루트가 아닐 때(`app/services/…`): 끝이 맞는 파일이 하나뿐이면 그것.
    let tails = [format!("/{joined}.py"), format!("/{joined}/__init__.py")];
    let mut matches = files
        .iter()
        .filter(|file| tails.iter().any(|tail| file.ends_with(tail.as_str())));
    match (matches.next(), matches.next()) {
        (Some(only), None) => Some(only.to_string()),
        _ => None,
    }
}

/// 풀지 못한 import 가 레포 안을 가리키는 것으로 보이면 `Problem` 을 남긴다.
fn report_unresolved(node: Node, parts: &[String], context: &Context, out: &mut PyFile) {
    let Some(first) = parts.first() else { return };
    let module = format!("{first}.py");
    let is_local = context
        .files
        .iter()
        .any(|file| file.split('/').any(|part| part == first || part == module));
    if is_local {
        out.problems.push(Problem {
            kind: ProblemKind::UnresolvedImport,
            file: out.path.clone(),
            line: line(node),
            what: format!("import 를 풀지 못함: {}", parts.join(".")),
        });
    }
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
            report_unresolved(node, &parts, context, out);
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
        let is_star = children(node).iter().any(|c| c.kind() == "wildcard_import");
        if is_star && *file != out.path {
            out.star_sources.push(file.clone());
        }
    }
    let mut found_submodule = false;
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
            found_submodule = true;
            add_import(out, &file);
            out.bindings.insert(local, Binding::Module { file });
        } else if let Some(file) = &module {
            let file = file.clone();
            out.bindings.insert(local, Binding::Symbol { file, name });
        }
    }
    if module.is_none() && !found_submodule {
        report_unresolved(node, &base, context, out);
    }
}

/// `importlib.import_module("a.b")`, `__import__("a")`.
fn dynamic_import(node: Node, context: &Context, out: &mut PyFile) {
    let callee = node
        .child_by_field_name("function")
        .map(|f| text(f, context.source))
        .unwrap_or("");
    if !DYNAMIC_IMPORTERS.contains(&callee) {
        return;
    }
    let (positional, _) = arguments(node, context.source);
    let Some(module) = positional
        .first()
        .and_then(|first| string_value(*first, context.source))
    else {
        return;
    };
    let parts: Vec<String> = module.split('.').map(str::to_string).collect();
    if let Some(file) = module_file(context.files, &parts).filter(|file| *file != out.path) {
        add_import(out, &file);
        out.dynamic_imports.push(file);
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

/// SQL 후보 문자열과, 실행 때에야 정해지는 조각(f-string 의 `{…}`, `+` 로 이은 변수)이 있는지.
fn sql_text(node: Node, source: &str) -> Option<(String, bool)> {
    match node.kind() {
        "string" => {
            let parts = children(node);
            let is_dynamic = parts.iter().any(|p| p.kind() == "interpolation");
            // `{DB_TABLES['user']}` 처럼 보간식 안에 테이블 이름이 있을 수 있어 식의 글자를 남긴다.
            let value = parts
                .iter()
                .filter(|p| matches!(p.kind(), "string_content" | "interpolation"))
                .map(|p| text(*p, source))
                .collect();
            Some((value, is_dynamic))
        }
        "concatenated_string" => {
            let parts: Vec<(String, bool)> = named_children(node)
                .into_iter()
                .filter_map(|part| sql_text(part, source))
                .collect();
            let is_dynamic = parts.iter().any(|(_, dynamic)| *dynamic);
            Some((
                parts.into_iter().map(|(text, _)| text).collect(),
                is_dynamic,
            ))
        }
        "parenthesized_expression" => sql_text(node.named_child(0)?, source),
        "binary_operator" => {
            let operator = node.child_by_field_name("operator")?;
            if text(operator, source) != "+" {
                return None;
            }
            let side = |name| {
                node.child_by_field_name(name)
                    .and_then(|child| sql_text(child, source))
            };
            let (left, right) = (side("left"), side("right"));
            if left.is_none() && right.is_none() {
                return None;
            }
            let unknown = || (" ".to_string(), true);
            let (left, right) = (left.unwrap_or_else(unknown), right.unwrap_or_else(unknown));
            Some((format!("{}{}", left.0, right.0), left.1 || right.1))
        }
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

/// `prefix=` 인자의 값. 있는데 문자열 리터럴이 아니면 `Problem` 을 남기고 빈 접두로 둔다.
fn prefix_of(
    call: Node,
    keyword: &[(String, Node)],
    context: &Context,
    out: &mut PyFile,
) -> String {
    let Some((_, value)) = keyword.iter().find(|(key, _)| key == "prefix") else {
        return String::new();
    };
    string_value(*value, context.source).unwrap_or_else(|| {
        out.problems.push(Problem {
            kind: ProblemKind::ParseFailure,
            file: out.path.clone(),
            line: line(call),
            what: format!(
                "라우터 접두가 문자열 리터럴이 아님: {} — 이 아래 엔드포인트 경로가 틀릴 수 있음",
                text(*value, context.source)
            ),
        });
        String::new()
    })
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
    let prefix = prefix_of(right, &keyword, context, out);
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
    let prefix = prefix_of(node, &keyword, context, out);
    out.includes.push(Include {
        parent: parent.to_string(),
        child: text(*child, context.source).to_string(),
        prefix,
        line: line(node),
    });
}

/// `@R.get("/path")` 가 붙은 함수.
fn routes(node: Node, context: &Context, out: &mut PyFile) {
    // 핸들러가 심볼이면 심볼 이름(`Cls.method`), 아니면(중첩 함수) 함수 이름.
    let handler = node
        .child_by_field_name("definition")
        .and_then(|definition| {
            symbol_name(definition, context.source).or_else(|| {
                definition
                    .child_by_field_name("name")
                    .map(|name| text(name, context.source).to_string())
            })
        })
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
        let (positional, keyword) = arguments(call, context.source);
        let methods = if method == "api_route" {
            let listed = keyword
                .iter()
                .find(|(key, _)| key == "methods")
                .and_then(|(_, value)| string_list(*value, context.source));
            let Some(listed) = listed else {
                out.problems.push(Problem {
                    kind: ProblemKind::ParseFailure,
                    file: out.path.clone(),
                    line: line(decorator),
                    what: format!("api_route 의 methods 가 문자열 목록이 아님: {handler}"),
                });
                continue;
            };
            listed
        } else if HTTP_METHODS.contains(&method) {
            vec![method.to_string()]
        } else {
            continue;
        };
        let path = positional
            .first()
            .and_then(|first| string_value(*first, context.source));
        for method in methods {
            out.routes.push(Route {
                router: router.to_string(),
                method: method.to_ascii_uppercase(),
                path: path.clone(),
                handler: handler.clone(),
                line: line(decorator),
            });
        }
    }
}

/// `["GET", "POST"]` 같은 문자열 리터럴 목록.
fn string_list(node: Node, source: &str) -> Option<Vec<String>> {
    if node.kind() != "list" {
        return None;
    }
    named_children(node)
        .into_iter()
        .map(|item| string_value(item, source))
        .collect()
}

// ---- DB 사용 ----

/// SQL 로 보이는 문자열이면 테이블 사용을 기록하고 `true`.
fn sql_string(node: Node, context: &Context, function: &str, out: &mut PyFile) -> bool {
    // 문장으로 혼자 서 있는 문자열(docstring)은 실행되는 SQL 이 아니다.
    if node
        .parent()
        .is_some_and(|p| p.kind() == "expression_statement")
    {
        return false;
    }
    let Some((value, is_dynamic)) = sql_text(node, context.source) else {
        return false;
    };
    if !is_sql(&value) {
        return false;
    }
    let found = if is_dynamic {
        analyze_dynamic_sql(&value, context.known)
    } else {
        analyze_sql(&value, context.known)
    };
    if found.is_empty() && names_a_table(&value) {
        out.problems.push(Problem {
            kind: ProblemKind::ParseFailure,
            file: out.path.clone(),
            line: line(node),
            what: "SQL 문자열에서 알려진 테이블을 찾지 못함".to_string(),
        });
    }
    // 실행 때 조립되는 SQL 은 어떤 컬럼을 쓰는지 알 수 없다: 테이블 수준, 확신 낮음으로 온다.
    for found in found {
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
    true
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
    let usage = |columns| TableUse {
        file: out.path.clone(),
        function: function.to_string(),
        line: line(node),
        table: table.clone(),
        columns,
        write: method != "select",
        confidence: Confidence::High,
    };
    // select 는 행 전체를 돌려준다. 조건에 쓴 컬럼만 읽는다고 볼 수 없다.
    let whole_table = (method == "select" && !columns.is_empty()).then(|| usage(Vec::new()));
    let named = usage(columns);
    out.uses.push(named);
    out.uses.extend(whole_table);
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
