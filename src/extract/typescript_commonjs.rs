//! CommonJS: `require(…)` 와 `module.exports`·`exports.x`.

use super::tree::{named_children, text};
use super::typescript::{record_import, Context, Imported, TsFile};
use tree_sitter::Node;

/// 대입의 왼쪽이 내보내기일 때 그 대상.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ExportTarget {
    /// `module.exports = …`
    Whole,
    /// `exports.x = …`, `module.exports.x = …`
    Named(String),
}

pub(super) fn export_target(left: Node, source: &str) -> Option<ExportTarget> {
    if left.kind() != "member_expression" {
        return None;
    }
    let object = text(left.child_by_field_name("object")?, source);
    let property = text(left.child_by_field_name("property")?, source);
    match (object, property) {
        ("module", "exports") => Some(ExportTarget::Whole),
        ("exports" | "module.exports", name) => Some(ExportTarget::Named(name.to_string())),
        _ => None,
    }
}

/// 모듈 수준 `대상 = 값` 내보내기의 (대상, 값).
pub(super) fn export_assignment<'t>(
    statement: Node<'t>,
    source: &str,
) -> Option<(ExportTarget, Node<'t>, Node<'t>)> {
    let assignment = statement.named_child(0).filter(|inner| {
        statement.kind() == "expression_statement" && inner.kind() == "assignment_expression"
    })?;
    let target = export_target(assignment.child_by_field_name("left")?, source)?;
    Some((target, assignment, assignment.child_by_field_name("right")?))
}

/// `{ a, b: c }` 의 (키, 값 이름). 값이 이름이 아닌 항목은 뺀다.
fn object_entries<'a>(object: Node, source: &'a str) -> Vec<(&'a str, &'a str)> {
    named_children(object)
        .into_iter()
        .filter_map(|entry| match entry.kind() {
            "shorthand_property_identifier" | "shorthand_property_identifier_pattern" => {
                Some((text(entry, source), text(entry, source)))
            }
            "pair" | "pair_pattern" => {
                let key = entry.child_by_field_name("key")?;
                let value = entry
                    .child_by_field_name("value")
                    .filter(|value| value.kind() == "identifier")?;
                let key = text(key, source).trim_matches(['"', '\'']);
                Some((key, text(value, source)))
            }
            _ => None,
        })
        .collect()
}

/// 이름을 나열하기만 하는 내보내기인가(`module.exports = { a, b }`, `exports.a = a`).
/// ESM 의 `export { a, b }` 처럼 사용으로 세지 않는다.
pub(super) fn is_name_list(statement: Node, source: &str) -> bool {
    export_assignment(statement, source).is_some_and(|(_, _, value)| match value.kind() {
        "identifier" => true,
        "object" => object_entries(value, source).len() == named_children(value).len(),
        _ => false,
    })
}

/// 내보내기가 가리키는 이 파일의 이름들(`exported` 표시에 쓴다).
pub(super) fn exported_names<'a>(statement: Node, source: &'a str) -> Vec<&'a str> {
    let Some((_, _, value)) = export_assignment(statement, source) else {
        return Vec::new();
    };
    match value.kind() {
        "identifier" => vec![text(value, source)],
        "object" => object_entries(value, source)
            .into_iter()
            .map(|(_, name)| name)
            .collect(),
        _ => Vec::new(),
    }
}

/// `module.exports = X` 는 기본 내보내기, `{ list: listUsers }`·`exports.list = listUsers` 는 다른 이름으로 내보내기.
pub(super) fn exports(statement: Node, context: &Context, out: &mut TsFile) {
    let Some((target, _, value)) = export_assignment(statement, context.source) else {
        return;
    };
    let renamed: Vec<(&str, &str)> = match (&target, value.kind()) {
        (ExportTarget::Whole, "identifier") => {
            out.default_export = Some(text(value, context.source).to_string());
            out.is_commonjs_default = true;
            Vec::new()
        }
        (ExportTarget::Whole, "object") => {
            // 앞서 `module.exports = X` 가 있었어도 이제 내보내는 것은 이 객체다.
            out.default_export = None;
            out.is_commonjs_default = false;
            object_entries(value, context.source)
        }
        // `module.exports = function work() {…}`
        (ExportTarget::Whole, "function_expression") => {
            let name = value.child_by_field_name("name");
            out.default_export = name.map(|name| text(name, context.source).to_string());
            out.is_commonjs_default = out.default_export.is_some();
            Vec::new()
        }
        (ExportTarget::Named(key), "identifier") => vec![(key, text(value, context.source))],
        _ => Vec::new(),
    };
    for (key, name) in renamed.into_iter().filter(|(key, name)| key != name) {
        let own = (out.path.clone(), Imported::Named(name.to_string()));
        out.bindings.insert(key.to_string(), own);
    }
}

/// 선언 `const 이름 = …` 의 이름 노드.
fn declared(declarator: Node) -> Option<Node> {
    declarator
        .child_by_field_name("name")
        .filter(|_| declarator.kind() == "variable_declarator")
}

/// `require('./a')` 를 어떤 이름에 묶는지 본다.
pub(super) fn require(call: Node, specifier: &str, context: &Context, out: &mut TsFile) {
    let Some(file) = record_import(call, specifier, context, out) else {
        return;
    };
    let Some(parent) = call.parent() else {
        return;
    };
    // `const f = require('./a').f`
    if parent.kind() == "member_expression" {
        let local = parent
            .parent()
            .and_then(declared)
            .filter(|name| name.kind() == "identifier");
        if let (Some(local), Some(property)) = (local, parent.child_by_field_name("property")) {
            let imported = Imported::Named(text(property, context.source).to_string());
            out.bindings
                .insert(text(local, context.source).to_string(), (file, imported));
        }
        return;
    }
    // `module.exports = require('./leaf')`: 저쪽이 내보내는 것을 그대로 내보낸다.
    let reexports = parent.kind() == "assignment_expression"
        && parent
            .child_by_field_name("left")
            .and_then(|left| export_target(left, context.source))
            == Some(ExportTarget::Whole);
    if reexports && file != out.path {
        out.star_sources.push(file);
        return;
    }
    let Some(name) = declared(parent) else {
        return;
    };
    match name.kind() {
        "identifier" => {
            out.requires
                .insert(text(name, context.source).to_string(), file);
        }
        "object_pattern" => {
            for (key, local) in object_entries(name, context.source) {
                let imported = Imported::Named(key.to_string());
                out.bindings
                    .insert(local.to_string(), (file.clone(), imported));
            }
        }
        _ => {}
    }
}
