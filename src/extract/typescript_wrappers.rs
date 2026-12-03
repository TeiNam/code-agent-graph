//! fetch 래퍼 위에 만든 클라이언트: `const api = { get: (path) => request(path) }`.
//!
//! `request` 가 `fetch(\`/api${path}\`)` 처럼 첫 매개변수를 경로 끝에 붙여 부르면 래퍼로 보고,
//! HTTP 메서드 이름의 속성이 그 래퍼에 자기 첫 매개변수를 넘기는 객체를 클라이언트로 본다.
// shortcut: 래퍼와 객체가 같은 파일에 있을 때만 안다, 다른 파일의 래퍼를 쓰는 코드가 보이면 import 를 따라간다

use super::tree::{children, text};
use super::typescript::{call_arguments, literal, HTTP_METHODS};
use std::collections::HashMap;
use tree_sitter::Node;

const FUNCTION_KINDS: [&str; 3] = ["arrow_function", "function_expression", "function"];

#[derive(Debug, Default)]
pub(super) struct Wrapped {
    /// (래퍼 함수의 이름, 그 `fetch` 의 URL). 이 `fetch` 는 호출 한 건으로 세지 않는다.
    pub wrappers: Vec<(String, String)>,
    /// (클라이언트 이름, 경로 접두). `TsFile::clients` 와 같은 모양이다.
    pub clients: Vec<(String, Option<String>)>,
}

fn first_parameter<'a>(function: Node, source: &'a str) -> Option<&'a str> {
    let first = match function.child_by_field_name("parameter") {
        Some(single) => single,
        None => function.child_by_field_name("parameters")?.named_child(0)?,
    };
    let name = match first.kind() {
        "identifier" => first,
        _ => first.child_by_field_name("pattern")?,
    };
    (name.kind() == "identifier").then(|| text(name, source))
}

fn collect<'t>(node: Node<'t>, kind: &str, out: &mut Vec<Node<'t>>) {
    if node.kind() == kind {
        out.push(node);
    }
    for child in children(node) {
        collect(child, kind, out);
    }
}

fn all<'t>(node: Node<'t>, kind: &str) -> Vec<Node<'t>> {
    let mut out = Vec::new();
    collect(node, kind, &mut out);
    out
}

fn callee_name<'a>(call: Node, source: &'a str) -> Option<&'a str> {
    call.child_by_field_name("function")
        .map(|callee| text(callee, source))
}

/// 함수가 `fetch(\`접두${첫 매개변수}\`)` 를 부르면 (접두, URL 전체).
fn fetch_prefix(function: Node, source: &str) -> Option<(String, String)> {
    let tail = format!("${{{}}}", first_parameter(function, source)?);
    all(function, "call_expression")
        .into_iter()
        .filter(|call| callee_name(*call, source) == Some("fetch"))
        .filter_map(|call| literal(*call_arguments(call).first()?, source))
        .find_map(|url| Some((url.strip_suffix(&tail)?.to_string(), url.clone())))
}

/// 객체의 HTTP 메서드 속성이 래퍼에 자기 첫 매개변수를 넘기면 그 래퍼의 접두.
fn object_prefix(object: Node, wrappers: &HashMap<&str, String>, source: &str) -> Option<String> {
    children(object).into_iter().find_map(|member| {
        let key = member
            .child_by_field_name("key")
            .or_else(|| member.child_by_field_name("name"))?;
        if !HTTP_METHODS.contains(&text(key, source)) {
            return None;
        }
        let function = member.child_by_field_name("value").unwrap_or(member);
        let parameter = first_parameter(function, source)?;
        all(function, "call_expression")
            .into_iter()
            .find_map(|call| {
                let passed = *call_arguments(call).first()?;
                let forwards = passed.kind() == "identifier" && text(passed, source) == parameter;
                wrappers
                    .get(callee_name(call, source)?)
                    .filter(|_| forwards)
                    .cloned()
            })
    })
}

pub(super) fn find(root: Node, source: &str) -> Wrapped {
    let declarators = all(root, "variable_declarator");
    let named = |node: Node| {
        node.child_by_field_name("name")
            .map(|name| text(name, source))
    };
    let assigned = declarators.iter().filter_map(|declarator| {
        let value = declarator.child_by_field_name("value")?;
        FUNCTION_KINDS
            .contains(&value.kind())
            .then_some((named(*declarator)?, value))
    });
    let found: Vec<(&str, (String, String))> = all(root, "function_declaration")
        .into_iter()
        .filter_map(|function| Some((named(function)?, function)))
        .chain(assigned)
        .filter_map(|(name, function)| Some((name, fetch_prefix(function, source)?)))
        .collect();
    let wrappers: HashMap<&str, String> = found
        .iter()
        .map(|(name, (prefix, _))| (*name, prefix.clone()))
        .collect();
    let clients = declarators
        .iter()
        .filter_map(|declarator| {
            let object = declarator
                .child_by_field_name("value")
                .filter(|value| value.kind() == "object")?;
            let prefix = object_prefix(object, &wrappers, source)?;
            Some((named(*declarator)?.to_string(), Some(prefix)))
        })
        .collect();
    Wrapped {
        wrappers: found
            .iter()
            .map(|(name, (_, url))| (name.to_string(), url.clone()))
            .collect(),
        clients,
    }
}
