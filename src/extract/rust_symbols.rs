//! Rust 심볼 선언과 수신자 타입.
//!
//! 무엇을 심볼로 보는지는 codegraph(MIT, `codegraph-kernel/src/rustlang.rs`)의 규칙을 참조했다.
//! 코드는 옮기지 않았다.

use super::python_symbols::{end_line, receiver_key, shorten, Receivers};
use super::resolve::{ClassBase, FileScope};
use super::tree::{children, line, named_children, text};
use crate::model::{EndpointFact, SymbolFact, SymbolKind, SIGNATURE_MAX_CHARS, TAURI_METHOD};
use std::collections::HashMap;
use tree_sitter::Node;

/// 상수 시그니처에 싣는 값의 글자 수.
const CONSTANT_VALUE_CHARS: usize = 60;
/// `x.m()` 이 안쪽 타입의 메서드로 가는 포장 타입.
const DEREF_WRAPPERS: [&str; 3] = ["Box", "Arc", "Rc"];
const SELF_TYPE: &str = "Self";
/// 포장을 벗겨 얻은 타입 이름 앞에 붙이는 표시(`Arc<S>` → `*S`). 포장 자신의 메서드와 구분한다.
pub(super) const WRAPPED: char = '*';

/// 파일 하나에서 선언된 것.
pub(super) struct Declared {
    /// `symbols`, `bases` 만 채워져 있다.
    pub scope: FileScope,
    /// 심볼을 시작하는 노드의 id → 심볼 이름.
    pub owners: HashMap<usize, String>,
    /// 파일 안 `mod x { … }` 에 든 심볼의 (짧은 이름, 전체 이름).
    pub nested: Vec<(String, String)>,
    /// `#[tauri::command]` 가 붙은 함수. 프론트엔드의 `invoke("이름")` 과 짝지어진다.
    pub commands: Vec<EndpointFact>,
}

/// 타입 표기에서 타입 이름. `unwrap` 이면 `&`, `Box<…>` 같은 포장을 벗긴다.
pub(super) fn type_name(node: Node, source: &str, unwrap: bool) -> Option<String> {
    let field = |name| node.child_by_field_name(name);
    match node.kind() {
        "type_identifier" => Some(text(node, source).to_string()),
        // 경로로 적은 타입(`std::vec::Vec`)은 이 파일에서 보이는 같은 이름과 다른 것일 수 있다.
        "scoped_type_identifier" if !unwrap => {
            field("name").map(|name| text(name, source).to_string())
        }
        "reference_type" if unwrap => type_name(field("type")?, source, unwrap),
        "dynamic_type" | "abstract_type" if unwrap => type_name(field("trait")?, source, unwrap),
        "generic_type" => {
            let name = type_name(field("type")?, source, unwrap)?;
            if !unwrap || !DEREF_WRAPPERS.contains(&name.as_str()) {
                return Some(name);
            }
            let inner = field("type_arguments").and_then(|arguments| arguments.named_child(0))?;
            type_name(inner, source, unwrap).map(|inner| format!("{WRAPPED}{inner}"))
        }
        _ => None,
    }
}

/// 부모로 적는 이름: `Display`, `fmt.Display`, `crate::base.Tr`(해석기는 `모듈.이름` 을 안다).
fn base_name(node: Node, source: &str) -> Option<String> {
    let inner = match node.kind() {
        "generic_type" => node.child_by_field_name("type")?,
        _ => node,
    };
    match inner.kind() {
        "type_identifier" => Some(text(inner, source).to_string()),
        "scoped_type_identifier" => {
            let path = text(inner.child_by_field_name("path")?, source);
            let name = text(inner.child_by_field_name("name")?, source);
            Some(format!("{path}.{name}"))
        }
        _ => None,
    }
}

/// 바로 위 `///` 의 첫 줄.
fn doc(node: Node, source: &str) -> String {
    let mut first = String::new();
    let mut previous = node.prev_sibling();
    while let Some(above) = previous {
        let raw = text(above, source);
        match above.kind() {
            "attribute_item" => {}
            "line_comment" if raw.starts_with("///") => {
                let content = raw.trim_start_matches('/').trim();
                if !content.is_empty() {
                    first = content.to_string();
                }
            }
            _ => break,
        }
        previous = above.prev_sibling();
    }
    first
}

fn signature(node: Node, source: &str) -> String {
    let start = node.start_byte();
    if let Some(value) = node.child_by_field_name("value") {
        let head = &source[start..value.start_byte()];
        let value = shorten(text(value, source), CONSTANT_VALUE_CHARS);
        return shorten(&format!("{head}{value}"), SIGNATURE_MAX_CHARS);
    }
    let end = node
        .child_by_field_name("body")
        .map(|body| body.start_byte())
        .unwrap_or(node.end_byte());
    // 여러 줄로 적은 매개변수 목록(`f(\n a,\n)`)을 한 줄 모양으로 돌린다.
    let flat = shorten(source[start..end].trim_end_matches(';'), usize::MAX)
        .replace("( ", "(")
        .replace(", )", ")");
    shorten(&flat, SIGNATURE_MAX_CHARS)
}

/// 바로 위 속성에 `tauri::command` 가 있나.
fn is_tauri_command(node: Node, source: &str) -> bool {
    let mut previous = node.prev_sibling();
    while let Some(above) = previous {
        match above.kind() {
            "attribute_item" if text(above, source).contains("tauri::command") => return true,
            "attribute_item" | "line_comment" => {}
            _ => return false,
        }
        previous = above.prev_sibling();
    }
    false
}

fn is_public(node: Node) -> bool {
    children(node)
        .iter()
        .any(|child| child.kind() == "visibility_modifier")
}

struct Builder<'a> {
    source: &'a str,
    out: Declared,
}

impl Builder<'_> {
    fn name_of(&self, node: Node) -> Option<String> {
        node.child_by_field_name("name")
            .map(|name| text(name, self.source).to_string())
    }

    fn add(&mut self, node: Node, name: String, kind: SymbolKind, parent: &str, exported: bool) {
        self.out.owners.insert(node.id(), name.clone());
        if kind == SymbolKind::Function && is_tauri_command(node, self.source) {
            let command = name.rsplit('.').next().unwrap_or(&name).to_string();
            self.out.commands.push(EndpointFact {
                method: TAURI_METHOD.to_string(),
                path: command,
                handler: name.clone(),
                file: self.out.scope.path.clone(),
                line: line(node),
            });
        }
        self.out.scope.symbols.push(SymbolFact {
            file: self.out.scope.path.clone(),
            kind,
            signature: signature(node, self.source),
            line: line(node),
            end_line: end_line(node),
            doc: doc(node, self.source),
            exported,
            parent: parent.to_string(),
            unresolved_calls: Vec::new(),
            name,
        });
    }

    /// `impl`·`trait` 본문의 메서드.
    fn members(&mut self, body: Option<Node>, owner: &str, always_exported: bool) {
        for member in body.map(named_children).unwrap_or_default() {
            if !matches!(member.kind(), "function_item" | "function_signature_item") {
                continue;
            }
            if let Some(name) = self.name_of(member) {
                let exported = always_exported || is_public(member);
                let name = format!("{owner}.{name}");
                self.add(member, name, SymbolKind::Method, owner, exported);
            }
        }
    }

    fn implementation(&mut self, node: Node, prefix: &str) {
        let field = |name| node.child_by_field_name(name);
        let Some(target) = field("type").and_then(|t| type_name(t, self.source, false)) else {
            return;
        };
        let owner = format!("{prefix}{target}");
        let base = field("trait").and_then(|t| base_name(t, self.source));
        let is_trait_impl = base.is_some();
        self.out.scope.bases.extend(base.map(|base| ClassBase {
            class: owner.clone(),
            base,
        }));
        self.members(field("body"), &owner, is_trait_impl);
    }

    /// 모듈 수준 선언 하나. `prefix` 는 감싸는 파일 안 모듈(`tests.`).
    fn item(&mut self, node: Node, prefix: &str) {
        let kind = match node.kind() {
            "function_item" => SymbolKind::Function,
            "struct_item" | "union_item" => SymbolKind::Class,
            "enum_item" => SymbolKind::Enum,
            "trait_item" => SymbolKind::Interface,
            "type_item" => SymbolKind::TypeAlias,
            "const_item" | "static_item" => SymbolKind::Constant,
            "impl_item" => return self.implementation(node, prefix),
            "mod_item" => {
                if let Some(name) = self.name_of(node) {
                    let inner = format!("{prefix}{name}.");
                    let body = node.child_by_field_name("body");
                    for child in body.map(named_children).unwrap_or_default() {
                        self.item(child, &inner);
                    }
                }
                return;
            }
            _ => return,
        };
        let Some(short) = self.name_of(node) else {
            return;
        };
        let name = format!("{prefix}{short}");
        if !prefix.is_empty() {
            self.out.nested.push((short, name.clone()));
        }
        self.add(node, name.clone(), kind, "", is_public(node));
        if kind == SymbolKind::Interface {
            let bounds = node
                .child_by_field_name("bounds")
                .map(named_children)
                .unwrap_or_default();
            self.out.scope.bases.extend(
                bounds
                    .into_iter()
                    .filter_map(|bound| base_name(bound, self.source))
                    .map(|base| ClassBase {
                        class: name.clone(),
                        base,
                    }),
            );
            self.members(node.child_by_field_name("body"), &name, true);
        }
    }
}

pub(super) fn declare(root: Node, source: &str, path: &str) -> Declared {
    let mut builder = Builder {
        source,
        out: Declared {
            scope: FileScope {
                path: path.to_string(),
                ..FileScope::default()
            },
            owners: HashMap::new(),
            nested: Vec::new(),
            commands: Vec::new(),
        },
    };
    for statement in named_children(root) {
        builder.item(statement, "");
    }
    builder.out
}

// ---- 수신자 타입 ----

/// `Self` 는 감싸는 타입 이름으로 바꾼다.
fn own_type(class: String, scope: &str) -> String {
    match scope.rsplit_once('.') {
        Some((owner, _)) if class == SELF_TYPE => owner.to_string(),
        _ => class,
    }
}

/// `Type::f(…)`, `Type { … }` 로 만든 값의 타입. `?` 와 `.await` 는 벗긴다.
// shortcut: `Type::f()` 가 `Type` 을 돌려준다고 본다(`Result<Type>` 도), 틀린 연결이 보이면 반환 타입을 읽는다
fn constructed(value: Node, source: &str) -> Option<String> {
    match value.kind() {
        "try_expression" | "await_expression" => constructed(value.named_child(0)?, source),
        "struct_expression" => type_name(value.child_by_field_name("name")?, source, false),
        "call_expression" => {
            let callee = value
                .child_by_field_name("function")
                .filter(|callee| callee.kind() == "scoped_identifier")?;
            let owner = callee.child_by_field_name("path")?;
            let name = text(owner, source);
            let is_type = owner.kind() == "identifier" && name.starts_with(char::is_uppercase);
            is_type.then(|| name.to_string())
        }
        _ => None,
    }
}

pub(super) fn collect_receivers(
    node: Node,
    source: &str,
    owners: &HashMap<usize, String>,
    scope: &str,
    out: &mut Receivers,
) {
    let field = |name| node.child_by_field_name(name);
    let annotated = || field("type").and_then(|t| type_name(t, source, true));
    let variable = || field("pattern").filter(|pattern| pattern.kind() == "identifier");
    let found = match node.kind() {
        "parameter" => variable().zip(annotated()),
        "let_declaration" => variable().zip(
            annotated().or_else(|| field("value").and_then(|value| constructed(value, source))),
        ),
        // 구조체 필드는 그 타입의 메서드 어디서나 `self.필드` 로 보인다.
        "field_declaration" => field("name").zip(annotated()),
        _ => None,
    };
    if let Some((name, class)) = found {
        let receiver = match node.kind() {
            "field_declaration" => format!("{scope}|self.{}", text(name, source)),
            _ => receiver_key(scope, text(name, source)),
        };
        out.typed.push((receiver, own_type(class, scope)));
    }
    let inner = owners.get(&node.id()).map(String::as_str).unwrap_or(scope);
    for child in children(node) {
        collect_receivers(child, source, owners, inner, out);
    }
}
