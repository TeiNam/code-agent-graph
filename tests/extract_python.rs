mod common;

use real_graph::extract::sql::{known_tables, read_schema};
use real_graph::extract::{python, walk};
use real_graph::model::{Confidence, ProblemKind, RepoFacts};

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
        ("user", "get_me", false)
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
        (of("add").write, of("add").columns),
        (true, vec!["text".to_string(), "user_id".to_string()])
    );
    assert_eq!(
        (of("list_words").write, of("list_words").columns.is_empty()),
        (false, true)
    );
    assert_eq!(of("remove").columns, ["word_id"]);
    assert!(!f.table_uses.iter().any(|u| u.function == "log"));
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
