//! 추출기가 소스에서 뽑아내는 사실의 타입.

use std::collections::BTreeMap;

/// "앞쪽이 뒤쪽에 의존한다" 방향의 관계 타입. 영향 범위는 이 관계들만 따라간다.
pub const DEPENDENCY_TYPES: [&str; 11] = [
    "IMPORTS",
    "HANDLED_IN",
    "HANDLED_BY",
    "MAKES",
    "CALLS",
    "DECLARED_IN",
    "READS",
    "WRITES",
    "USES",
    "EXTENDS",
    "OVERRIDES",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confidence {
    High,
    Low,
}

impl Confidence {
    pub fn as_str(self) -> &'static str {
        match self {
            Confidence::High => "high",
            Confidence::Low => "low",
        }
    }

    pub fn parse(text: &str) -> Confidence {
        if text == "low" {
            Confidence::Low
        } else {
            Confidence::High
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnDef {
    pub name: String,
    pub sql_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableDecl {
    pub table: String,
    pub columns: Vec<ColumnDef>,
    pub file: String,
    pub line: u32,
}

/// 레포 하나의 DDL.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Schema {
    pub tables: Vec<TableDecl>,
}

/// 앱 전체의 테이블 → 컬럼 이름.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KnownTables(pub BTreeMap<String, Vec<String>>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemKind {
    ParseFailure,
    UnresolvedCall,
    UnresolvedImport,
    UnmatchedCall,
    UnmatchedEndpoint,
}

impl ProblemKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ProblemKind::ParseFailure => "ParseFailure",
            ProblemKind::UnresolvedCall => "UnresolvedCall",
            ProblemKind::UnresolvedImport => "UnresolvedImport",
            ProblemKind::UnmatchedCall => "UnmatchedCall",
            ProblemKind::UnmatchedEndpoint => "UnmatchedEndpoint",
        }
    }
}

/// 해석하지 못해 연결로 만들지 못한 것. 버리지 않고 기록한다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub kind: ProblemKind,
    pub file: String,
    pub line: u32,
    pub what: String,
}

/// Tauri 명령(`#[tauri::command]` ↔ `invoke("이름")`)을 엔드포인트로 적을 때의 메서드 자리. 경로는 명령 이름이다.
pub const TAURI_METHOD: &str = "TAURI";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointFact {
    pub method: String,
    pub path: String,
    pub handler: String,
    pub file: String,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiCallFact {
    pub method: String,
    /// `None` 이면 경로를 해석하지 못한 호출이다.
    pub path: Option<String>,
    /// 호스트·접두를 알 수 없어 경로의 끝부분만 아는 호출.
    pub suffix_only: bool,
    pub function: String,
    pub file: String,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableUse {
    pub file: String,
    pub function: String,
    pub line: u32,
    pub table: String,
    /// 비어 있으면 컬럼 미상이다.
    pub columns: Vec<String>,
    pub write: bool,
    pub confidence: Confidence,
}

/// 시그니처를 자르는 글자 수.
pub const SIGNATURE_MAX_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    Function,
    Method,
    Class,
    Interface,
    TypeAlias,
    Enum,
    Constant,
    Component,
    Hook,
}

impl SymbolKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SymbolKind::Function => "function",
            SymbolKind::Method => "method",
            SymbolKind::Class => "class",
            SymbolKind::Interface => "interface",
            SymbolKind::TypeAlias => "type_alias",
            SymbolKind::Enum => "enum",
            SymbolKind::Constant => "constant",
            SymbolKind::Component => "component",
            SymbolKind::Hook => "hook",
        }
    }
}

/// 파일 안의 이름 있는 선언 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolFact {
    pub file: String,
    /// 파일 안 이름. 메서드는 `Class.method`.
    pub name: String,
    pub kind: SymbolKind,
    pub signature: String,
    pub line: u32,
    pub end_line: u32,
    pub doc: String,
    pub exported: bool,
    /// 메서드면 클래스 이름, 아니면 빈 문자열.
    pub parent: String,
    /// 수신자를 몰라 풀지 못한 메서드 호출의 이름(중복 없음, 처음 나온 순서).
    pub unresolved_calls: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LinkKind {
    Uses,
    Extends,
    Overrides,
}

impl LinkKind {
    pub fn as_str(self) -> &'static str {
        match self {
            LinkKind::Uses => "USES",
            LinkKind::Extends => "EXTENDS",
            LinkKind::Overrides => "OVERRIDES",
        }
    }
}

/// 심볼 사이의 풀린 관계.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolLink {
    pub kind: LinkKind,
    pub file: String,
    /// 빈 문자열이면 모듈 수준 코드(파일에서 나가는 관계).
    pub from: String,
    pub to_file: String,
    pub to: String,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RepoFacts {
    pub files: Vec<String>,
    pub imports: Vec<(String, String)>,
    pub endpoints: Vec<EndpointFact>,
    pub api_calls: Vec<ApiCallFact>,
    pub table_uses: Vec<TableUse>,
    pub schema: Schema,
    pub problems: Vec<Problem>,
    pub symbols: Vec<SymbolFact>,
    pub links: Vec<SymbolLink>,
    /// (가져오는 파일, 가져온 파일): 통째로 가져와 풀 수 없게 쓰는 import.
    pub opaque_imports: Vec<(String, String)>,
    /// (재내보내는 파일, 원래 파일): `export * from`, `from x import *`.
    pub star_reexports: Vec<(String, String)>,
}

impl RepoFacts {
    pub fn merge(self, other: RepoFacts) -> RepoFacts {
        RepoFacts {
            files: [self.files, other.files].concat(),
            imports: [self.imports, other.imports].concat(),
            endpoints: [self.endpoints, other.endpoints].concat(),
            api_calls: [self.api_calls, other.api_calls].concat(),
            table_uses: [self.table_uses, other.table_uses].concat(),
            schema: Schema {
                tables: [self.schema.tables, other.schema.tables].concat(),
            },
            problems: [self.problems, other.problems].concat(),
            symbols: [self.symbols, other.symbols].concat(),
            links: [self.links, other.links].concat(),
            opaque_imports: [self.opaque_imports, other.opaque_imports].concat(),
            star_reexports: [self.star_reexports, other.star_reexports].concat(),
        }
    }
}

/// 경로를 비교할 수 있는 형태로 만든다: 쿼리 문자열을 버리고, 경로 매개변수
/// (`{id}`, `{id:int}`, `${id}`)를 `{}` 로 바꾸고, 끝의 `/` 를 뗀다.
pub fn normalize_path(raw: &str) -> String {
    let without_query = raw.split('?').next().unwrap_or("");
    let replaced = replace_params(without_query);
    let trimmed = replaced.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

fn replace_params(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut depth = 0usize;
    for ch in path.chars() {
        match ch {
            '{' => {
                if depth == 0 {
                    // `${…}` 의 `$` 는 매개변수 표기의 일부다.
                    if out.ends_with('$') {
                        out.pop();
                    }
                    out.push_str("{}");
                }
                depth += 1;
            }
            '}' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}
