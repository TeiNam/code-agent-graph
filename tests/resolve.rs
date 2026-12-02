use real_graph::extract::resolve::{
    resolve, Binding, ClassBase, FileScope, RawRef, RefKind, Resolved,
};
use real_graph::model::{LinkKind, SymbolFact, SymbolKind};
use std::collections::HashMap;
use SymbolKind::{Class, Function, Method};

fn sym(file: &str, name: &str, kind: SymbolKind) -> SymbolFact {
    let parent = match (kind, name.rsplit_once('.')) {
        (Method, Some((class, _))) => class.to_string(),
        _ => String::new(),
    };
    SymbolFact {
        file: file.to_string(),
        name: name.to_string(),
        kind,
        signature: String::new(),
        line: 1,
        end_line: 1,
        doc: String::new(),
        exported: true,
        parent,
        unresolved_calls: Vec::new(),
    }
}

fn raw(from: &str, kind: RefKind) -> RawRef {
    RawRef {
        from: from.to_string(),
        line: 1,
        kind,
    }
}

fn name_ref(from: &str, name: &str) -> RawRef {
    raw(from, RefKind::Name(name.to_string()))
}

fn member_ref(from: &str, object: &str, name: &str, is_call: bool) -> RawRef {
    let (object, name) = (object.to_string(), name.to_string());
    raw(
        from,
        RefKind::Member {
            object,
            name,
            is_call,
        },
    )
}

fn sym_binding(file: &str, name: &str) -> Binding {
    Binding::Symbol {
        file: file.to_string(),
        name: name.to_string(),
    }
}

fn module(file: &str) -> Binding {
    Binding::Module {
        file: file.to_string(),
    }
}

fn bind(pairs: &[(&str, Binding)]) -> HashMap<String, Binding> {
    pairs
        .iter()
        .map(|(local, binding)| (local.to_string(), binding.clone()))
        .collect()
}

fn a_with_f() -> FileScope {
    FileScope {
        path: "a.py".into(),
        symbols: vec![sym("a.py", "f", Function)],
        ..Default::default()
    }
}

/// 함수 `function` 하나를 가진 파일.
fn scope_with(
    path: &str,
    function: &str,
    bindings: &[(&str, Binding)],
    refs: Vec<RawRef>,
) -> FileScope {
    FileScope {
        path: path.into(),
        symbols: vec![sym(path, function, Function)],
        bindings: bind(bindings),
        refs,
        ..Default::default()
    }
}

fn links(r: &Resolved, kind: LinkKind) -> Vec<String> {
    let mut found: Vec<String> = r
        .links
        .iter()
        .filter(|link| link.kind == kind)
        .map(|l| format!("{}::{} -> {}::{}", l.file, l.from, l.to_file, l.to))
        .collect();
    found.sort();
    found
}

fn uses(r: &Resolved) -> Vec<String> {
    links(r, LinkKind::Uses)
}

#[test]
fn same_file_imported_and_reexported_names_resolve() {
    let r = resolve(vec![
        FileScope {
            path: "a.py".into(),
            symbols: vec![sym("a.py", "f", Function), sym("a.py", "g", Function)],
            refs: vec![name_ref("g", "f")],
            ..Default::default()
        },
        FileScope {
            path: "barrel.py".into(),
            star_sources: vec!["a.py".into()],
            ..Default::default()
        },
        FileScope {
            path: "b.py".into(),
            symbols: vec![sym("b.py", "h", Function)],
            bindings: bind(&[
                ("f", sym_binding("barrel.py", "f")),
                ("g2", sym_binding("a.py", "g")),
            ]),
            refs: vec![
                name_ref("h", "f"),
                name_ref("h", "g2"),
                name_ref("", "f"),
                name_ref("h", "print"),
            ],
            ..Default::default()
        },
    ]);
    assert_eq!(
        uses(&r),
        [
            "a.py::g -> a.py::f",
            "b.py:: -> a.py::f",
            "b.py::h -> a.py::f",
            "b.py::h -> a.py::g"
        ]
    );
    assert_eq!(
        r.star_reexports,
        [("barrel.py".to_string(), "a.py".to_string())]
    );
}

#[test]
fn module_member_resolves_and_bare_module_use_is_opaque() {
    let r = resolve(vec![
        a_with_f(),
        scope_with(
            "b.py",
            "h",
            &[("a", module("a.py"))],
            vec![member_ref("h", "a", "f", true)],
        ),
        scope_with(
            "c.py",
            "h",
            &[("a", module("a.py"))],
            vec![name_ref("h", "a")],
        ),
        FileScope {
            path: "d.py".into(),
            dynamic_imports: vec!["a.py".into()],
            ..Default::default()
        },
    ]);
    assert_eq!(uses(&r), ["b.py::h -> a.py::f"]);
    assert_eq!(
        r.opaque_imports,
        [
            ("c.py".to_string(), "a.py".to_string()),
            ("d.py".to_string(), "a.py".to_string())
        ]
    );
}

fn inheritance_fixture() -> Vec<FileScope> {
    let base = FileScope {
        path: "base.py".into(),
        symbols: vec![
            sym("base.py", "Base", Class),
            sym("base.py", "Base.ping", Method),
            sym("base.py", "Base.save", Method),
        ],
        ..Default::default()
    };
    let typed = RefKind::Typed {
        class: "Base".into(),
        name: "ping".into(),
    };
    let child = FileScope {
        path: "s.py".into(),
        symbols: vec![
            sym("s.py", "S", Class),
            sym("s.py", "S.run", Method),
            sym("s.py", "S.save", Method),
        ],
        bindings: bind(&[("Base", sym_binding("base.py", "Base"))]),
        bases: vec![ClassBase {
            class: "S".into(),
            base: "Base".into(),
        }],
        refs: vec![
            raw(
                "S.run",
                RefKind::SelfMember {
                    name: "ping".into(),
                },
            ),
            raw(
                "S.run",
                RefKind::SelfMember {
                    name: "save".into(),
                },
            ),
            raw(
                "S.run",
                RefKind::SelfMember {
                    name: "attr".into(),
                },
            ),
            name_ref("S.run", "Base"),
            raw("S.run", typed),
        ],
        ..Default::default()
    };
    vec![base, child]
}

#[test]
fn self_inherited_class_and_typed_receivers_resolve() {
    let r = resolve(inheritance_fixture());
    assert_eq!(
        uses(&r),
        [
            "s.py::S.run -> base.py::Base",
            "s.py::S.run -> base.py::Base.ping",
            "s.py::S.run -> s.py::S.save"
        ]
    );
    assert_eq!(links(&r, LinkKind::Extends), ["s.py::S -> base.py::Base"]);
    assert_eq!(
        links(&r, LinkKind::Overrides),
        ["s.py::S.save -> base.py::Base.save"]
    );
}

#[test]
fn class_name_receiver_resolves_to_its_method() {
    let mut scopes = inheritance_fixture();
    scopes.push(scope_with(
        "u.py",
        "h",
        &[("S", sym_binding("s.py", "S"))],
        vec![member_ref("h", "S", "ping", true)],
    ));
    let r = resolve(scopes);
    assert!(uses(&r).contains(&"u.py::h -> base.py::Base.ping".to_string()));
}

#[test]
fn unknown_receiver_call_is_recorded_by_name() {
    let r = resolve(vec![scope_with(
        "b.py",
        "h",
        &[],
        vec![
            member_ref("h", "repo", "save", true),
            member_ref("h", "repo", "save", true),
            member_ref("h", "repo", "name", false),
            member_ref("h", "cache", "get", true),
            member_ref("", "top", "run", true),
        ],
    )]);
    assert!(r.links.is_empty());
    assert_eq!(r.symbols[0].unresolved_calls, ["save", "get"]);
}

#[test]
fn cycles_terminate() {
    let x = FileScope {
        path: "x.ts".into(),
        symbols: vec![sym("x.ts", "A", Class), sym("x.ts", "A.m", Method)],
        star_sources: vec!["y.ts".into()],
        bindings: bind(&[("B", sym_binding("y.ts", "B"))]),
        bases: vec![ClassBase {
            class: "A".into(),
            base: "B".into(),
        }],
        refs: vec![
            name_ref("A.m", "zzz"),
            raw(
                "A.m",
                RefKind::SelfMember {
                    name: "nosuch".into(),
                },
            ),
        ],
        ..Default::default()
    };
    let y = FileScope {
        path: "y.ts".into(),
        symbols: vec![sym("y.ts", "B", Class)],
        star_sources: vec!["x.ts".into()],
        bindings: bind(&[("A", sym_binding("x.ts", "A"))]),
        bases: vec![ClassBase {
            class: "B".into(),
            base: "A".into(),
        }],
        ..Default::default()
    };
    let r = resolve(vec![x, y]);
    assert!(uses(&r).is_empty());
}
