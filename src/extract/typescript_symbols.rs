//! TypeScript·React 심볼과 참조 추출.
//!
//! 무엇을 심볼로 보는지와 React 컴포넌트·훅을 알아보는 규칙은 codegraph(MIT,
//! `codegraph-kernel/src/tsjs/`, `src/resolution/frameworks/react.ts`)를 참조했다. 코드는 옮기지 않았다.

use super::python_symbols::{
    annotated_class, end_line, is_field, receiver_class, receiver_key, receiver_map, shorten,
    Receivers,
};
use super::resolve::{ClassBase, FileScope, RawRef, RefKind};
use super::tree::{children, line, named_children, text};
use super::typescript_commonjs::{self as commonjs, export_assignment, ExportTarget};
use crate::model::{SymbolFact, SymbolKind, SIGNATURE_MAX_CHARS};
use std::collections::{BTreeSet, HashMap};
use tree_sitter::Node;

/// 상수 시그니처에 싣는 값의 글자 수.
const CONSTANT_VALUE_CHARS: usize = 60;
/// 컴포넌트를 감싸는 함수.
const COMPONENT_WRAPPERS: [&str; 4] = ["memo", "forwardRef", "React.memo", "React.forwardRef"];
const HOOK_PREFIX: &str = "use";

/// 파일 하나의 심볼·상속·참조와, 노드 → 그 노드를 감싸는 심볼 이름.
pub(super) struct Declared {
    pub scope: FileScope,
    /// 심볼을 시작하는 노드의 id → 심볼 이름.
    pub owners: HashMap<usize, String>,
}

struct Builder<'a> {
    source: &'a str,
    is_tsx: bool,
    exported_names: BTreeSet<String>,
    scope: FileScope,
    owners: HashMap<usize, String>,
}

fn starts_upper(name: &str) -> bool {
    name.chars().next().is_some_and(char::is_uppercase)
}

fn is_hook(name: &str) -> bool {
    name.strip_prefix(HOOK_PREFIX).is_some_and(starts_upper)
}

/// `/** … */` 의 첫 비어 있지 않은 줄.
fn doc(statement: Node, source: &str) -> String {
    statement
        .prev_sibling()
        .filter(|comment| comment.kind() == "comment")
        .map(|comment| text(comment, source))
        .and_then(|raw| raw.strip_prefix("/**")?.strip_suffix("*/"))
        .and_then(|body| {
            body.lines()
                .map(|line| line.trim().trim_start_matches('*').trim())
                .find(|line| !line.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_default()
}

/// 값이 함수면 그 함수 노드. `memo(…)`·`forwardRef(…)` 로 감싼 것은 안쪽 함수.
fn callable<'t>(value: Node<'t>, source: &str) -> Option<(Node<'t>, bool)> {
    match value.kind() {
        "arrow_function" | "function_expression" => Some((value, false)),
        "call_expression" => {
            let callee = value.child_by_field_name("function")?;
            if !COMPONENT_WRAPPERS.contains(&text(callee, source)) {
                return None;
            }
            let inner = named_children(value.child_by_field_name("arguments")?)
                .into_iter()
                .find_map(|argument| callable(argument, source))?;
            Some((inner.0, true))
        }
        _ => None,
    }
}

/// 함수 선언이 끝나고 본문이 시작하는 곳: `=>` 또는 본문.
fn head_end(function: Node) -> usize {
    children(function)
        .into_iter()
        .find(|child| child.kind() == "=>")
        .or(function.child_by_field_name("body"))
        .map(|end| end.start_byte())
        .unwrap_or(function.end_byte())
}

fn is_private(member: Node, name: &str, source: &str) -> bool {
    name.starts_with('#')
        || children(member).iter().any(|child| {
            child.kind() == "accessibility_modifier" && text(*child, source) == "private"
        })
}

/// `extends A`, `implements B, C<T>` 에 적힌 이름들.
fn bases(declaration: Node, class: &str, source: &str) -> Vec<ClassBase> {
    children(declaration)
        .into_iter()
        .flat_map(|child| match child.kind() {
            "class_heritage" => named_children(child),
            "extends_type_clause" => vec![child],
            _ => Vec::new(),
        })
        .flat_map(named_children)
        .filter(|base| base.kind() != "type_arguments")
        .map(|base| ClassBase {
            class: class.to_string(),
            base: text(base, source)
                .split('<')
                .next()
                .unwrap_or("")
                .trim()
                .to_string(),
        })
        .filter(|base| !base.base.is_empty())
        .collect()
}

impl Builder<'_> {
    fn callable_kind(&self, name: &str) -> SymbolKind {
        if is_hook(name) {
            SymbolKind::Hook
        } else if self.is_tsx && starts_upper(name) {
            SymbolKind::Component
        } else {
            SymbolKind::Function
        }
    }

    /// 심볼 하나를 적는다. `owner` 아래의 코드는 이 심볼의 것이다.
    fn add(
        &mut self,
        owner: Node,
        documented: Node,
        name: String,
        kind: SymbolKind,
        signature: &str,
        exported: bool,
    ) {
        self.owners.insert(owner.id(), name.clone());
        let parent = match kind {
            SymbolKind::Method => name.rsplit_once('.').map(|(class, _)| class.to_string()),
            _ => None,
        };
        self.scope.symbols.push(SymbolFact {
            file: self.scope.path.clone(),
            kind,
            signature: shorten(signature, SIGNATURE_MAX_CHARS),
            line: line(owner),
            end_line: end_line(owner),
            doc: doc(documented, self.source),
            exported: exported || self.exported_names.contains(&name),
            parent: parent.unwrap_or_default(),
            unresolved_calls: Vec::new(),
            name,
        });
    }

    fn slice(&self, from: usize, to: usize) -> &str {
        self.source.get(from..to.max(from)).unwrap_or("")
    }

    fn name_of(&self, node: Node) -> Option<String> {
        node.child_by_field_name("name")
            .map(|name| text(name, self.source).to_string())
    }

    /// 모듈 수준 문장 하나. `statement` 는 `export` 를 포함한 바깥 문장이다.
    fn declare(&mut self, node: Node, statement: Node, exported: bool) {
        let keyword = match node.kind() {
            "function_declaration" | "generator_function_declaration" => {
                let Some(name) = self.name_of(node) else {
                    return;
                };
                let signature = self.slice(node.start_byte(), head_end(node)).to_string();
                let kind = self.callable_kind(&name);
                return self.add(node, statement, name, kind, &signature, exported);
            }
            "class_declaration" | "abstract_class_declaration" => {
                return self.class(node, statement, exported)
            }
            "lexical_declaration" | "variable_declaration" => {
                return self.variables(node, statement, exported)
            }
            "expression_statement" => return self.exported_function(node),
            "interface_declaration" => ("interface", SymbolKind::Interface),
            "type_alias_declaration" => ("type", SymbolKind::TypeAlias),
            "enum_declaration" => ("enum", SymbolKind::Enum),
            _ => return,
        };
        let Some(name) = self.name_of(node) else {
            return;
        };
        if keyword.1 == SymbolKind::Interface {
            let found = bases(node, &name, self.source);
            self.scope.bases.extend(found);
        }
        let signature = format!("{} {name}", keyword.0);
        self.add(node, statement, name, keyword.1, &signature, exported);
    }

    /// `exports.f = (…) => …`, `module.exports.f = function (…) {…}`, `module.exports = function f(…) {…}`
    fn exported_function(&mut self, statement: Node) {
        let Some((target, assignment, value)) = export_assignment(statement, self.source) else {
            return;
        };
        // `module.exports = function work() {…}` 는 함수 자신의 이름으로 적는다.
        let name = match target {
            ExportTarget::Named(name) => Some(name),
            ExportTarget::Whole => self.name_of(value),
        };
        let function = callable(value, self.source).zip(name);
        if let Some(((function, _), name)) = function {
            let signature = self
                .slice(assignment.start_byte(), head_end(function))
                .to_string();
            let kind = self.callable_kind(&name);
            self.add(assignment, statement, name, kind, &signature, true);
        }
    }

    fn class(&mut self, node: Node, statement: Node, exported: bool) {
        let Some(name) = self.name_of(node) else {
            return;
        };
        let body = node.child_by_field_name("body");
        let end = body.map(|b| b.start_byte()).unwrap_or(node.end_byte());
        let signature = self.slice(node.start_byte(), end).to_string();
        let found = bases(node, &name, self.source);
        self.scope.bases.extend(found);
        self.add(
            node,
            statement,
            name.clone(),
            SymbolKind::Class,
            &signature,
            exported,
        );
        let is_exported = exported || self.exported_names.contains(&name);
        for member in body.map(named_children).unwrap_or_default() {
            let function = match member.kind() {
                "method_definition" => Some(member),
                // `handle = () => {…}` 같은 화살표 필드도 메서드로 본다.
                "public_field_definition" => member
                    .child_by_field_name("value")
                    .filter(|v| matches!(v.kind(), "arrow_function" | "function_expression")),
                _ => None,
            };
            let (Some(function), Some(own)) = (function, self.name_of(member)) else {
                continue;
            };
            let signature = self
                .slice(member.start_byte(), head_end(function))
                .to_string();
            let visible = is_exported && !is_private(member, &own, self.source);
            let full = format!("{name}.{own}");
            self.add(
                member,
                member,
                full,
                SymbolKind::Method,
                &signature,
                visible,
            );
        }
    }

    /// `const f = () => …`(함수), `export const X = …`(상수).
    fn variables(&mut self, node: Node, statement: Node, exported: bool) {
        let keyword = node
            .child(0)
            .map(|k| text(k, self.source))
            .unwrap_or("const");
        for declarator in named_children(node) {
            let name = declarator
                .child_by_field_name("name")
                .filter(|name| name.kind() == "identifier")
                .map(|name| text(name, self.source).to_string());
            let (Some(name), Some(value)) = (name, declarator.child_by_field_name("value")) else {
                continue;
            };
            let kind = self.callable_kind(&name);
            let function = callable(value, self.source)
                .filter(|(_, is_wrapped)| !is_wrapped || kind == SymbolKind::Component);
            let is_exported = exported || self.exported_names.contains(&name);
            if let Some((function, _)) = function {
                let head = self.slice(declarator.start_byte(), head_end(function));
                let signature = format!("{keyword} {head}");
                self.add(declarator, statement, name, kind, &signature, exported);
            } else if is_exported && keyword == "const" {
                let value = shorten(text(value, self.source), CONSTANT_VALUE_CHARS);
                let signature = format!("const {name} = {value}");
                self.add(
                    declarator,
                    statement,
                    name,
                    SymbolKind::Constant,
                    &signature,
                    true,
                );
            }
        }
    }
}

/// `export { a, b as c }`, `export default a`, `module.exports = { a }` 로 내보낸 이 파일의 이름.
fn exported_names(root: Node, source: &str) -> BTreeSet<String> {
    named_children(root)
        .into_iter()
        .filter(|s| s.kind() == "export_statement" && s.child_by_field_name("source").is_none())
        .flat_map(|statement| {
            let listed = children(statement)
                .into_iter()
                .filter(|c| c.kind() == "export_clause")
                .flat_map(named_children)
                .filter_map(|specifier| specifier.child_by_field_name("name"));
            let default = statement
                .child_by_field_name("value")
                .filter(|value| value.kind() == "identifier");
            listed.chain(default).collect::<Vec<_>>()
        })
        .map(|name| text(name, source).to_string())
        .chain(
            named_children(root)
                .into_iter()
                .flat_map(|statement| commonjs::exported_names(statement, source))
                .map(str::to_string),
        )
        .collect()
}

// ---- 수신자 타입 ----

/// `x` 또는 `this.x`.
fn receiver_text<'a>(node: Node, source: &'a str) -> Option<&'a str> {
    let is_receiver = match node.kind() {
        "identifier" => true,
        "member_expression" => node
            .child_by_field_name("object")
            .is_some_and(|object| object.kind() == "this"),
        _ => false,
    };
    is_receiver.then(|| text(node, source))
}

/// `new Cls(…)` 이면 `Cls`.
fn constructed_class(value: Node, source: &str) -> Option<String> {
    if value.kind() != "new_expression" {
        return None;
    }
    value
        .child_by_field_name("constructor")
        .filter(|c| matches!(c.kind(), "identifier" | "member_expression"))
        .map(|c| text(c, source).to_string())
}

fn collect_receivers(
    node: Node,
    source: &str,
    owners: &HashMap<usize, String>,
    scope: &str,
    out: &mut Receivers,
) {
    let key = |receiver: &str| receiver_key(scope, receiver);
    let field = |name| node.child_by_field_name(name);
    let class_of = |name| {
        field(name)
            .and_then(|t| annotated_class(text(t, source).trim_start_matches(':')))
            .or_else(|| field("value").and_then(|value| constructed_class(value, source)))
    };
    match node.kind() {
        "variable_declarator" => {
            let name = field("name").filter(|name| name.kind() == "identifier");
            if let (Some(name), Some(class)) = (name, class_of("type")) {
                out.typed.push((key(text(name, source)), class));
            }
        }
        "required_parameter" | "optional_parameter" => {
            let name = field("pattern").filter(|name| name.kind() == "identifier");
            if let (Some(name), Some(class)) = (name, class_of("type")) {
                let name = text(name, source);
                // `constructor(private repo: Repo)` 는 `this.repo` 도 만든다.
                let is_property = children(node)
                    .iter()
                    .any(|c| matches!(c.kind(), "accessibility_modifier" | "readonly"));
                if is_property {
                    out.typed
                        .push((key(&format!("this.{name}")), class.clone()));
                }
                out.typed.push((key(name), class));
            }
        }
        "public_field_definition" => {
            if let (Some(name), Some(class)) = (field("name"), class_of("type")) {
                out.typed
                    .push((key(&format!("this.{}", text(name, source))), class));
            }
        }
        "assignment_expression" => {
            let receiver = field("left").and_then(|left| receiver_text(left, source));
            if let (Some(receiver), Some(right)) = (receiver, field("right")) {
                if let Some(class) = constructed_class(right, source) {
                    out.typed.push((key(receiver), class));
                } else if let Some(other) = receiver_text(right, source) {
                    out.aliases.push((key(receiver), key(other)));
                }
            }
        }
        _ => {}
    }
    // 선언 자신(`const svc = new Svc()`)은 바깥 범위에, 그 아래는 이 심볼의 범위에 적는다.
    let inner = owners.get(&node.id()).map(String::as_str).unwrap_or(scope);
    for child in children(node) {
        collect_receivers(child, source, owners, inner, out);
    }
}

// ---- 참조 ----

struct Walk<'a> {
    source: &'a str,
    /// `receiver_key` → 클래스 이름
    receivers: HashMap<String, String>,
    owners: &'a HashMap<usize, String>,
}

/// 식별자가 값·타입을 읽는 자리인가(선언하는 이름·대입 왼쪽·매개변수가 아닌가).
fn is_read(node: Node) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    match parent.kind() {
        "variable_declarator"
        | "function_declaration"
        | "function_signature"
        | "generator_function_declaration"
        | "function_expression"
        | "class_declaration"
        | "abstract_class_declaration"
        | "class"
        | "interface_declaration"
        | "type_alias_declaration"
        | "enum_declaration"
        | "type_parameter" => !is_field(parent, "name", node),
        "required_parameter" | "optional_parameter" => !is_field(parent, "pattern", node),
        "arrow_function" | "catch_clause" => !is_field(parent, "parameter", node),
        "assignment_expression"
        | "for_in_statement"
        | "assignment_pattern"
        | "object_assignment_pattern" => !is_field(parent, "left", node),
        "pair_pattern" => !is_field(parent, "value", node),
        "array_pattern" | "object_pattern" | "rest_pattern" | "namespace_import"
        | "import_specifier" | "import_clause" | "export_specifier" | "labeled_statement" => false,
        _ => true,
    }
}

fn push(out: &mut Vec<RawRef>, node: Node, from: &str, kind: RefKind) {
    out.push(RawRef {
        from: from.to_string(),
        line: line(node),
        kind,
    });
}

fn member(node: Node, walk: &Walk, from: &str, out: &mut Vec<RawRef>) {
    let (Some(object), Some(property)) = (
        node.child_by_field_name("object"),
        node.child_by_field_name("property"),
    ) else {
        return;
    };
    let name = text(property, walk.source).to_string();
    let receiver = text(object, walk.source);
    // 문법이 `await c.get<T>(…)` 를 `(await c.get)<T>(…)` 로 묶는다.
    let callee = node
        .parent()
        .filter(|parent| parent.kind() == "await_expression")
        .unwrap_or(node);
    let is_call = callee
        .parent()
        .is_some_and(|call| call.kind() == "call_expression" && is_field(call, "function", callee));
    let typed = receiver_class(&walk.receivers, from, receiver);
    let is_simple = matches!(object.kind(), "identifier" | "this");
    let kind = match (typed, object.kind()) {
        (Some(class), _) if is_call => Some(RefKind::Typed {
            class: class.clone(),
            name,
        }),
        // 호출이 아니면(`cb(s.getMe)`, `s.name`) 그 클래스의 멤버를 읽은 것이다.
        (Some(class), _) => Some(RefKind::Member {
            object: class.clone(),
            name,
            is_call: false,
        }),
        (None, "this") => Some(RefKind::SelfMember { name, is_call }),
        (None, "identifier") => Some(RefKind::Member {
            object: receiver.to_string(),
            name,
            is_call,
        }),
        (None, _) if !is_call => None,
        (None, _) => Some(match constructed_class(object, walk.source) {
            Some(class) => RefKind::Typed { class, name },
            None => RefKind::Member {
                object: receiver.to_string(),
                name,
                is_call,
            },
        }),
    };
    if let Some(kind) = kind {
        push(out, node, from, kind);
    }
    // 수신자 이름 자체는 참조로 세지 않는다(`ns.f` 의 `ns` 를 따로 세면 통째 사용으로 보인다).
    if !is_simple && typed.is_none() {
        references(object, walk, from, out);
    }
}

fn references(node: Node, walk: &Walk, from: &str, out: &mut Vec<RawRef>) {
    let from = walk
        .owners
        .get(&node.id())
        .map(String::as_str)
        .unwrap_or(from);
    match node.kind() {
        // 부모 클래스는 `EXTENDS` 로 나간다.
        "import_statement" | "export_clause" | "class_heritage" | "extends_type_clause" => return,
        "export_statement" if node.child_by_field_name("source").is_some() => return,
        "expression_statement" if commonjs::is_name_list(node, walk.source) => return,
        "member_expression" => return member(node, walk, from, out),
        // `ns.Type`, `<ns.Foo />`
        "nested_type_identifier" | "nested_identifier" => {
            if let Some((object, name)) = text(node, walk.source).rsplit_once('.') {
                let (object, name) = (object.to_string(), name.to_string());
                let kind = RefKind::Member {
                    object,
                    name,
                    is_call: false,
                };
                push(out, node, from, kind);
            }
            return;
        }
        "identifier" | "type_identifier" | "shorthand_property_identifier" => {
            if is_read(node) {
                let name = text(node, walk.source).to_string();
                push(out, node, from, RefKind::Name(name));
            }
            return;
        }
        _ => {}
    }
    for child in children(node) {
        references(child, walk, from, out);
    }
}

fn has_jsx(node: Node) -> bool {
    node.kind().starts_with("jsx_") || children(node).into_iter().any(has_jsx)
}

/// PascalCase 함수를 컴포넌트로 볼 파일인가: `.tsx`·`.jsx`, 그리고 JSX 를 쓰는 `.js`.
fn is_component_file(root: Node, path: &str) -> bool {
    path.ends_with(".tsx") || path.ends_with(".jsx") || (path.ends_with(".js") && has_jsx(root))
}

/// 파일 하나의 심볼·상속·아직 안 풀린 참조. import 로 묶인 이름은 부르는 쪽이 채운다.
pub(super) fn scope(root: Node, source: &str, path: &str) -> Declared {
    let mut builder = Builder {
        source,
        is_tsx: is_component_file(root, path),
        exported_names: exported_names(root, source),
        scope: FileScope {
            path: path.to_string(),
            ..FileScope::default()
        },
        owners: HashMap::new(),
    };
    for statement in named_children(root) {
        match statement.kind() {
            "export_statement" => {
                if let Some(inner) = statement.child_by_field_name("declaration") {
                    builder.declare(inner, statement, true);
                }
            }
            _ => builder.declare(statement, statement, false),
        }
    }
    let mut found = Receivers::default();
    collect_receivers(root, source, &builder.owners, "", &mut found);
    let walk = Walk {
        source,
        receivers: receiver_map(&found),
        owners: &builder.owners,
    };
    let mut refs = Vec::new();
    references(root, &walk, "", &mut refs);
    Declared {
        scope: FileScope {
            refs,
            ..builder.scope
        },
        owners: builder.owners,
    }
}
