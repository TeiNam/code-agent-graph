mod common;

use real_graph::extract::sql::{analyze_sql, known_tables, read_schema, SqlUse};
use real_graph::extract::walk;
use real_graph::model::{normalize_path, Confidence, KnownTables, ProblemKind};

fn known() -> KnownTables {
    let dir = common::fixture();
    let root = common::app_root(&dir).join("be");
    let (schema, problems) = read_schema(&root, &walk(&root).unwrap());
    assert!(problems.is_empty(), "{problems:?}");
    known_tables(&[&schema])
}

#[test]
fn reads_tables_and_columns_from_ddl() {
    let k = known();
    assert_eq!(k.0["user"], ["user_id", "email", "nickname"]);
    assert_eq!(k.0["word"], ["word_id", "user_id", "text", "created_at"]);
}

#[test]
fn select_with_columns() {
    let u = analyze_sql(
        "SELECT user_id, nickname FROM user WHERE user_id = %s",
        &known(),
    );
    assert_eq!(
        u,
        [SqlUse {
            table: "user".into(),
            columns: vec!["user_id".into(), "nickname".into()],
            write: false,
            confidence: Confidence::High
        }]
    );
}

#[test]
fn star_means_columns_unknown() {
    let u = analyze_sql("SELECT * FROM word WHERE word_id = %s", &known());
    assert!(u[0].columns.is_empty() && !u[0].write);
}

#[test]
fn update_is_write() {
    let u = analyze_sql("UPDATE word SET text = %s WHERE word_id = %s", &known());
    assert!(u[0].write);
    assert_eq!(u[0].columns, ["text", "word_id"]);
}

#[test]
fn untokenizable_sql_falls_back_to_low_confidence() {
    let u = analyze_sql("SELECT * FROM word WHERE text = 'abc", &known());
    assert_eq!(u[0].table, "word");
    assert_eq!(u[0].confidence, Confidence::Low);
}

#[test]
fn broken_ddl_statement_is_a_problem_not_a_crash() {
    let dir = common::fixture();
    let root = common::app_root(&dir).join("be");
    std::fs::write(root.join("sql/broken.sql"), "CREATE TABLE (;\n").unwrap();
    let (schema, problems) = read_schema(&root, &walk(&root).unwrap());
    assert_eq!(schema.tables.len(), 2);
    assert_eq!(problems[0].kind, ProblemKind::ParseFailure);
    assert_eq!(problems[0].file, "sql/broken.sql");
}

#[test]
fn walk_ignores_parent_gitignore() {
    let dir = common::fixture();
    std::fs::write(common::app_root(&dir).join(".gitignore"), "be/\nfe/\n").unwrap();
    assert!(walk(&common::app_root(&dir).join("be"))
        .unwrap()
        .contains(&"sql/schema.sql".to_string()));
}

#[test]
fn normalizes_paths() {
    assert_eq!(normalize_path("/words/{word_id:int}/"), "/words/{}");
    assert_eq!(normalize_path("/words/${id}?page=${p}"), "/words/{}");
    assert_eq!(normalize_path(""), "/");
}
