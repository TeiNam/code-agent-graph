mod common;

use real_graph::extract::sql::{known_tables, read_schema};
use real_graph::extract::{python, walk};
use real_graph::model::{Confidence, ProblemKind, RepoFacts, SIGNATURE_MAX_CHARS};

fn facts(dir: &tempfile::TempDir) -> RepoFacts {
    let root = common::app_root(dir).join("be");
    let files = walk(&root).unwrap();
    let (schema, _) = read_schema(&root, &files);
    python::extract(&root, &files, &known_tables(&[&schema]))
}

#[test]
fn endpoints_get_the_full_prefix_chain() {
    let f = facts(&common::fixture());
    let got: Vec<_> = f
        .endpoints
        .iter()
        .map(|e| format!("{} {} {}", e.method, e.path, e.handler))
        .collect();
    assert_eq!(
        got,
        [
            "GET /api/v2/auth/me get_me",
            "GET /api/v2/words list_words",
            "POST /api/v2/words/{}/stream stream_word",
            "DELETE /api/v2/words/{} delete_word",
            "GET /api/v2/words/export export_words",
        ]
    );
    assert_eq!(f.endpoints[0].file, "apis/routes/v2/auth.py");
    assert_eq!(f.endpoints[0].line, 10);
}

#[test]
fn imports_resolve_to_repo_files() {
    let f = facts(&common::fixture());
    for edge in [
        ("main.py", "apis/routes/v2/__init__.py"),
        ("apis/routes/v2/__init__.py", "apis/routes/v2/auth.py"),
        ("apis/routes/v2/auth.py", "services/auth_service.py"),
        ("services/auth_service.py", "utils/db.py"),
    ] {
        assert!(
            f.imports.contains(&(edge.0.into(), edge.1.into())),
            "{edge:?} 가 없음: {:?}",
            f.imports
        );
    }
    assert!(!f.imports.iter().any(|(_, to)| to.contains("fastapi")));
}

#[test]
fn raw_sql_becomes_column_level_reads() {
    let f = facts(&common::fixture());
    let u = f
        .table_uses
        .iter()
        .find(|u| u.file == "services/auth_service.py")
        .unwrap();
    assert_eq!(
        (u.table.as_str(), u.function.as_str(), u.write),
        ("user", "AuthService.get_me", false)
    );
    assert_eq!(u.columns, ["user_id", "nickname"]);
}

#[test]
fn helper_calls_become_table_uses() {
    let f = facts(&common::fixture());
    let of = |func: &str| {
        f.table_uses
            .iter()
            .find(|u| u.function == func)
            .unwrap()
            .clone()
    };
    assert_eq!(
        (of("WordService.add").write, of("WordService.add").columns),
        (true, vec!["text".to_string(), "user_id".to_string()])
    );
    assert_eq!(
        (
            of("WordService.list_words").write,
            of("WordService.list_words").columns.is_empty()
        ),
        (false, true)
    );
    assert_eq!(of("WordService.remove").columns, ["word_id"]);
    assert!(!f.table_uses.iter().any(|u| u.function == "WordService.log"));
}

#[test]
fn broken_files_are_problems_and_extraction_continues() {
    let dir = common::fixture();
    let be = common::app_root(&dir).join("be");
    std::fs::write(
        be.join("services/bad_syntax.py"),
        "def broken(:\n    pass\n",
    )
    .unwrap();
    std::fs::write(be.join("services/bad_bytes.py"), [0xff, 0xfe, 0x00]).unwrap();
    let f = facts(&dir);
    assert_eq!(f.endpoints.len(), 5);
    let files: Vec<_> = f
        .problems
        .iter()
        .filter(|p| p.kind == ProblemKind::ParseFailure)
        .map(|p| p.file.as_str())
        .collect();
    assert!(files.contains(&"services/bad_syntax.py") && files.contains(&"services/bad_bytes.py"));
}

const USER_DDL: &str = "CREATE TABLE user (user_id int, email varchar(50));\n";

fn mini(files: &[(&str, &str)]) -> RepoFacts {
    let dir = common::tree(files);
    let listed = walk(dir.path()).unwrap();
    let (schema, _) = read_schema(dir.path(), &listed);
    python::extract(dir.path(), &listed, &known_tables(&[&schema]))
}

fn uses(f: &RepoFacts) -> Vec<(String, Vec<String>, Confidence)> {
    f.table_uses
        .iter()
        .map(|u| (u.table.clone(), u.columns.clone(), u.confidence))
        .collect()
}

#[test]
fn interpolated_sql_is_table_level_and_low() {
    let f = mini(&[
        ("schema.sql", USER_DDL),
        (
            "svc.py",
            "def q(db, cols, cond):\n    return db.run(f\"SELECT {cols} FROM user WHERE user_id = %s AND {cond}\")\n",
        ),
    ]);
    assert_eq!(uses(&f), [("user".to_string(), vec![], Confidence::Low)]);
}

#[test]
fn helper_select_also_links_the_whole_table() {
    let f = mini(&[
        ("schema.sql", USER_DDL),
        (
            "svc.py",
            "def q(db):\n    return db.select(\"user\", where={\"user_id\": 1})\n",
        ),
    ]);
    let got = uses(&f);
    assert!(
        got.contains(&(
            "user".to_string(),
            vec!["user_id".to_string()],
            Confidence::High
        )),
        "{got:?}"
    );
    assert!(
        got.contains(&("user".to_string(), vec![], Confidence::High)),
        "{got:?}"
    );
}

#[test]
fn sql_joined_with_plus_is_read_as_one() {
    let f = mini(&[
        ("schema.sql", USER_DDL),
        ("svc.py", "QUERY = \"SELECT email \" + \"FROM user\"\n"),
    ]);
    assert_eq!(
        uses(&f),
        [(
            "user".to_string(),
            vec!["email".to_string()],
            Confidence::High
        )]
    );
}

#[test]
fn sql_with_no_known_table_is_a_problem() {
    let f = mini(&[
        ("schema.sql", USER_DDL),
        (
            "svc.py",
            "def q(db, t):\n    return db.run(f\"SELECT * FROM {t}\")\n",
        ),
    ]);
    assert!(f.table_uses.is_empty());
    assert!(
        f.problems
            .iter()
            .any(|p| p.what.contains("SQL") && p.line == 2),
        "{:?}",
        f.problems
    );
}

#[test]
fn imports_resolve_under_a_package_root() {
    let f = mini(&[
        ("app/services/s.py", "def q():\n    pass\n"),
        (
            "app/routes/r.py",
            "from services.s import q\nfrom services.missing import x\nimport os\n",
        ),
    ]);
    assert_eq!(
        f.imports,
        [(
            "app/routes/r.py".to_string(),
            "app/services/s.py".to_string()
        )]
    );
    let unresolved: Vec<_> = f
        .problems
        .iter()
        .filter(|p| p.kind == ProblemKind::UnresolvedImport)
        .collect();
    assert_eq!(unresolved.len(), 1, "{:?}", f.problems);
    assert!(unresolved[0].what.contains("services.missing"));
}

fn paths(f: &RepoFacts) -> Vec<String> {
    f.endpoints
        .iter()
        .map(|e| format!("{} {}", e.method, e.path))
        .collect()
}

#[test]
fn router_included_twice_yields_both_paths() {
    let f = mini(&[(
        "main.py",
        "from fastapi import APIRouter\na = APIRouter(prefix=\"/a\")\nb = APIRouter(prefix=\"/b\")\n\
         r = APIRouter(prefix=\"/r\")\na.include_router(r)\nb.include_router(r)\n\n@r.get(\"/x\")\ndef x():\n    pass\n",
    )]);
    assert_eq!(paths(&f), ["GET /a/r/x", "GET /b/r/x"]);
}

#[test]
fn non_literal_prefix_and_unknown_include_are_problems() {
    let f = mini(&[(
        "main.py",
        "from fastapi import APIRouter, FastAPI\nPREFIX = \"/v1\"\napp = FastAPI()\nr = APIRouter(prefix=PREFIX)\n\
         app.include_router(r, prefix=PREFIX)\napp.include_router(make_router())\n",
    )]);
    let what: Vec<_> = f
        .problems
        .iter()
        .map(|p| (p.line, p.what.as_str()))
        .collect();
    assert!(
        what.iter().any(|(l, w)| *l == 4 && w.contains("접두")),
        "{what:?}"
    );
    assert!(
        what.iter().any(|(l, w)| *l == 5 && w.contains("접두")),
        "{what:?}"
    );
    assert!(
        what.iter()
            .any(|(l, w)| *l == 6 && w.contains("include_router")),
        "{what:?}"
    );
}

#[test]
fn api_route_yields_one_endpoint_per_method() {
    let f = mini(&[(
        "main.py",
        "from fastapi import APIRouter\nr = APIRouter()\n\n@r.api_route(\"/multi\", methods=[\"GET\", \"POST\"])\ndef multi():\n    pass\n\n\
         @r.api_route(\"/dyn\", methods=METHODS)\ndef dyn():\n    pass\n",
    )]);
    assert_eq!(paths(&f), ["GET /multi", "POST /multi"]);
    assert!(f.problems.iter().any(|p| p.line == 8), "{:?}", f.problems);
}

#[test]
fn table_named_inside_an_interpolation_is_linked_with_low_confidence() {
    let f = mini(&[
        ("schema.sql", USER_DDL),
        (
            "svc.py",
            "def q(db):\n    return db.run(f\"SELECT email FROM {DB_TABLES['user']} WHERE user_id = %s\")\n",
        ),
    ]);
    assert_eq!(uses(&f), [("user".to_string(), vec![], Confidence::Low)]);
    assert!(f.problems.is_empty(), "{:?}", f.problems);
}

// ---- 심볼 ----

const SVC: &str = "\
from base import Base
from auth import AuthService
import helpers

MAX_ROWS = 100

def helper(n):
    \"\"\"행 수를 더한다.

    자세한 설명.\"\"\"
    return n + MAX_ROWS

class Report(Base):
    def __init__(self, auth: AuthService):
        self.auth = auth
        self.own = AuthService()

    async def build(self, user_id, repo):
        self.auth.get_me(user_id)
        self.own.get_me(user_id)
        self.ping()
        helper(1)
        helpers.fmt(user_id)
        repo.save(user_id)

    def _private(self):
        pass
";

fn svc_app() -> RepoFacts {
    mini(&[
        ("svc.py", SVC),
        (
            "base.py",
            "class Base:\n    def ping(self):\n        pass\n",
        ),
        (
            "auth.py",
            "class AuthService:\n    def get_me(self, user_id):\n        pass\n",
        ),
        ("helpers.py", "def fmt(x):\n    return x\n"),
    ])
}

/// `파일::심볼`(모듈 수준이면 `파일::`)에서 나가는 관계의 대상, 정렬.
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

#[test]
fn python_symbols_have_kind_signature_range_and_doc() {
    let f = svc_app();
    let got: Vec<_> = f
        .symbols
        .iter()
        .filter(|s| s.file == "svc.py")
        .map(|s| (s.name.as_str(), s.kind.as_str(), s.line, s.exported))
        .collect();
    assert_eq!(
        got,
        [
            ("MAX_ROWS", "constant", 5, true),
            ("helper", "function", 7, true),
            ("Report", "class", 13, true),
            ("Report.__init__", "method", 14, false),
            ("Report.build", "method", 18, true),
            ("Report._private", "method", 26, false)
        ]
    );
    let helper = f.symbols.iter().find(|s| s.name == "helper").unwrap();
    assert_eq!(
        (
            helper.signature.as_str(),
            helper.doc.as_str(),
            helper.end_line
        ),
        ("def helper(n)", "행 수를 더한다.", 11)
    );
    let build = f.symbols.iter().find(|s| s.name == "Report.build").unwrap();
    assert_eq!(
        (build.signature.as_str(), build.parent.as_str()),
        ("async def build(self, user_id, repo)", "Report")
    );
    assert_eq!(build.unresolved_calls, ["save"]);
    let constant = f.symbols.iter().find(|s| s.name == "MAX_ROWS").unwrap();
    assert_eq!(constant.signature, "MAX_ROWS = 100");
}

#[test]
fn python_references_resolve_by_the_spec_rules() {
    let f = svc_app();
    assert_eq!(
        link_lines(&f, "USES", "svc.py::Report.build"),
        [
            "auth.py::AuthService.get_me", // 규칙 6: 매개변수 표기와 생성자 대입
            "base.py::Base.ping",          // 규칙 4: 상속
            "helpers.py::fmt",             // 규칙 3
            "svc.py::helper",              // 규칙 1
        ]
    );
    assert_eq!(
        link_lines(&f, "USES", "svc.py::helper"),
        ["svc.py::MAX_ROWS"]
    );
    assert_eq!(
        link_lines(&f, "EXTENDS", "svc.py::Report"),
        ["base.py::Base"]
    );
    assert!(f.opaque_imports.is_empty(), "{:?}", f.opaque_imports);
}

#[test]
fn constructed_receivers_star_and_dynamic_imports() {
    let f = mini(&[
        ("a.py", "class A:\n    def run(self):\n        pass\n\ndef f():\n    pass\n"),
        ("barrel.py", "from a import *\n"),
        (
            "b.py",
            "import importlib\nimport a\nfrom barrel import f\n\ndef go(x: 'Optional[a.A]'):\n    a.A().run()\n    f()\n    x.run()\n    return a\n\nmod = importlib.import_module(\"barrel\")\n",
        ),
    ]);
    assert_eq!(
        link_lines(&f, "USES", "b.py::go"),
        ["a.py::A", "a.py::A.run", "a.py::f"]
    );
    assert_eq!(
        f.star_reexports,
        [("barrel.py".to_string(), "a.py".to_string())]
    );
    assert_eq!(
        f.opaque_imports,
        [
            ("b.py".to_string(), "a.py".to_string()),
            ("b.py".to_string(), "barrel.py".to_string())
        ]
    );
}

#[test]
fn table_uses_and_handlers_name_their_symbol() {
    let f = mini(&[
        ("schema.sql", USER_DDL),
        (
            "svc.py",
            "class Svc:\n    def load(self, db):\n        return db.run(\"SELECT email FROM user\")\n\nTOP = db.run(\"SELECT email FROM user\")\n",
        ),
    ]);
    let who: Vec<_> = f.table_uses.iter().map(|u| u.function.as_str()).collect();
    assert_eq!(who, ["Svc.load", ""]);
}

#[test]
fn broken_file_still_yields_its_readable_symbols() {
    let f = mini(&[(
        "svc.py",
        "def ok():\n    pass\n\ndef broken(:\n    pass\n\ndef also_ok():\n    pass\n",
    )]);
    let names: Vec<_> = f.symbols.iter().map(|s| s.name.as_str()).collect();
    assert!(
        names.contains(&"ok") && names.contains(&"also_ok"),
        "{names:?}"
    );
    assert!(f.problems.iter().any(|p| p.what.contains("문법 오류")));
}

#[test]
fn korean_names_and_long_signatures_are_safe() {
    let params = (0..60)
        .map(|i| format!("매개변수{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let f = mini(&[("svc.py", &format!("def 합계({params}):\n    pass\n"))]);
    let s = &f.symbols[0];
    assert_eq!(s.name, "합계");
    assert_eq!(s.signature.chars().count(), SIGNATURE_MAX_CHARS + 1); // 잘린 200자 + '…'
}

#[test]
fn receiver_types_do_not_leak_between_functions() {
    let f = mini(&[
        ("db.py", "class Database:\n    def query(self):\n        pass\n"),
        (
            "g.py",
            "from db import Database\n\nSHARED = Database()\n\ndef one(db: Database):\n    db.query()\n\ndef two(db):\n    db.query()\n\ndef three():\n    SHARED.query()\n",
        ),
    ]);
    assert_eq!(
        link_lines(&f, "USES", "g.py::one"),
        ["db.py::Database", "db.py::Database.query"]
    );
    assert!(link_lines(&f, "USES", "g.py::two").is_empty());
    let two = f.symbols.iter().find(|s| s.name == "two").unwrap();
    assert_eq!(two.unresolved_calls, ["query"]);
    // 모듈 수준에서 만든 객체는 그 파일의 함수 어디서나 타입을 안다.
    assert_eq!(
        link_lines(&f, "USES", "g.py::three"),
        ["db.py::Database.query"]
    );
}

#[test]
fn dotted_import_member_calls_resolve() {
    let f = mini(&[
        ("a/__init__.py", ""),
        ("a/b.py", "def f():\n    pass\n"),
        ("c.py", "import a.b\n\ndef caller():\n    a.b.f()\n"),
    ]);
    assert_eq!(link_lines(&f, "USES", "c.py::caller"), ["a/b.py::f"]);
}

#[test]
fn template_method_and_singleton_calls_are_kept_by_name() {
    let f = mini(&[
        (
            "base.py",
            "class Base:\n    def run(self):\n        self.hook()\n        return self.state\n",
        ),
        (
            "db.py",
            "class Database:\n    def query(self):\n        pass\n\nDB = Database()\n",
        ),
        (
            "use.py",
            "from db import DB\n\ndef use_db():\n    return DB.query()\n",
        ),
    ]);
    let calls = |name: &str| {
        f.symbols
            .iter()
            .find(|s| s.name == name)
            .unwrap()
            .unresolved_calls
            .clone()
    };
    assert_eq!(calls("Base.run"), ["hook"]);
    assert_eq!(calls("use_db"), ["query"]);
    assert_eq!(link_lines(&f, "USES", "use.py::use_db"), ["db.py::DB"]);
}

#[test]
fn definitions_under_try_and_if_are_symbols() {
    let f = mini(&[(
        "svc.py",
        "try:\n    import fast\nexcept ImportError:\n    def fallback():\n        pass\n\n\
         if FLAG:\n    class Late:\n        def m(self):\n            fallback()\nelse:\n    LIMIT = 1\n",
    )]);
    let names: Vec<_> = f.symbols.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["fallback", "Late", "Late.m", "LIMIT"]);
    assert_eq!(
        link_lines(&f, "USES", "svc.py::Late.m"),
        ["svc.py::fallback"]
    );
}

#[test]
fn method_of_a_typed_receiver_passed_as_a_value_is_a_use() {
    let f = mini(&[
        ("auth.py", "class AuthService:\n    def get_me(self):\n        pass\n"),
        (
            "use.py",
            "from auth import AuthService\n\ndef wire(svc: AuthService, register):\n    register(svc.get_me)\n    return svc.name\n",
        ),
    ]);
    assert_eq!(
        link_lines(&f, "USES", "use.py::wire"),
        ["auth.py::AuthService", "auth.py::AuthService.get_me"]
    );
    assert!(f
        .symbols
        .iter()
        .find(|s| s.name == "wire")
        .unwrap()
        .unresolved_calls
        .is_empty());
}

#[cfg(unix)]
#[test]
fn symlink_to_a_file_outside_the_repo_is_not_walked() {
    let dir = common::tree(&[
        ("repo/a.py", "def ok():\n    return 1\n"),
        ("repo/pkg/b.py", "def inner():\n    return 2\n"),
        ("outside/config.py", "def load():\n    return 'secret'\n"),
    ]);
    let root = dir.path().join("repo");
    std::os::unix::fs::symlink(dir.path().join("outside/config.py"), root.join("leak.py")).unwrap();
    // 레포 안을 가리키는 링크는 그대로 둔다.
    std::os::unix::fs::symlink(root.join("pkg/b.py"), root.join("alias.py")).unwrap();
    assert_eq!(walk(&root).unwrap(), ["a.py", "alias.py", "pkg/b.py"]);
}
