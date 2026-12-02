//! MySQL DDL 에서 스키마를 읽고, SQL 문자열이 어느 테이블·컬럼을 쓰는지 분석한다.

use crate::model::{ColumnDef, Confidence, KnownTables, Problem, ProblemKind, Schema, TableDecl};
use sqlparser::ast::Statement;
use sqlparser::dialect::MySqlDialect;
use sqlparser::parser::Parser;
use sqlparser::tokenizer::{Token, Tokenizer};
use std::path::Path;

const SQL_STARTS: [&str; 6] = ["SELECT", "INSERT", "UPDATE", "DELETE", "REPLACE", "WITH"];
const TABLE_CLAUSES: [&str; 4] = ["FROM", "INTO", "UPDATE", "JOIN"];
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
fn create_table_statements(text: &str) -> Vec<(u32, String)> {
    statements(text)
        .into_iter()
        .filter(|(_, body)| starts_with_words(body, &["CREATE", "TABLE"]))
        .collect()
}

/// 주석을 지우고 `;` 로 나눈 문장과 그 시작 줄. 따옴표 안의 `;` 와 주석 기호는 건드리지 않는다.
///
/// MySQL 버전 주석(`/*!50100 … */`)도 지운다. `SHOW CREATE TABLE` 덤프의 파티션·FULLTEXT
/// 파서 절이 여기 들어가는데 sqlparser 가 읽지 못하고, 컬럼 정의는 담지 않는다.
fn statements(text: &str) -> Vec<(u32, String)> {
    let mut found = Vec::new();
    let mut body = String::new();
    let (mut line, mut start) = (1u32, 0u32);
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\'' | '"' | '`' => {
                body.push(ch);
                line += copy_quoted(&mut chars, ch, &mut body);
            }
            '-' if chars.peek() == Some(&'-') => skip_line(&mut chars),
            '#' => skip_line(&mut chars),
            '/' if chars.peek() == Some(&'*') => line += skip_block(&mut chars),
            ';' => {
                found.push((start, std::mem::take(&mut body)));
                start = 0;
            }
            _ => {
                if ch == '\n' {
                    line += 1;
                }
                if start == 0 && !ch.is_whitespace() {
                    start = line;
                }
                if start != 0 {
                    body.push(ch);
                }
            }
        }
        if start == 0 && !body.is_empty() {
            start = line;
        }
    }
    found.push((start, body));
    found.retain(|(_, body)| !body.trim().is_empty());
    found
}

type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

/// 닫는 따옴표까지 그대로 옮긴다. 돌려주는 값은 지나간 줄 수.
fn copy_quoted(chars: &mut Chars, quote: char, body: &mut String) -> u32 {
    let mut lines = 0;
    while let Some(ch) = chars.next() {
        body.push(ch);
        match ch {
            '\\' => body.extend(chars.next()),
            '\n' => lines += 1,
            _ if ch == quote => break,
            _ => {}
        }
    }
    lines
}

/// 줄 끝 직전까지 버린다(줄바꿈은 남겨 줄 수를 세게 한다).
fn skip_line(chars: &mut Chars) {
    while chars.peek().is_some_and(|ch| *ch != '\n') {
        chars.next();
    }
}

/// `*/` 까지 버린다. 돌려주는 값은 지나간 줄 수.
fn skip_block(chars: &mut Chars) -> u32 {
    let (mut lines, mut previous) = (0, ' ');
    for ch in chars.by_ref() {
        if previous == '*' && ch == '/' {
            break;
        }
        lines += u32::from(ch == '\n');
        previous = ch;
    }
    lines
}

fn starts_with_words(text: &str, words: &[&str]) -> bool {
    let mut actual = text.split_whitespace();
    words
        .iter()
        .all(|word| actual.next().is_some_and(|w| w.eq_ignore_ascii_case(word)))
}

fn parse_create_table(statement: &str) -> Option<(String, Vec<ColumnDef>)> {
    let parsed = Parser::parse_sql(&MySqlDialect {}, statement).ok()?;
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

/// SQL 문자열이 테이블을 가리키는 절(`FROM`, `INTO`, `UPDATE`, `JOIN`)을 갖는가.
pub fn names_a_table(sql: &str) -> bool {
    sql.split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
        .any(|word| {
            TABLE_CLAUSES
                .iter()
                .any(|clause| word.eq_ignore_ascii_case(clause))
        })
}

/// 공백으로 끝나는 첫 단어. `update_at` 같은 식별자나 한 단어짜리 문자열은 SQL 이 아니다.
fn first_word(text: &str) -> Option<String> {
    let (word, _) = text.trim_start().split_once(char::is_whitespace)?;
    word.chars()
        .all(|ch| ch.is_ascii_alphabetic())
        .then(|| word.to_ascii_uppercase())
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

/// 실행 때 조립되는 SQL(f-string, `+`): 테이블 이름이 단어로 나오는지만 본다.
/// `{TABLES['user']}` 처럼 따옴표 안에 든 이름도 잡아야 해서 토큰이 아니라 글자로 본다.
pub fn analyze_dynamic_sql(sql: &str, known: &KnownTables) -> Vec<SqlUse> {
    let write = first_word(sql).is_some_and(|word| !READ_STARTS.contains(&word.as_str()));
    from_text(sql, known, write)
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
