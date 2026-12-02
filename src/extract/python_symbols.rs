//! Python 심볼과 참조 추출.
//!
//! 무엇을 심볼로 보고 시그니처·docstring 을 어떻게 자르는지는 codegraph(MIT,
//! `codegraph-kernel/src/python.rs`)의 규칙을 참조했다. 코드는 옮기지 않았다.

use super::python::string_value;
use super::resolve::{ClassBase, FileScope, RawRef, RefKind};
use super::tree::{children, line, named_children, text};
use crate::model::{SymbolFact, SymbolKind, SIGNATURE_MAX_CHARS};
use std::collections::{BTreeSet, HashMap};
use tree_sitter::Node;

/// 상수 시그니처에 싣는 오른쪽 값의 글자 수.
const CONSTANT_VALUE_CHARS: usize = 60;
const SELF_NAMES: [&str; 2] = ["self", "cls"];
const OWN_PREFIXES: [&str; 3] = ["self.", "cls.", "this."];
/// 타입 표기에서 "값 없음" 을 뜻하는 이름.
const NULLISH: [&str; 3] = ["None", "null", "undefined"];

/// 그 아래의 정의가 여전히 감싸는 범위(모듈·클래스)의 것인 문장.
const CONDITIONALS: [&str; 7] = [
    "if_statement",
    "try_statement",
    "with_statement",
    "elif_clause",
    "else_clause",
    "except_clause",
    "finally_clause",
];

fn is_conditional(node: Node) -> bool {
    CONDITIONALS.contains(&node.kind())
        || (node.kind() == "block" && node.parent().is_some_and(is_conditional))
}

/// 데코레이터와 `if`·`try`·`with` 를 건너뛴 부모.
fn holder(node: Node) -> Option<Node> {
    let mut parent = node.parent()?;
    while parent.kind() == "decorated_definition" || is_conditional(parent) {
        parent = parent.parent()?;
    }
    Some(parent)
}

/// 이 노드가 심볼을 시작하면 그 이름: 모듈 수준 `def`·`class`, 모듈 수준 클래스 바로 아래의 `def`.
pub(super) fn symbol_name(node: Node, source: &str) -> Option<String> {
    let is_function = node.kind() == "function_definition";
    if !is_function && node.kind() != "class_definition" {
        return None;
    }
    let name = text(node.child_by_field_name("name")?, source);
    let owner = holder(node)?;
    if owner.kind() == "module" {
        return Some(name.to_string());
    }
    let class = owner.parent().filter(|class| {
        is_function && owner.kind() == "block" && class.kind() == "class_definition"
    })?;
    holder(class).filter(|top| top.kind() == "module")?;
    let class_name = text(class.child_by_field_name("name")?, source);
    Some(format!("{class_name}.{name}"))
}

/// 공백을 하나로 줄이고 `max` 글자에서 자른다.
pub(super) fn shorten(raw: &str, max: usize) -> String {
    let flat = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    format!("{}…", flat.chars().take(max).collect::<String>())
}

pub(super) fn end_line(node: Node) -> u32 {
    node.end_position().row as u32 + 1
}

/// 본문 첫 문장이 문자열이면 그 첫 줄.
fn docstring(body: Option<Node>, source: &str) -> String {
    body.into_iter()
        .flat_map(named_children)
        .find(|statement| statement.kind() != "comment")
        .filter(|statement| statement.kind() == "expression_statement")
        .and_then(|statement| statement.named_child(0))
        .and_then(|first| string_value(first, source))
        .and_then(|value| {
            value
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_default()
}

fn is_exported(name: &str) -> bool {
    !name.rsplit('.').next().unwrap_or(name).starts_with('_')
}

fn definition(node: Node, name: String, source: &str, path: &str) -> SymbolFact {
    let body = node.child_by_field_name("body");
    // 본문 앞의 `:` 까지가 선언이다(매개변수의 `:` 는 더 안쪽 노드에 있다).
    let head_end = children(node)
        .into_iter()
        .find(|child| child.kind() == ":")
        .or(body)
        .map(|end| end.start_byte())
        .unwrap_or(node.end_byte());
    let parent = name.rsplit_once('.').map(|(class, _)| class.to_string());
    let kind = match (node.kind(), &parent) {
        ("class_definition", _) => SymbolKind::Class,
        (_, Some(_)) => SymbolKind::Method,
        _ => SymbolKind::Function,
    };
    SymbolFact {
        file: path.to_string(),
        signature: shorten(&source[node.start_byte()..head_end], SIGNATURE_MAX_CHARS),
        kind,
        line: line(node),
        end_line: end_line(node),
        doc: docstring(body, source),
        exported: is_exported(&name),
        parent: parent.unwrap_or_default(),
        unresolved_calls: Vec::new(),
        name,
    }
}

fn is_constant_name(name: &str) -> bool {
    name.chars().any(char::is_uppercase)
        && name
            .chars()
            .all(|ch| ch.is_uppercase() || ch.is_ascii_digit() || ch == '_')
}

/// 모듈 수준 `NAME = …`.
fn constant(statement: Node, source: &str, path: &str) -> Option<SymbolFact> {
    let assignment = statement
        .named_child(0)
        .filter(|a| a.kind() == "assignment")?;
    let left = assignment
        .child_by_field_name("left")
        .filter(|left| left.kind() == "identifier")?;
    let name = text(left, source);
    if !is_constant_name(name) {
        return None;
    }
    let signature = match assignment.child_by_field_name("right") {
        Some(right) => format!(
            "{name} = {}",
            shorten(text(right, source), CONSTANT_VALUE_CHARS)
        ),
        None => name.to_string(),
    };
    Some(SymbolFact {
        file: path.to_string(),
        name: name.to_string(),
        kind: SymbolKind::Constant,
        signature,
        line: line(statement),
        end_line: end_line(statement),
        doc: String::new(),
        exported: is_exported(name),
        parent: String::new(),
        unresolved_calls: Vec::new(),
    })
}

/// `class S(Base, mod.Other)` 의 부모들. 키워드 인자(`metaclass=`)는 뺀다.
fn bases(class: Node, name: &str, source: &str) -> Vec<ClassBase> {
    class
        .child_by_field_name("superclasses")
        .map(named_children)
        .unwrap_or_default()
        .into_iter()
        .filter(|base| matches!(base.kind(), "identifier" | "attribute"))
        .map(|base| ClassBase {
            class: name.to_string(),
            base: text(base, source).to_string(),
        })
        .collect()
}

fn declare(node: Node, source: &str, out: &mut FileScope) {
    match node.kind() {
        "decorated_definition" => {
            if let Some(inner) = node.child_by_field_name("definition") {
                declare(inner, source, out);
            }
        }
        _ if is_conditional(node) => {
            for inner in named_children(node) {
                declare(inner, source, out);
            }
        }
        "expression_statement" if holder(node).is_some_and(|p| p.kind() == "module") => {
            out.symbols.extend(constant(node, source, &out.path));
        }
        "function_definition" | "class_definition" => {
            let Some(name) = symbol_name(node, source) else {
                return;
            };
            if node.kind() == "class_definition" {
                out.bases.extend(bases(node, &name, source));
            }
            out.symbols.push(definition(node, name, source, &out.path));
            if node.kind() == "class_definition" {
                for member in node
                    .child_by_field_name("body")
                    .map(named_children)
                    .unwrap_or_default()
                {
                    declare(member, source, out);
                }
            }
        }
        _ => {}
    }
}

// ---- 수신자 타입 ----

/// 타입 표기에서 클래스 이름: `Cls`, `mod.Cls`, `Optional[Cls]`, `Cls | None`, `Cls | null`, `"Cls"`.
pub(super) fn annotated_class(raw: &str) -> Option<String> {
    let bare = raw.trim().trim_matches(['"', '\'']).trim();
    let inner = bare
        .strip_prefix("Optional[")
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(bare);
    let mut names = inner
        .split('|')
        .map(str::trim)
        .filter(|name| !NULLISH.contains(name));
    let only = names.next().filter(|_| names.next().is_none())?;
    let is_name = !only.is_empty()
        && only
            .chars()
            .all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '.');
    is_name.then(|| only.to_string())
}

/// `x` 또는 `self.x`.
fn receiver_text<'a>(node: Node, source: &'a str) -> Option<&'a str> {
    let is_receiver = match node.kind() {
        "identifier" => true,
        "attribute" => node
            .child_by_field_name("object")
            .is_some_and(|object| SELF_NAMES.contains(&text(object, source))),
        _ => false,
    };
    is_receiver.then(|| text(node, source))
}

#[derive(Default)]
pub(super) struct Receivers {
    /// (수신자, 클래스)
    pub typed: Vec<(String, String)>,
    /// (수신자, 다른 수신자): `self.x = x`
    pub aliases: Vec<(String, String)>,
}

/// 수신자 표의 키. `self.x` 는 클래스 안 어디서나 같고, 그 밖의 이름은 감싸는 심볼 안에서만 통한다.
pub(super) fn receiver_key(scope: &str, receiver: &str) -> String {
    let is_own = OWN_PREFIXES.iter().any(|own| receiver.starts_with(own));
    let scope = match scope.rsplit_once('.') {
        Some((class, _)) if is_own => class,
        _ => scope,
    };
    format!("{scope}|{receiver}")
}

/// 심볼 `from` 안에서 본 수신자의 클래스. 없으면 모듈 수준에서 정해진 것을 본다.
pub(super) fn receiver_class<'a>(
    receivers: &'a HashMap<String, String>,
    from: &str,
    receiver: &str,
) -> Option<&'a String> {
    receivers
        .get(&receiver_key(from, receiver))
        .or_else(|| receivers.get(&receiver_key("", receiver)))
}

fn collect_receivers(node: Node, source: &str, scope: &str, out: &mut Receivers) {
    let key = |receiver: &str| receiver_key(scope, receiver);
    let field = |name| node.child_by_field_name(name);
    let class_of =
        |annotation: Option<Node>| annotation.and_then(|t| annotated_class(text(t, source)));
    match node.kind() {
        "assignment" => {
            if let Some(receiver) = field("left").and_then(|left| receiver_text(left, source)) {
                let constructed = field("right")
                    .filter(|right| right.kind() == "call")
                    .and_then(|call| call.child_by_field_name("function"))
                    .filter(|callee| matches!(callee.kind(), "identifier" | "attribute"))
                    .map(|callee| text(callee, source).to_string());
                if let Some(class) = class_of(field("type")).or(constructed) {
                    out.typed.push((key(receiver), class));
                } else if let Some(other) = field("right").and_then(|r| receiver_text(r, source)) {
                    out.aliases.push((key(receiver), key(other)));
                }
            }
        }
        "typed_parameter" | "typed_default_parameter" => {
            let name = field("name")
                .or_else(|| node.named_child(0))
                .filter(|name| name.kind() == "identifier");
            if let (Some(name), Some(class)) = (name, class_of(field("type"))) {
                out.typed.push((key(text(name, source)), class));
            }
        }
        _ => {}
    }
    let owned = symbol_name(node, source);
    let inner = owned.as_deref().unwrap_or(scope);
    for child in children(node) {
        collect_receivers(child, source, inner, out);
    }
}

/// 클래스가 하나로 정해지는 수신자만.
fn unambiguous(pairs: &[(String, String)]) -> HashMap<String, String> {
    let mut classes: HashMap<&str, BTreeSet<&str>> = HashMap::new();
    for (receiver, class) in pairs {
        classes.entry(receiver).or_default().insert(class);
    }
    classes
        .into_iter()
        .filter(|(_, classes)| classes.len() == 1)
        .filter_map(|(receiver, classes)| {
            Some((receiver.to_string(), classes.first()?.to_string()))
        })
        .collect()
}

/// `receiver_key` → 클래스 이름.
fn receiver_types(root: Node, source: &str) -> HashMap<String, String> {
    let mut found = Receivers::default();
    collect_receivers(root, source, "", &mut found);
    receiver_map(&found)
}

/// 모은 수신자에서 클래스가 하나로 정해지는 것만 남긴다.
pub(super) fn receiver_map(found: &Receivers) -> HashMap<String, String> {
    let direct = unambiguous(&found.typed);
    let aliased = found
        .aliases
        .iter()
        .filter_map(|(receiver, other)| Some((receiver.clone(), direct.get(other)?.clone())));
    let all: Vec<(String, String)> = found.typed.iter().cloned().chain(aliased).collect();
    unambiguous(&all)
}

// ---- 참조 ----

struct Walk<'a> {
    source: &'a str,
    receivers: HashMap<String, String>,
}

pub(super) fn is_field(parent: Node, name: &str, node: Node) -> bool {
    parent
        .child_by_field_name(name)
        .is_some_and(|child| child.id() == node.id())
}

/// 식별자가 값을 읽는 자리인가(선언·대입 왼쪽·매개변수 이름·속성 이름이 아닌가).
fn is_read(node: Node) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    match parent.kind() {
        "function_definition"
        | "class_definition"
        | "keyword_argument"
        | "default_parameter"
        | "typed_default_parameter"
        | "named_expression" => !is_field(parent, "name", node),
        "attribute" => !is_field(parent, "attribute", node),
        "assignment" | "augmented_assignment" | "for_statement" | "for_in_clause" => {
            !is_field(parent, "left", node)
        }
        "parameters"
        | "lambda_parameters"
        | "typed_parameter"
        | "list_splat_pattern"
        | "dictionary_splat_pattern"
        | "pattern_list"
        | "tuple_pattern"
        | "as_pattern_target"
        | "global_statement"
        | "nonlocal_statement"
        | "dotted_name"
        | "aliased_import" => false,
        _ => true,
    }
}

/// `Cls(...)` 이면 `Cls`.
fn constructed_class(object: Node, source: &str) -> Option<String> {
    if object.kind() != "call" {
        return None;
    }
    object
        .child_by_field_name("function")
        .filter(|callee| matches!(callee.kind(), "identifier" | "attribute"))
        .map(|callee| text(callee, source).to_string())
}

fn attribute(node: Node, walk: &Walk, from: &str, out: &mut Vec<RawRef>) {
    let (Some(object), Some(property)) = (
        node.child_by_field_name("object"),
        node.child_by_field_name("attribute"),
    ) else {
        return;
    };
    let name = text(property, walk.source).to_string();
    let receiver = text(object, walk.source);
    let is_call = node
        .parent()
        .is_some_and(|parent| parent.kind() == "call" && is_field(parent, "function", node));
    let is_simple = object.kind() == "identifier";
    let typed = receiver_class(&walk.receivers, from, receiver);
    let kind = match typed {
        Some(class) if is_call => Some(RefKind::Typed {
            class: class.clone(),
            name,
        }),
        // 호출이 아니면(`register(svc.get_me)`, `svc.name`) 그 클래스의 멤버를 읽은 것이다.
        Some(class) => Some(RefKind::Member {
            object: class.clone(),
            name,
            is_call: false,
        }),
        None if is_simple && SELF_NAMES.contains(&receiver) => {
            Some(RefKind::SelfMember { name, is_call })
        }
        None if is_simple => Some(RefKind::Member {
            object: receiver.to_string(),
            name,
            is_call,
        }),
        // `import a.b` 뒤의 `a.b.f`, `a.b.CONST` 는 호출이 아니어도 본다.
        None if !is_call && object.kind() != "attribute" => None,
        None => Some(match constructed_class(object, walk.source) {
            Some(class) => RefKind::Typed { class, name },
            None => RefKind::Member {
                object: receiver.to_string(),
                name,
                is_call,
            },
        }),
    };
    out.extend(kind.map(|kind| RawRef {
        from: from.to_string(),
        line: line(node),
        kind,
    }));
    // 수신자 이름 자체는 참조로 세지 않는다(`mod.f` 의 `mod` 를 따로 세면 통째 사용으로 보인다).
    if !is_simple && typed.is_none() {
        references(object, walk, from, out);
    }
}

fn references(node: Node, walk: &Walk, from: &str, out: &mut Vec<RawRef>) {
    match node.kind() {
        "import_statement" | "import_from_statement" | "future_import_statement" => return,
        "attribute" => return attribute(node, walk, from, out),
        "identifier" => {
            if is_read(node) {
                out.push(RawRef {
                    from: from.to_string(),
                    line: line(node),
                    kind: RefKind::Name(text(node, walk.source).to_string()),
                });
            }
            return;
        }
        _ => {}
    }
    let owned = symbol_name(node, walk.source);
    let inner = owned.as_deref().unwrap_or(from);
    // 부모 클래스는 `EXTENDS` 로 나간다.
    let skipped = node.child_by_field_name("superclasses").map(|n| n.id());
    for child in children(node) {
        if Some(child.id()) != skipped {
            references(child, walk, inner, out);
        }
    }
}

/// 파일 하나의 심볼·상속·아직 안 풀린 참조. import 로 묶인 이름은 부르는 쪽이 채운다.
pub(super) fn scope(root: Node, source: &str, path: &str) -> FileScope {
    let mut out = FileScope {
        path: path.to_string(),
        ..FileScope::default()
    };
    for statement in named_children(root) {
        declare(statement, source, &mut out);
    }
    let walk = Walk {
        source,
        receivers: receiver_types(root, source),
    };
    let mut refs = Vec::new();
    references(root, &walk, "", &mut refs);
    FileScope { refs, ..out }
}
