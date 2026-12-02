//! Rust 참조 추출: 이름, 경로, 메서드 호출, 매크로 인자, SQL 로 보이는 문자열.

use super::python_symbols::{is_field, receiver_class};
use super::resolve::{RawRef, RefKind};
use super::rust_symbols::WRAPPED;
use super::sql::is_sql;
use super::tree::{children, line, text};
use std::collections::{HashMap, HashSet};
use tree_sitter::Node;

const SELF_TYPE: &str = "Self";
const PATH_SEPARATOR: &str = "::";
/// `Arc`·`Rc`·`Box` 자신이 답하는 메서드. 안쪽 타입의 같은 이름 메서드가 아니다.
const WRAPPER_METHODS: [&str; 1] = ["clone"];
/// 지역 이름을 선언하는 노드와 그 패턴이 든 필드. `None` 이면 노드 전체가 패턴이다.
const BINDERS: [(&str, Option<&str>); 6] = [
    ("parameter", Some("pattern")),
    ("let_declaration", Some("pattern")),
    ("for_expression", Some("pattern")),
    ("let_condition", Some("pattern")),
    ("match_arm", Some("pattern")),
    ("closure_parameters", None),
];

pub(super) struct Walk<'a> {
    pub source: &'a str,
    pub owners: &'a HashMap<usize, String>,
    /// `receiver_key` → 타입 이름
    pub receivers: HashMap<String, String>,
}

/// SQL 로 보이는 문자열 하나.
pub(super) struct SqlText {
    pub from: String,
    pub line: u32,
    pub text: String,
}

#[derive(Default)]
pub(super) struct Found {
    pub refs: Vec<RawRef>,
    pub sql: Vec<SqlText>,
}

/// 지금 걷고 있는 자리: 감싸는 심볼과 그 안에서 선언한 지역 이름.
struct Place<'a> {
    from: &'a str,
    locals: &'a HashSet<String>,
}

fn is_binding_name(name: &str) -> bool {
    name.starts_with(|first: char| first.is_lowercase() || first == '_')
}

/// 패턴 안에서 새로 묶이는 이름. 대문자로 시작하면 상수·열거값을 가리키는 것이다.
fn pattern_names(node: Node, source: &str, out: &mut HashSet<String>) {
    let name = text(node, source);
    if matches!(node.kind(), "identifier" | "shorthand_field_identifier") && is_binding_name(name) {
        out.insert(name.to_string());
    }
    for child in children(node) {
        pattern_names(child, source, out);
    }
}

/// 심볼 본문에서 선언한 지역 이름: 매개변수, `let`, 클로저 인자, `for`·`match`·`if let` 패턴.
// shortcut: 블록 범위를 보지 않고 심볼 전체에서 모은다, 지역 이름 때문에 놓친 참조가 보이면 범위를 나눈다
fn locals(node: Node, source: &str, out: &mut HashSet<String>) {
    let binder = BINDERS.iter().find(|(kind, _)| *kind == node.kind());
    match binder {
        Some((_, Some(field))) => {
            if let Some(pattern) = node.child_by_field_name(field) {
                pattern_names(pattern, source, out);
            }
        }
        Some((_, None)) => pattern_names(node, source, out),
        None => {}
    }
    for child in children(node) {
        locals(child, source, out);
    }
}

/// `a::b::c` 의 조각. 풀 수 없는 모양(`<T as Tr>::f`)이면 `None`.
fn segments(node: Node, source: &str) -> Option<Vec<String>> {
    match node.kind() {
        "identifier" | "type_identifier" | "crate" | "self" | "super" => {
            Some(vec![text(node, source).to_string()])
        }
        "generic_type" => segments(node.child_by_field_name("type")?, source),
        "scoped_identifier" | "scoped_type_identifier" => {
            let before = match node.child_by_field_name("path") {
                Some(path) => segments(path, source)?,
                None => Vec::new(),
            };
            let name = text(node.child_by_field_name("name")?, source).to_string();
            Some([before, vec![name]].concat())
        }
        _ => None,
    }
}

/// 호출되는 자리인가: `f(…)`, `f::<T>(…)`.
fn is_callee(node: Node) -> bool {
    let callee = node
        .parent()
        .filter(|parent| parent.kind() == "generic_function")
        .unwrap_or(node);
    callee
        .parent()
        .is_some_and(|call| call.kind() == "call_expression" && is_field(call, "function", callee))
}

fn push(out: &mut Found, at: Node, from: &str, kind: RefKind) {
    out.refs.push(RawRef {
        from: from.to_string(),
        line: line(at),
        kind,
    });
}

/// 경로로 적은 것. 못 풀면 외부 것이므로 호출이어도 이름으로 남기지 않는다(`is_call: false`).
fn path_kind(parts: &[String], is_call: bool) -> Option<RefKind> {
    let (name, owner) = parts.split_last()?;
    let name = name.clone();
    Some(match owner {
        [] => RefKind::Name(name),
        [only] if only == SELF_TYPE => RefKind::SelfMember { name, is_call },
        _ => RefKind::Member {
            object: owner.join(PATH_SEPARATOR),
            name,
            is_call: false,
        },
    })
}

/// 메서드 호출 `receiver.name(…)`. `receiver` 는 (노드 종류, 글자). 복잡한 식이면 `None`.
fn method_kind(receiver: Option<(&str, &str)>, name: &str, walk: &Walk, place: &Place) -> RefKind {
    let name = name.to_string();
    let typed = receiver.and_then(|(_, raw)| receiver_class(&walk.receivers, place.from, raw));
    match (receiver, typed) {
        (Some(("self", _)), _) => RefKind::SelfMember {
            name,
            is_call: true,
        },
        (_, Some(class))
            if !(class.starts_with(WRAPPED) && WRAPPER_METHODS.contains(&name.as_str())) =>
        {
            RefKind::Typed {
                class: class.trim_start_matches(WRAPPED).to_string(),
                name,
            }
        }
        // 지역 변수가 아닌 이름(`CONFIG.get()`)은 그 심볼로도 잇는다.
        (Some(("identifier", raw)), _) if !place.locals.contains(raw) => RefKind::Member {
            object: raw.to_string(),
            name,
            is_call: true,
        },
        _ => RefKind::Member {
            object: String::new(),
            name,
            is_call: true,
        },
    }
}

/// `value.field` 또는 `value.field(…)`.
fn field_access(node: Node, walk: &Walk, place: &Place, out: &mut Found) {
    let (Some(value), Some(field)) = (
        node.child_by_field_name("value"),
        node.child_by_field_name("field"),
    ) else {
        return;
    };
    let is_method = field.kind() == "field_identifier" && is_callee(node);
    if !is_method {
        return references(value, walk, place, out);
    }
    let receiver = matches!(value.kind(), "self" | "identifier" | "field_expression")
        .then(|| (value.kind(), text(value, walk.source)));
    let kind = method_kind(receiver, text(field, walk.source), walk, place);
    let is_known = !matches!(&kind, RefKind::Member { object, .. } if object.is_empty());
    push(out, node, place.from, kind);
    // 수신자가 무엇인지 정해졌으면 그 이름을 따로 세지 않는다.
    if !is_known {
        references(value, walk, place, out);
    }
}

fn string(node: Node, walk: &Walk, place: &Place, out: &mut Found) {
    // `\n` 과 줄 잇기(`\` + 줄바꿈)는 낱말을 가르는 공백으로 읽는다.
    let content: String = children(node)
        .into_iter()
        .filter_map(|part| match part.kind() {
            "string_content" => Some(text(part, walk.source)),
            "escape_sequence" => Some(" "),
            _ => None,
        })
        .collect();
    if is_sql(&content) {
        out.sql.push(SqlText {
            from: place.from.to_string(),
            line: line(node),
            text: content,
        });
    }
}

fn is_open_paren(node: Node, source: &str) -> bool {
    node.kind() == "token_tree" && text(node, source).starts_with('(')
}

/// 매크로 인자는 문법 트리가 아니라 토큰 열이다. 이름, `a::b` 경로, `x.m(…)` 호출을 읽는다.
fn tokens(tree: Node, walk: &Walk, place: &Place, out: &mut Found) {
    let items = children(tree);
    let kind_at = |index: usize| items.get(index).map(|item| item.kind());
    let mut index = 0;
    while index < items.len() {
        let item = items[index];
        let start = index;
        index += 1;
        match item.kind() {
            "token_tree" => tokens(item, walk, place, out),
            "string_literal" | "raw_string_literal" => string(item, walk, place, out),
            "identifier" | "self" | "crate" | "super" => {
                let mut parts = vec![text(item, walk.source).to_string()];
                while kind_at(index) == Some(PATH_SEPARATOR)
                    && kind_at(index + 1) == Some("identifier")
                {
                    parts.push(text(items[index + 1], walk.source).to_string());
                    index += 2;
                }
                let is_call = items
                    .get(index)
                    .is_some_and(|next| is_open_paren(*next, walk.source));
                let after_dot = start > 0 && kind_at(start - 1) == Some(".");
                let name = text(item, walk.source);
                let kind = if after_dot {
                    // `x.y.m()` 의 수신자 `x.y` 는 복잡한 식으로 본다.
                    let simple = start >= 2 && (start < 3 || kind_at(start - 3) != Some("."));
                    let receiver = simple
                        .then(|| items[start - 2])
                        .filter(|r| matches!(r.kind(), "identifier" | "self"))
                        .map(|r| (r.kind(), text(r, walk.source)));
                    (is_call && item.kind() == "identifier")
                        .then(|| method_kind(receiver, name, walk, place))
                } else if parts.len() == 1 {
                    let is_read = is_call || !place.locals.contains(name);
                    (item.kind() == "identifier" && is_read)
                        .then(|| RefKind::Name(name.to_string()))
                } else {
                    path_kind(&parts, is_call)
                };
                if let Some(kind) = kind {
                    push(out, item, place.from, kind);
                }
            }
            _ => {}
        }
    }
}

fn name(node: Node, walk: &Walk, place: &Place, out: &mut Found) {
    let declares = node.parent().is_some_and(|parent| {
        let is_own_name = is_field(parent, "name", node) && parent.kind() != "struct_expression";
        is_own_name || is_field(parent, "macro", node)
    });
    let raw = text(node, walk.source);
    let is_local = node.kind() == "identifier" && place.locals.contains(raw) && !is_callee(node);
    if !declares && !is_local {
        push(out, node, place.from, RefKind::Name(raw.to_string()));
    }
}

fn references(node: Node, walk: &Walk, place: &Place, out: &mut Found) {
    let owned = walk.owners.get(&node.id());
    let mut own_locals = HashSet::new();
    if owned.is_some() {
        locals(node, walk.source, &mut own_locals);
    }
    let place = &match owned {
        Some(owner) => Place {
            from: owner,
            locals: &own_locals,
        },
        None => Place { ..*place },
    };
    match node.kind() {
        "use_declaration"
        | "attribute_item"
        | "inner_attribute_item"
        | "line_comment"
        | "block_comment"
        | "lifetime"
        | "label" => return,
        "string_literal" | "raw_string_literal" => return string(node, walk, place, out),
        "field_expression" => return field_access(node, walk, place, out),
        "identifier" | "type_identifier" => return name(node, walk, place, out),
        "macro_invocation" => {
            for tree in children(node)
                .into_iter()
                .filter(|c| c.kind() == "token_tree")
            {
                tokens(tree, walk, place, out);
            }
            return;
        }
        "scoped_identifier" | "scoped_type_identifier" => {
            let kind =
                segments(node, walk.source).and_then(|parts| path_kind(&parts, is_callee(node)));
            if let Some(kind) = kind {
                return push(out, node, place.from, kind);
            }
        }
        // `impl Trait for Type` 의 머리는 `EXTENDS` 로 나간다.
        "impl_item" => {
            if let Some(body) = node.child_by_field_name("body") {
                references(body, walk, place, out);
            }
            return;
        }
        _ => {}
    }
    for child in children(node) {
        references(child, walk, place, out);
    }
}

pub(super) fn collect(root: Node, walk: &Walk) -> Found {
    let mut out = Found::default();
    let place = Place {
        from: "",
        locals: &HashSet::new(),
    };
    references(root, walk, &place, &mut out);
    out
}
