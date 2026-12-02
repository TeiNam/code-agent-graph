//! MySQL DDL 에서 스키마를 읽고, SQL 문자열이 어느 테이블·컬럼을 쓰는지 분석한다.

use crate::model::{ColumnDef, Confidence, KnownTables, Problem, ProblemKind, Schema, TableDecl};
use sqlparser::ast::Statement;
use sqlparser::dialect::MySqlDialect;
use sqlparser::parser::Parser;
use sqlparser::tokenizer::{Token, Tokenizer};
use std::path::Path;

const SQL_STARTS: [&str; 6] = ["SELECT", "INSERT", "UPDATE", "DELETE", "REPLACE", "WITH"];
const READ_STARTS: [&str; 2] = ["SELECT", "WITH"];

/// SQL 문자열 하나가 테이블 하나를 쓰는 방식.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlUse {
    pub table: String,
    /// 비어 있으면 컬럼 미상이다.
    pub columns: Vec<String>,
    pub write: bool,
    pub confidence: Confidence,
}

/// `.sql` 파일의 `CREATE TABLE` 을 읽는다. 파싱하지 못한 문장은 `Problem` 으로 남긴다.
pub fn read_schema(root: &Path, files: &[String]) -> (Schema, Vec<Problem>) {
    let mut tables = Vec::new();
    let mut problems = Vec::new();
    for file in files.iter().filter(|file| file.ends_with(".sql")) {
        match std::fs::read_to_string(root.join(file)) {
            Ok(text) => read_file(file, &text, &mut tables, &mut problems),
            Err(error) => problems.push(Problem {
                kind: ProblemKind::ParseFailure,
                file: file.clone(),
                line: 1,
                what: format!("읽을 수 없음: {error}"),
            }),
        }
    }
    (Schema { tables }, problems)
}

fn read_file(file: &str, text: &str, tables: &mut Vec<TableDecl>, problems: &mut Vec<Problem>) {
    for (line, statement) in create_table_statements(text) {
        match parse_create_table(&statement) {
            Some((table, columns)) => tables.push(TableDecl {
                table,
                columns,
                file: file.to_string(),
                line,
            }),
            None => problems.push(Problem {
                kind: ProblemKind::ParseFailure,
                file: file.to_string(),
                line,
                what: "CREATE TABLE 문을 해석하지 못함".to_string(),
            }),
        }
    }
}

/// `;` 로 나눈 문장 중 `CREATE TABLE` 로 시작하는 것과 그 시작 줄.
// shortcut: 문자열 리터럴 안의 `;` 는 고려하지 않는다. DDL 의 COMMENT 에 `;` 가
// 들어가 파싱 실패가 보이면 토크나이저 기반 분할로 바꾼다(실패는 Problem 으로 드러난다).
fn create_table_statements(text: &str) -> Vec<(u32, String)> {
    let mut found = Vec::new();
    let mut line = 1u32;
    for chunk in text.split(';') {
        let lines_in_chunk = chunk.matches('\n').count() as u32;
        if let Some((offset, body)) = strip_leading_noise(chunk) {
            if starts_with_words(body, &["CREATE", "TABLE"]) {
                found.push((line + offset, body.to_string()));
            }
        }
        line += lines_in_chunk;
    }
    found
}

/// 앞쪽의 빈 줄과 `--`·`#` 주석 줄을 건너뛴 본문과, 건너뛴 줄 수.
fn strip_leading_noise(chunk: &str) -> Option<(u32, &str)> {
    let mut offset = 0u32;
    let mut rest = chunk;
    loop {
        let trimmed = rest.trim_start_matches([' ', '\t', '\r']);
        if let Some(after) = trimmed.strip_prefix('\n') {
            offset += 1;
            rest = after;
        } else if trimmed.starts_with("--") || trimmed.starts_with('#') {
            let end = trimmed.find('\n')?;
            offset += 1;
            rest = &trimmed[end + 1..];
        } else if trimmed.is_empty() {
            return None;
        } else {
            return Some((offset, trimmed));
        }
    }
}

fn starts_with_words(text: &str, words: &[&str]) -> bool {
    let mut actual = text.split_whitespace();
    words
        .iter()
        .all(|word| actual.next().is_some_and(|w| w.eq_ignore_ascii_case(word)))
}

fn parse_create_table(statement: &str) -> Option<(String, Vec<ColumnDef>)> {
    let statement = without_versioned_comments(statement);
    let parsed = Parser::parse_sql(&MySqlDialect {}, &statement).ok()?;
    let Some(Statement::CreateTable(create)) = parsed.into_iter().next() else {
        return None;
    };
    let full_name = create.name.to_string();
    let table = full_name.rsplit('.').next()?.trim_matches('`').to_string();
    let columns = create
        .columns
        .iter()
        .map(|column| ColumnDef {
            name: column.name.value.clone(),
            sql_type: column.data_type.to_string(),
        })
        .collect();
    Some((table, columns))
}

/// MySQL 버전 주석(`/*!50100 … */`)을 지운다. `SHOW CREATE TABLE` 덤프의 파티션·
/// FULLTEXT 파서 절이 여기 들어가는데 sqlparser 가 읽지 못하고, 컬럼 정의는 담지 않는다.
fn without_versioned_comments(statement: &str) -> String {
    let mut kept = String::new();
    let mut rest = statement;
    while let Some(start) = rest.find("/*!") {
        kept.push_str(&rest[..start]);
        rest = match rest[start..].find("*/") {
            Some(end) => &rest[start + end + 2..],
            None => "",
        };
    }
    kept + rest
}

pub fn known_tables(schemas: &[&Schema]) -> KnownTables {
    KnownTables(
        schemas
            .iter()
            .flat_map(|schema| schema.tables.iter())
            .map(|decl| {
                let columns = decl.columns.iter().map(|c| c.name.clone()).collect();
                (decl.table.clone(), columns)
            })
            .collect(),
    )
}

/// 문자열이 SQL 문으로 보이는가.
pub fn is_sql(text: &str) -> bool {
    first_word(text).is_some_and(|word| SQL_STARTS.contains(&word.as_str()))
}

fn first_word(text: &str) -> Option<String> {
    let word: String = text
        .trim_start()
        .chars()
        .take_while(|ch| ch.is_ascii_alphabetic())
        .collect();
    (!word.is_empty()).then(|| word.to_ascii_uppercase())
}

/// SQL 문자열이 쓰는 알려진 테이블과 컬럼.
///
/// AST 가 아니라 토크나이저를 쓴다. f-string 조각이나 `%s` 자리표시자가 섞인 SQL 은
/// 파싱되지 않지만 토큰화는 되기 때문이다.
pub fn analyze_sql(sql: &str, known: &KnownTables) -> Vec<SqlUse> {
    let write = first_word(sql).is_some_and(|word| !READ_STARTS.contains(&word.as_str()));
    match Tokenizer::new(&MySqlDialect {}, sql).tokenize() {
        Ok(tokens) => from_tokens(&tokens, known, write),
        Err(_) => from_text(sql, known, write),
    }
}

fn from_tokens(tokens: &[Token], known: &KnownTables, write: bool) -> Vec<SqlUse> {
    let words: Vec<&str> = tokens
        .iter()
        .filter_map(|token| match token {
            Token::Word(word) => Some(word.value.as_str()),
            _ => None,
        })
        .collect();
    let has_star = tokens.iter().any(|token| matches!(token, Token::Mul));
    distinct(words.iter().copied().filter(|w| known.0.contains_key(*w)))
        .into_iter()
        .map(|table| {
            let table_columns = &known.0[table];
            let used = distinct(
                words
                    .iter()
                    .copied()
                    .filter(|word| table_columns.iter().any(|column| column == word)),
            );
            let columns = if has_star { Vec::new() } else { used };
            SqlUse {
                table: table.to_string(),
                columns: columns.into_iter().map(str::to_string).collect(),
                write,
                confidence: Confidence::High,
            }
        })
        .collect()
}

/// 토큰화에 실패한 SQL: 테이블 이름이 단어로 나오는지만 본다.
fn from_text(sql: &str, known: &KnownTables, write: bool) -> Vec<SqlUse> {
    let words = sql.split(|ch: char| !(ch.is_alphanumeric() || ch == '_'));
    distinct(words.filter(|word| known.0.contains_key(*word)))
        .into_iter()
        .map(|table| SqlUse {
            table: table.to_string(),
            columns: Vec::new(),
            write,
            confidence: Confidence::Low,
        })
        .collect()
}

/// 처음 나온 순서를 지키며 중복을 없앤다.
fn distinct<'a>(items: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    items.fold(Vec::new(), |mut seen, item| {
        if !seen.contains(&item) {
            seen.push(item);
        }
        seen
    })
}
