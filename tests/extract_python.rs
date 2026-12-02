mod common;

use real_graph::extract::sql::{known_tables, read_schema};
use real_graph::extract::{python, walk};
use real_graph::model::{ProblemKind, RepoFacts};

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
