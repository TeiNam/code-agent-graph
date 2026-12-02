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

#[test]
fn mysql_versioned_comments_do_not_hide_tables() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("schema.sql"),
        "CREATE TABLE `note` (\n  `note_id` int unsigned NOT NULL,\n  `title` varchar(100) NOT NULL,\n  \
         PRIMARY KEY (`note_id`),\n  FULLTEXT KEY `note_title_FTX` (`title`) /*!50100 WITH PARSER `ngram` */ \n\
         ) ENGINE=InnoDB;\n\n\
         CREATE TABLE `log` (\n  `log_id` bigint NOT NULL,\n  `create_at` datetime NOT NULL,\n  \
         PRIMARY KEY (`log_id`,`create_at`)\n) ENGINE=InnoDB COMMENT='이력'\n\
         /*!50100 PARTITION BY RANGE (((year(`create_at`) * 100) + month(`create_at`)))\n\
         (PARTITION p202510 VALUES LESS THAN (202511) COMMENT = '10월' ENGINE = InnoDB,\n \
         PARTITION pmax VALUES LESS THAN MAXVALUE ENGINE = InnoDB) */;\n",
    )
    .unwrap();
    let (schema, problems) = read_schema(dir.path(), &["schema.sql".to_string()]);
    assert!(problems.is_empty(), "{problems:?}");
    let names: Vec<(&str, usize)> = schema
        .tables
        .iter()
        .map(|t| (t.table.as_str(), t.columns.len()))
        .collect();
    assert_eq!(names, vec![("note", 2), ("log", 2)]);
}

#[test]
fn comments_do_not_hide_tables() {
    let dir = common::tree(&[(
        "schema.sql",
        "/* 블록 주석 */\nCREATE TABLE blockc (id int);\n-- 주석; 세미콜론\nCREATE TABLE semic (id int COMMENT 'a;b');\n",
    )]);
    let (schema, problems) = read_schema(dir.path(), &["schema.sql".to_string()]);
    assert!(problems.is_empty(), "{problems:?}");
    let got: Vec<(&str, u32)> = schema
        .tables
        .iter()
        .map(|t| (t.table.as_str(), t.line))
        .collect();
    assert_eq!(got, vec![("blockc", 2), ("semic", 4)]);
}

#[test]
fn identifiers_that_start_like_sql_are_not_sql() {
    use real_graph::extract::sql::is_sql;
    for text in [
        "update_at",
        "delete_flag",
        "selected",
        "with-credentials",
        "Update",
    ] {
        assert!(!is_sql(text), "{text}");
    }
    assert!(is_sql("  select\n  * from user"));
}
