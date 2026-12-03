mod common;

use real_graph::extract::sql::{known_tables, read_schema};
use real_graph::extract::{rust, walk};
use real_graph::model::RepoFacts;

fn mini(files: &[(&str, &str)]) -> RepoFacts {
    let dir = common::tree(files);
    let listed = walk(dir.path()).unwrap();
    let (schema, _) = read_schema(dir.path(), &listed);
    rust::extract(dir.path(), &listed, &known_tables(&[&schema]))
}

fn link_lines(f: &RepoFacts, kind: &str, from: &str) -> Vec<String> {
    let mut found: Vec<String> = f
        .links
        .iter()
        .filter(|l| l.kind.as_str() == kind && format!("{}::{}", l.file, l.from) == from)
        .map(|l| format!("{}::{}", l.to_file, l.to))
        .collect();
    found.sort();
    found
}

fn calls(f: &RepoFacts, name: &str) -> Vec<String> {
    f.symbols
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("{name} 없음"))
        .unresolved_calls
        .clone()
}

const LIB: &str = "pub mod repo;\npub mod svc;\n";
const REPO: &str = "\
pub struct Repo;

impl Repo {
    pub fn new() -> Self {
        Repo
    }

    pub fn save(&self, id: u64) {}
}
";
const SVC: &str = "\
use crate::repo::Repo;

/// 최대 행 수.
pub const MAX_ROWS: usize = 100;

/// 보고서를 만든다.
///
/// 자세한 설명.
#[derive(Debug)]
pub struct Report {
    repo: Repo,
}

impl Report {
    pub fn new(repo: Repo) -> Self {
        Report { repo }
    }

    pub async fn build(&self, user_id: u64, cache: &Cache) -> usize {
        self.repo.save(user_id);
        self.ping();
        cache.get(user_id);
        helper(1)
    }

    fn ping(&self) {}
}

fn helper(n: usize) -> usize {
    n + MAX_ROWS
}

pub enum Kind { A, B }
pub trait Named { fn name(&self) -> String; }
pub type Rows = Vec<u64>;
";

fn app() -> RepoFacts {
    mini(&[
        ("src/lib.rs", LIB),
        ("src/repo.rs", REPO),
        ("src/svc.rs", SVC),
    ])
}

#[test]
fn rust_symbols_have_kind_signature_range_and_doc() {
    let f = app();
    let got: Vec<_> = f
        .symbols
        .iter()
        .filter(|s| s.file == "src/svc.rs")
        .map(|s| (s.name.as_str(), s.kind.as_str(), s.line, s.exported))
        .collect();
    assert_eq!(
        got,
        [
            ("MAX_ROWS", "constant", 4, true),
            ("Report", "class", 10, true),
            ("Report.new", "method", 15, true),
            ("Report.build", "method", 19, true),
            ("Report.ping", "method", 26, false),
            ("helper", "function", 29, false),
            ("Kind", "enum", 33, true),
            ("Named", "interface", 34, true),
            ("Named.name", "method", 34, true),
            ("Rows", "type_alias", 35, true),
        ]
    );
    let find = |name: &str| f.symbols.iter().find(|s| s.name == name).unwrap();
    let report = find("Report");
    assert_eq!(
        (
            report.signature.as_str(),
            report.doc.as_str(),
            report.end_line
        ),
        ("pub struct Report", "보고서를 만든다.", 12)
    );
    let build = find("Report.build");
    assert_eq!(
        (build.signature.as_str(), build.parent.as_str()),
        (
            "pub async fn build(&self, user_id: u64, cache: &Cache) -> usize",
            "Report"
        )
    );
    assert_eq!(
        find("MAX_ROWS").signature,
        "pub const MAX_ROWS: usize = 100"
    );
}

#[test]
fn rust_references_resolve_by_the_spec_rules() {
    let f = app();
    assert_eq!(
        link_lines(&f, "USES", "src/svc.rs::Report.build"),
        [
            "src/repo.rs::Repo.save",  // 구조체 필드의 타입
            "src/svc.rs::Report.ping", // self
            "src/svc.rs::helper",      // 같은 파일
        ]
    );
    assert_eq!(calls(&f, "Report.build"), ["get"]);
    assert_eq!(
        link_lines(&f, "USES", "src/svc.rs::Report.new"),
        ["src/repo.rs::Repo", "src/svc.rs::Report"]
    );
    assert_eq!(
        link_lines(&f, "USES", "src/svc.rs::Report"),
        ["src/repo.rs::Repo"]
    );
    assert_eq!(
        link_lines(&f, "USES", "src/svc.rs::helper"),
        ["src/svc.rs::MAX_ROWS"]
    );
    assert!(f
        .imports
        .contains(&("src/svc.rs".to_string(), "src/repo.rs".to_string())));
    // `mod x;` 선언만으로는 import 가 아니다.
    assert!(!f.imports.iter().any(|(from, _)| from == "src/lib.rs"));
}

#[test]
fn use_forms_paths_and_sibling_crates_resolve() {
    let f = mini(&[
        ("Cargo.toml", "[package]\nname = \"my-app\"\n"),
        ("src/lib.rs", "pub mod a;\npub mod b;\npub use a::f as exported;\n"),
        (
            "src/a/mod.rs",
            "pub mod deep;\npub fn f() {}\npub fn g() {}\npub struct T;\nimpl T { pub fn new() -> T { T } }\n",
        ),
        ("src/a/deep.rs", "pub fn d() {}\n"),
        (
            "src/b.rs",
            "use crate::a::{self, deep::d, g as h};\nuse super::a::T;\n\n\
             pub fn one() { a::f(); d(); h(); T::new(); }\n\
             pub fn two() { crate::a::deep::d(); crate::a::T::new(); std::fs::read(1); String::new(); }\n",
        ),
        (
            "tests/it.rs",
            "use my_app::a::*;\nuse my_app::exported;\n\n#[test]\nfn it() { f(); exported(); my_app::b::one(); }\n",
        ),
    ]);
    assert_eq!(
        link_lines(&f, "USES", "src/b.rs::one"),
        [
            "src/a/deep.rs::d",
            "src/a/mod.rs::T.new",
            "src/a/mod.rs::f",
            "src/a/mod.rs::g",
        ]
    );
    assert_eq!(
        link_lines(&f, "USES", "src/b.rs::two"),
        ["src/a/deep.rs::d", "src/a/mod.rs::T.new"]
    );
    // 경로로 적은 외부 호출(`String::new()`)은 이름으로도 남기지 않는다.
    assert!(calls(&f, "two").is_empty(), "{:?}", calls(&f, "two"));
    assert_eq!(
        link_lines(&f, "USES", "tests/it.rs::it"),
        ["src/a/mod.rs::f", "src/b.rs::one"]
    );
    assert!(f
        .star_reexports
        .contains(&("tests/it.rs".to_string(), "src/a/mod.rs".to_string())));
}

#[test]
fn trait_impls_extend_and_override() {
    let f = mini(&[(
        "src/lib.rs",
        "pub trait Shape: Named {\n    fn area(&self) -> f64;\n    fn describe(&self) -> String { self.label() }\n}\n\
         pub trait Named {}\n\
         pub struct Square;\n\
         impl Shape for Square {\n    fn area(&self) -> f64 { self.describe(); Self::side() }\n}\n\
         impl Square {\n    fn side() -> f64 { 1.0 }\n}\n",
    )]);
    assert_eq!(
        link_lines(&f, "EXTENDS", "src/lib.rs::Square"),
        ["src/lib.rs::Shape"]
    );
    assert_eq!(
        link_lines(&f, "EXTENDS", "src/lib.rs::Shape"),
        ["src/lib.rs::Named"]
    );
    assert_eq!(
        link_lines(&f, "OVERRIDES", "src/lib.rs::Square.area"),
        ["src/lib.rs::Shape.area"]
    );
    // 자기 타입에 없으면 구현한 trait 의 기본 메서드로 간다.
    assert_eq!(
        link_lines(&f, "USES", "src/lib.rs::Square.area"),
        ["src/lib.rs::Shape.describe", "src/lib.rs::Square.side"]
    );
    // trait 이 요구만 하는 호출은 이름으로 남는다.
    assert_eq!(calls(&f, "Shape.describe"), ["label"]);
}

#[test]
fn macro_arguments_and_inline_test_modules_are_read() {
    let f = mini(&[(
        "src/lib.rs",
        "pub struct Svc;\nimpl Svc {\n    pub fn new() -> Svc { Svc }\n    pub fn build(&self) -> u8 { 1 }\n}\n\
         pub fn helper(n: u8) -> u8 { n }\n\n\
         #[cfg(test)]\nmod tests {\n    use super::*;\n\n    fn fixture() -> Svc { Svc::new() }\n\n\
         #[test]\n    fn it_works() {\n        let svc = Svc::new();\n        let other = fixture();\n\
         assert_eq!(helper(1), svc.build());\n        println!(\"{}\", other.build());\n    }\n}\n",
    )]);
    let names: Vec<_> = f.symbols.iter().map(|s| s.name.as_str()).collect();
    assert!(
        names.contains(&"tests.it_works") && names.contains(&"tests.fixture"),
        "{names:?}"
    );
    assert_eq!(
        link_lines(&f, "USES", "src/lib.rs::tests.it_works"),
        [
            "src/lib.rs::Svc.build",
            "src/lib.rs::Svc.new",
            "src/lib.rs::helper",
            "src/lib.rs::tests.fixture",
        ]
    );
    // `other` 의 타입은 모른다: 이름으로 남는다.
    assert_eq!(calls(&f, "tests.it_works"), ["build"]);
}

#[test]
fn local_names_do_not_link_unless_called() {
    let f = mini(&[(
        "src/lib.rs",
        "fn text() -> u8 { 1 }\nfn line(n: u8) -> u8 { n }\nfn show(n: u8) {}\n\
         fn shadow() {\n    let text = 2;\n    show(text);\n    let line = line(text);\n    show(line);\n}\n",
    )]);
    assert_eq!(
        link_lines(&f, "USES", "src/lib.rs::shadow"),
        ["src/lib.rs::line", "src/lib.rs::show"]
    );
}

#[test]
fn sql_strings_become_table_uses() {
    let f = mini(&[
        (
            "schema.sql",
            "CREATE TABLE user (user_id INT PRIMARY KEY, email VARCHAR(100), nickname VARCHAR(50));\n",
        ),
        (
            "src/lib.rs",
            "pub async fn load(pool: &Pool) {\n    sqlx::query(\"SELECT email FROM user WHERE user_id = ?\");\n}\n\
             pub fn rename(pool: &Pool) {\n    let sql = r#\"UPDATE user SET nickname = ? WHERE user_id = ?\"#;\n}\n\
             /// SELECT email FROM user 는 문서일 뿐이다.\npub fn quiet() {}\n",
        ),
    ]);
    let got: Vec<_> = f
        .table_uses
        .iter()
        .map(|u| (u.function.as_str(), u.table.as_str(), u.write, u.line))
        .collect();
    assert_eq!(
        got,
        [("load", "user", false, 2), ("rename", "user", true, 5)]
    );
    assert!(f.table_uses[0].columns.contains(&"email".to_string()));
}

#[test]
fn broken_rust_file_still_yields_its_readable_symbols() {
    let f = mini(&[(
        "src/lib.rs",
        "pub fn ok() {}\n\npub fn broken( {\n\npub fn also_ok() {}\n",
    )]);
    let names: Vec<_> = f.symbols.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"ok"), "{names:?}");
    assert!(f.problems.iter().any(|p| p.what.contains("문법 오류")));
}

#[test]
fn rust_files_are_part_of_a_repo_extraction() {
    let dir = common::tree(&[("src/lib.rs", "pub fn f() {}\n")]);
    let facts = real_graph::extract::repo(dir.path(), &known_tables(&[])).unwrap();
    assert_eq!(facts.files, ["src/lib.rs"]);
    assert_eq!(facts.symbols.len(), 1);
}

#[test]
fn multi_line_parameters_read_as_one_line() {
    let f = mini(&[(
        "src/lib.rs",
        "pub fn load(\n    root: &Path,\n    file: &str,\n) -> u8 {\n    1\n}\n",
    )]);
    assert_eq!(
        f.symbols[0].signature,
        "pub fn load(root: &Path, file: &str) -> u8"
    );
}

#[test]
fn paths_through_an_imported_module_or_type_resolve() {
    let f = mini(&[
        ("src/lib.rs", "pub mod a;\npub mod b;\n"),
        (
            "src/a/mod.rs",
            "pub mod deep;\npub struct T;\nimpl T { pub fn new() -> T { T } }\npub enum Kind { One }\n",
        ),
        (
            "src/a/deep.rs",
            "pub fn d() {}\npub struct U;\nimpl U { pub fn make() -> U { U } }\n",
        ),
        (
            "src/b.rs",
            "use crate::a;\nuse crate::a::Kind;\n\n\
             pub fn one() { a::deep::d(); a::T::new(); a::deep::U::make(); Kind::One; }\n",
        ),
    ]);
    assert_eq!(
        link_lines(&f, "USES", "src/b.rs::one"),
        [
            "src/a/deep.rs::U.make",
            "src/a/deep.rs::d",
            "src/a/mod.rs::Kind",
            "src/a/mod.rs::T.new",
        ]
    );
}

#[test]
fn qualified_external_type_is_not_a_local_type_of_the_same_name() {
    let f = mini(&[(
        "src/lib.rs",
        "pub struct Vec;\nimpl Vec { pub fn len(&self) -> usize { 0 } }\n\
         pub fn run(v: &std::vec::Vec<u8>) -> usize { v.len() }\n",
    )]);
    assert!(link_lines(&f, "USES", "src/lib.rs::run").is_empty());
    assert_eq!(calls(&f, "run"), ["len"]);
}

#[test]
fn names_inside_an_inline_module_prefer_that_module() {
    let f = mini(&[(
        "src/lib.rs",
        "fn helper() {}\npub struct T;\n\
         mod inner {\n    fn helper() {}\n    pub struct T;\n    impl T { pub fn new() -> T { T } }\n\
         pub fn run() { helper(); T::new(); }\n}\n",
    )]);
    assert_eq!(
        link_lines(&f, "USES", "src/lib.rs::inner.run"),
        ["src/lib.rs::inner.T.new", "src/lib.rs::inner.helper"]
    );
}

#[test]
fn crate_in_a_binary_root_is_the_binary() {
    let f = mini(&[
        ("src/lib.rs", "pub fn work() {}\n"),
        (
            "src/main.rs",
            "fn work() {}\nfn main() { crate::work(); }\n",
        ),
    ]);
    assert_eq!(
        link_lines(&f, "USES", "src/main.rs::main"),
        ["src/main.rs::work"]
    );
}

#[test]
fn path_qualified_trait_impl_extends_and_overrides() {
    let f = mini(&[
        (
            "src/lib.rs",
            "pub mod base;\npub struct S;\nimpl crate::base::Tr for S {\n    fn run(&self) {}\n}\n",
        ),
        ("src/base.rs", "pub trait Tr {\n    fn run(&self);\n}\n"),
    ]);
    assert_eq!(
        link_lines(&f, "EXTENDS", "src/lib.rs::S"),
        ["src/base.rs::Tr"]
    );
    assert_eq!(
        link_lines(&f, "OVERRIDES", "src/lib.rs::S.run"),
        ["src/base.rs::Tr.run"]
    );
}

#[test]
fn cargo_name_with_comment_or_single_quotes_is_read() {
    for manifest in [
        "[package]\nname = \"demo\" # crate name\n",
        "[package]\nname = 'demo'\n",
    ] {
        let f = mini(&[
            ("Cargo.toml", manifest),
            ("src/lib.rs", "pub fn work() {}\n"),
            (
                "tests/it.rs",
                "use demo::work;\n#[test]\nfn it() { work(); }\n",
            ),
        ]);
        assert_eq!(
            link_lines(&f, "USES", "tests/it.rs::it"),
            ["src/lib.rs::work"],
            "{manifest}"
        );
    }
}

#[test]
fn sql_with_escapes_keeps_its_words_apart() {
    let f = mini(&[
        (
            "schema.sql",
            "CREATE TABLE user (user_id INT PRIMARY KEY, email VARCHAR(100));\n",
        ),
        (
            "src/lib.rs",
            "pub fn a() { let sql = \"SELECT email FROM\\nuser\"; }\n\
             pub fn b() {\n    let sql = \"SELECT email \\\n        FROM user\";\n}\n",
        ),
    ]);
    let who: Vec<_> = f.table_uses.iter().map(|u| u.function.as_str()).collect();
    assert_eq!(who, ["a", "b"]);
}

#[test]
fn clone_on_a_shared_pointer_is_not_the_inner_types_clone() {
    let f = mini(&[(
        "src/lib.rs",
        "pub struct S;\nimpl S {\n    pub fn clone(&self) -> S { S }\n    pub fn go(&self) {}\n}\n\
         pub fn run(v: &Arc<S>) { let _ = v.clone(); v.go(); }\n",
    )]);
    assert_eq!(
        link_lines(&f, "USES", "src/lib.rs::run"),
        ["src/lib.rs::S", "src/lib.rs::S.go"]
    );
    assert_eq!(calls(&f, "run"), ["clone"]);
}

#[test]
fn self_path_inside_an_inline_module_is_that_module() {
    let f = mini(&[(
        "src/lib.rs",
        "fn helper() {}\nmod inner {\n    fn helper() {}\n    pub fn run() { self::helper(); }\n}\n",
    )]);
    assert_eq!(
        link_lines(&f, "USES", "src/lib.rs::inner.run"),
        ["src/lib.rs::inner.helper"]
    );
}

#[test]
fn tauri_commands_are_endpoints() {
    let f = mini(&[(
        "src/commands.rs",
        "#[tauri::command]\npub async fn settings_get(db: State<'_, Db>) -> u8 {\n    1\n}\n\n\
         /// 문서 주석이 사이에 있어도 된다.\n#[tauri::command(rename_all = \"snake_case\")]\n#[allow(dead_code)]\npub fn secret_set() {}\n\n\
         #[derive(Debug)]\npub struct S;\n\npub fn plain() {}\n",
    )]);
    let got: Vec<_> = f
        .endpoints
        .iter()
        .map(|e| {
            (
                e.method.as_str(),
                e.path.as_str(),
                e.handler.as_str(),
                e.line,
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("TAURI", "settings_get", "settings_get", 2),
            ("TAURI", "secret_set", "secret_set", 9),
        ]
    );
}
