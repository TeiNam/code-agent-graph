# real-graph Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 여러 git 레포에 걸친 앱의 연결(FE 호출 ↔ BE 엔드포인트 ↔ 테이블·컬럼)을 Relate 그래프 DB 에 담고, AI 가 "이걸 고치면 어디가 따라 바뀌어야 하나" 를 질의 한 번으로 얻게 하는 Rust CLI 겸 MCP 서버를 만든다.

**Architecture:** 단일 크레이트(`lib` + `bin`). 추출기가 소스에서 사실(`RepoFacts`)을 뽑고, 인덱서가 그것을 전역 스토어 `~/.real-graph/store/` 에 앱 단위로 통째 교체해 쓴다. 모든 명령은 요청마다 스토어를 열고 닫으며, `ops` 모듈이 CLI 와 MCP 가 함께 쓰는 유일한 진입점이다.

**Tech Stack:** Rust 1.100, `relate`(git 의존성, 임베디드 그래프 DB, Cypher), `tree-sitter` + `tree-sitter-python` + `tree-sitter-typescript`, `sqlparser`, `ignore`, `clap`, `rmcp`(+ `tokio`), `anyhow`. 테스트는 `tempfile`.

**Spec:** `docs/superpowers/specs/2026-12-02-real-graph-design.md`

## Global Constraints

- Relate 는 `https://github.com/relatedb/relate` 를 `rev = "59845e33b02b706e932dceb911abfaf698150b1a"` 로 고정한다. 스토어는 **디렉터리**다(`.rl` 파일 금지).
- 그 외 의존성은 `cargo add <crate>` 로 추가해 최신 안정 버전을 받는다. 알파·베타·rc 는 쓰지 않는다. 버전을 기억으로 적지 않는다.
- Cypher 에 값을 넣을 때는 **항상 매개변수**(`Params`)를 쓴다. 문자열을 이어 붙여 질의를 만들지 않는다.
- Relate 호출은 `src/store.rs` 안에만 둔다. 다른 모듈은 `Store::run` 만 쓴다.
- 낡았거나 빠진 연결을 완전한 것처럼 보여 주지 않는다. 해석하지 못한 것은 버리지 않고 `Problem` 으로 기록한다. 확신이 낮은 연결은 `Confidence::Low` 로 남긴다.
- 스토어 위치는 `home: &Path` 인자로 받는다. 환경변수 `REAL_GRAPH_HOME`(없으면 `~/.real-graph`)은 `src/main.rs` 에서만 읽는다.
- 코드 식별자는 영어(Rust 관례: `snake_case`, 타입은 `PascalCase`, 상수는 `UPPER_SNAKE_CASE`), 주석·문서·사용자에게 보이는 문구·커밋 메시지 본문은 한국어. 커밋 접두어는 `feat:` 등 영어.
- 함수 50줄 이하, 파일 800줄 이하. 값은 고치지 말고 새로 만들어 돌려준다. 오류는 삼키지 않는다(`anyhow::Result` 로 올린다).
- 원격이 없는 로컬 전용 레포이므로 `master` 에 바로 커밋한다. 커밋 메시지에 도구 표기(Co-Authored-By 등)를 넣지 않는다.
- `../english-note` 는 읽기만 한다. 그 안의 어떤 파일도 고치지 않는다.

## Review Focus

스펙이 암시하지만 놓치기 쉬운 다섯 가지. 각 줄의 테스트는 괄호 안 작업에 들어 있다.

1. **아무것도 가리키지 않는 대상.** `impact nosuch_table` 은 빈 결과가 아니라 오류여야 한다. 빈 결과는 "고쳐도 안전하다" 로 읽힌다. (Task 6)
2. **등록되지 않은 폴더에서 실행.** 빈 결과가 아니라 `real-graph add` 를 안내하는 오류. (Task 8)
3. **깨진 소스 파일.** 문법 오류가 있거나 UTF-8 이 아닌 파일 하나 때문에 인덱싱이 멈추지 않고, 그 파일이 `Problem` 으로 남는다. (Task 3)
4. **따옴표·줄바꿈이 든 값.** 기록 내용이나 경로에 `'`, `"`, 줄바꿈이 있어도 그대로 저장되고 그대로 나온다. (Task 7)
5. **import 순환.** `a → b → a` 가 있어도 `impact` 가 끝난다. (Task 6)

## File Structure

| 파일 | 책임 |
|---|---|
| `Cargo.toml` | 패키지 `real-graph`, `[lib] name = "real_graph"`, `[[bin]] name = "real-graph"` |
| `src/lib.rs` | 모듈 선언 |
| `src/store.rs` | Relate 열기·닫기·잠금 재시도·질의. Relate 를 아는 유일한 파일 |
| `src/model.rs` | 추출 결과 타입 (`Schema`, `RepoFacts` 등) |
| `src/extract/mod.rs` | 파일 걷기, 레포 하나 추출의 진입점 |
| `src/extract/sql.rs` | DDL → `Schema`, SQL 문자열 분석 |
| `src/extract/python.rs` | FastAPI 엔드포인트, import, SQL 문자열, DB 헬퍼 호출 |
| `src/extract/typescript.rs` | axios·fetch 호출, import |
| `src/registry.rs` | 앱·레포 등록과 조회, 프로젝트 식별 |
| `src/index.rs` | 지문, 낡음 판정, 그래프 쓰기, 호출 짝짓기, `status` |
| `src/impact.rs` | 대상 해석, 영향 범위 탐색, 출력 |
| `src/notes.rs` | 기록·삭제·검색, 안정 키 |
| `src/ops.rs` | CLI 와 MCP 가 함께 쓰는 명령. 스토어를 열고 닫는 유일한 곳 |
| `src/main.rs` | `clap` 인자 해석 → `ops` 호출 |
| `src/mcp.rs` | `rmcp` stdio 서버 → `ops` 호출 |
| `tests/fixtures/app/` | `repos.txt` + 작은 `be`·`fe` |
| `tests/common/mod.rs` | 픽스처를 임시 폴더에 복사하는 도우미 |
| `tests/*.rs` | 작업별 통합 테스트 |
| `.claude-plugin/plugin.json`, `.mcp.json`, `skills/real-graph/SKILL.md` | Claude Code 플러그인 |
| `README.md` | 설치·사용·Codex 설정 |

## 공통 정의

모든 작업이 따르는 식별자 규칙이다.

- **노드 `uid`** (체크아웃마다 다름): `"{repo_path}|{Label}|{name}"`. `name` 은 `File` → 레포 기준 경로, `Endpoint` → `"{METHOD} {path}"`, `ApiCall` → `"{file}:{line}"`, `Table` → 테이블 이름, `Column` → `"{table}.{column}"`. `Repo` 의 `uid` 는 절대 경로, `App` 의 `uid` 는 루트 절대 경로(묶음 앱은 `"group:{name}"`).
- **안정 키 `akey`** (체크아웃이 달라도 같음): `"{project}|{Label}|{name}"`. `project` 는 원격 URL 에서 끝의 `.git` 과 `/` 를 뗀 것, 원격이 없으면 레포 절대 경로. `App` 은 `"app:{name}|App|"`, `Repo` 는 `"{project}|Repo|"`.
- 추출한 모든 노드는 `uid`, `akey`, `repo`(레포 절대 경로), `app`(App `uid`) 속성을 가진다.
- **경로 정규화** `normalize_path(raw: &str) -> String`(`src/model.rs`): `?` 뒤를 버린다 → `{…}`(`{id}`, `{id:int}`)와 `${…}` 를 `{}` 로 바꾼다 → 끝의 `/` 를 뗀다(전체가 `/` 면 그대로) → 빈 문자열은 `/`.
- **의존 방향 관계**: `IMPORTS`, `HANDLED_IN`, `MAKES`, `CALLS`, `DECLARED_IN`, `READS`, `WRITES`. 상수 `DEPENDENCY_TYPES: [&str; 7]` 로 `src/model.rs` 에 둔다.

---

### Task 1: 프로젝트 뼈대와 스토어

**Files:**
- Create: `Cargo.toml`, `.gitignore`(`/target`), `src/lib.rs`, `src/store.rs`, `src/main.rs`(빈 `fn main() {}`)
- Test: `tests/store.rs`

**Interfaces:**
- Produces:
  - `pub use relate::Value;`
  - `pub type Params = std::collections::BTreeMap<String, Value>;`
  - `pub const LOCK_TIMEOUT: Duration` = 10초, `pub const LOCK_RETRY_INTERVAL: Duration` = 200ms
  - `pub struct Busy;` — `std::error::Error`, 표시 문구 `"다른 real-graph 프로세스가 스토어에 쓰는 중입니다"`
  - `pub fn store_dir(home: &Path) -> PathBuf` — `home/store`
  - `Store::open_write(home: &Path, timeout: Duration) -> anyhow::Result<Store>` — 없으면 만든다. `relate::Error::Locked` 면 `LOCK_RETRY_INTERVAL` 마다 다시 시도하고 `timeout` 을 넘으면 `Busy` 를 돌려준다
  - `Store::open_read(home: &Path) -> anyhow::Result<Option<Store>>` — `OpenMode::ReadOnly`. 스토어 폴더가 없으면 `Ok(None)`
  - `Store::run(&mut self, cypher: &str, params: Params) -> anyhow::Result<Vec<Vec<Value>>>`
  - `Store::transaction<T>(&mut self, f: impl FnOnce(&mut Store) -> anyhow::Result<T>) -> anyhow::Result<T>` — `f` 가 `Err` 면 롤백
  - `Store::close(self) -> anyhow::Result<()>` — 쓰기 핸들이면 체크포인트한다
  - `pub fn text(v: &Value) -> String`, `pub fn int(v: &Value) -> i64`, `pub fn params<const N: usize>(pairs: [(&str, Value); N]) -> Params`

Relate API 참고(스파이크에서 확인): `Database::open_with(uri, OpenOptions { mode, ..Default::default() })`, `db.connect() -> Result<Connection>`, `conn.query_with_params(cypher, BTreeMap<String, Value>) -> Result<QueryResult>`, `QueryResult.rows: Vec<Vec<Value>>`, `db.checkpoint()`. 명시적 트랜잭션 메서드 이름은 `relate` 크레이트의 `connection` 모듈에서 찾는다.

- [ ] **Step 1: 실패하는 테스트를 쓴다** (`tests/store.rs`)

```rust
#[test]
fn write_then_read_roundtrip() {
    let home = tempfile::tempdir().unwrap();
    let mut w = Store::open_write(home.path(), LOCK_TIMEOUT).unwrap();
    w.run("CREATE (:Probe {name: $n})", params([("n", Value::from("it's \"ok\"\n"))])).unwrap();
    w.close().unwrap();
    let mut r = Store::open_read(home.path()).unwrap().expect("스토어가 있어야 한다");
    let rows = r.run("MATCH (p:Probe) RETURN p.name", Params::new()).unwrap();
    assert_eq!(text(&rows[0][0]), "it's \"ok\"\n");
}

#[test]
fn open_read_without_store_is_none() {
    let home = tempfile::tempdir().unwrap();
    assert!(Store::open_read(home.path()).unwrap().is_none());
}

#[test]
fn second_writer_gets_busy_after_timeout() {
    let home = tempfile::tempdir().unwrap();
    let _held = Store::open_write(home.path(), LOCK_TIMEOUT).unwrap();
    let err = Store::open_write(home.path(), Duration::from_millis(500)).unwrap_err();
    assert!(err.downcast_ref::<Busy>().is_some());
}

#[test]
fn reader_opens_beside_writer() {
    let home = tempfile::tempdir().unwrap();
    Store::open_write(home.path(), LOCK_TIMEOUT).unwrap().close().unwrap();
    let _held = Store::open_write(home.path(), LOCK_TIMEOUT).unwrap();
    assert!(Store::open_read(home.path()).unwrap().is_some());
}

#[test]
fn failed_transaction_rolls_back() {
    let home = tempfile::tempdir().unwrap();
    let mut w = Store::open_write(home.path(), LOCK_TIMEOUT).unwrap();
    let r: anyhow::Result<()> = w.transaction(|s| {
        s.run("CREATE (:Probe {name: 'x'})", Params::new())?;
        anyhow::bail!("중단")
    });
    assert!(r.is_err());
    let rows = w.run("MATCH (p:Probe) RETURN count(p)", Params::new()).unwrap();
    assert_eq!(int(&rows[0][0]), 0);
}
```

`Value::from(&str)` 이 없으면 Relate 의 문자열 값 생성 방식에 맞춰 테스트와 `params` 를 고친다.

- [ ] **Step 2: 의존성을 넣고 테스트가 실패하는지 본다**

Run: `cargo add anyhow && cargo add --git https://github.com/relatedb/relate --rev 59845e33b02b706e932dceb911abfaf698150b1a relate && cargo add --dev tempfile && cargo test --test store`
Expected: `Store` 가 없어 컴파일 실패. git 의존성 자체가 받아지지 않으면 여기서 멈추고 보고한다(스펙의 미확인 항목).

- [ ] **Step 3: `src/store.rs` 를 구현한다**

`reader_opens_beside_writer` 가 한 프로세스 안에서 통과하지 않으면(스파이크는 서로 다른 프로세스로만 확인했다) 그 테스트를 `env!("CARGO_BIN_EXE_real-graph")` 자식 프로세스가 잠금을 쥐는 형태로 Task 8 의 `tests/cli.rs` 로 옮기고(자식 프로세스가 쓰기 핸들을 쥔 동안 다른 자식 프로세스의 `impact` 가 답하는지), 그 사실을 커밋 메시지에 적는다.

- [ ] **Step 4: 테스트가 통과하는지 본다**

Run: `cargo test --test store`
Expected: 5 passed

- [ ] **Step 5: 커밋**

```bash
git add Cargo.toml Cargo.lock .gitignore src tests docs
git commit -m "feat: Relate 스토어 열기·잠금 재시도·질의 래퍼 추가"
```

---

### Task 2: 픽스처, 사실 모델, SQL 추출

**Files:**
- Create: `src/model.rs`, `src/extract/mod.rs`, `src/extract/sql.rs`, `tests/common/mod.rs`, `tests/fixtures/app/**`
- Test: `tests/extract_sql.rs`

**픽스처** (`tests/fixtures/app/`). git 레포가 아닌 일반 폴더다.

`repos.txt`:
```
# <폴더> <원격 URL>
fe https://example.invalid/demo/demo-fe.git
be https://example.invalid/demo/demo-be.git
```

`be/sql/schema.sql`:
```sql
CREATE TABLE user (
  user_id BIGINT PRIMARY KEY,
  email VARCHAR(255) NOT NULL,
  nickname VARCHAR(50)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;

CREATE TABLE word (
  word_id BIGINT PRIMARY KEY,
  user_id BIGINT NOT NULL,
  text VARCHAR(100) NOT NULL,
  created_at DATETIME
) ENGINE=InnoDB;
```

`word.created_at` 은 일부러 어떤 코드도 이름으로 쓰지 않는 컬럼이다(컬럼 미상 연결 확인용). 나머지 픽스처 파일은 Task 3·4 에서 만든다.

**Interfaces:**
- Produces (`src/model.rs`, 모두 `#[derive(Debug, Clone, PartialEq, Eq)]`):

```rust
pub enum Confidence { High, Low }
pub struct ColumnDef { pub name: String, pub sql_type: String }
pub struct TableDecl { pub table: String, pub columns: Vec<ColumnDef>, pub file: String, pub line: u32 }
pub struct Schema { pub tables: Vec<TableDecl> }          // 레포 하나의 DDL
pub struct KnownTables(pub BTreeMap<String, Vec<String>>); // 앱 전체: 테이블 → 컬럼 이름
pub struct Problem { pub kind: ProblemKind, pub file: String, pub line: u32, pub what: String }
pub enum ProblemKind { ParseFailure, UnresolvedCall, UnresolvedImport, UnmatchedCall, UnmatchedEndpoint }
pub struct EndpointFact { pub method: String, pub path: String, pub handler: String, pub file: String, pub line: u32 }
pub struct ApiCallFact { pub method: String, pub path: Option<String>, pub suffix_only: bool,
                         pub function: String, pub file: String, pub line: u32 }
pub struct TableUse { pub file: String, pub function: String, pub line: u32, pub table: String,
                      pub columns: Vec<String>, pub write: bool, pub confidence: Confidence }
pub struct RepoFacts { pub files: Vec<String>, pub imports: Vec<(String, String)>,
                       pub endpoints: Vec<EndpointFact>, pub api_calls: Vec<ApiCallFact>,
                       pub table_uses: Vec<TableUse>, pub schema: Schema, pub problems: Vec<Problem> }
pub fn normalize_path(raw: &str) -> String;
pub const DEPENDENCY_TYPES: [&str; 7];
```

  `ApiCallFact.path == None` 은 미해석 호출이다. `TableUse.columns` 가 비어 있으면 컬럼 미상이다. `method` 는 대문자. `impl RepoFacts { pub fn merge(self, other: RepoFacts) -> RepoFacts }`.

- Produces (`src/extract/mod.rs`): `pub const SOURCE_EXTENSIONS: [&str; 4] = ["py", "ts", "tsx", "sql"];`, `pub fn walk(root: &Path) -> anyhow::Result<Vec<String>>` — `SOURCE_EXTENSIONS` 인 파일의 레포 기준 경로(`/` 구분, 정렬). `ignore::WalkBuilder` 에 **`.parents(false)`** 를 준다. english-note 홈의 `.gitignore` 가 `fe/`·`be/` 를 무시하므로, 상위 폴더의 규칙을 읽으면 레포 전체가 빠진다.
- Produces (`src/extract/sql.rs`):
  - `pub fn read_schema(root: &Path, files: &[String]) -> (Schema, Vec<Problem>)` — `.sql` 파일의 `CREATE TABLE`. `sqlparser` 의 MySQL 방언으로 문장 단위 파싱. 실패한 문장은 `ProblemKind::ParseFailure`
  - `pub fn known_tables(schemas: &[&Schema]) -> KnownTables`
  - `pub fn is_sql(text: &str) -> bool` — 앞뒤 공백을 뗀 뒤 대소문자 무시하고 `SELECT`, `INSERT`, `UPDATE`, `DELETE`, `REPLACE`, `WITH` 로 시작하면 참
  - `pub fn analyze_sql(sql: &str, known: &KnownTables) -> Vec<SqlUse>`, `pub struct SqlUse { pub table: String, pub columns: Vec<String>, pub write: bool, pub confidence: Confidence }`
- Produces (`tests/common/mod.rs`): `pub fn fixture() -> tempfile::TempDir` — `tests/fixtures/app` 을 임시 폴더의 `app/` 으로 복사. `pub fn app_root(dir: &TempDir) -> PathBuf`.

`analyze_sql` 의 규칙 (AST 가 아니라 `sqlparser` 의 **토크나이저**를 쓴다. f-string 조각이나 `%s` 자리표시자가 섞인 SQL 은 파싱되지 않지만 토큰화는 된다):

1. 토큰화에 성공하면: 단어 토큰 중 알려진 테이블 이름과 같은 것이 대상 테이블이다. `write` 는 첫 키워드가 `SELECT`·`WITH` 가 아니면 참. 각 테이블에 대해, 단어 토큰 중 그 테이블의 컬럼 이름과 같은 것을 처음 나온 순서대로 중복 없이 `columns` 로 한다. `*` 토큰이 있거나 일치하는 컬럼이 없으면 `columns` 를 비운다. `Confidence::High`.
2. 토큰화에 실패하면: 알려진 테이블 이름이 단어 경계로 문자열에 나오는 것마다 `columns` 비움, `write` 는 1 과 같은 규칙을 문자열 앞머리로 판정, `Confidence::Low`.
3. 테이블이 하나도 안 나오면 빈 `Vec`.

- [ ] **Step 1: 실패하는 테스트를 쓴다** (`tests/extract_sql.rs`)

```rust
fn known() -> KnownTables {
    let dir = common::fixture();
    let root = common::app_root(&dir).join("be");
    let (schema, problems) = read_schema(&root, &walk(&root).unwrap());
    assert!(problems.is_empty());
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
    let u = analyze_sql("SELECT user_id, nickname FROM user WHERE user_id = %s", &known());
    assert_eq!(u, [SqlUse { table: "user".into(), columns: vec!["user_id".into(), "nickname".into()],
                            write: false, confidence: Confidence::High }]);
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
    assert!(walk(&common::app_root(&dir).join("be")).unwrap().contains(&"sql/schema.sql".to_string()));
}

#[test]
fn normalizes_paths() {
    assert_eq!(normalize_path("/words/{word_id:int}/"), "/words/{}");
    assert_eq!(normalize_path("/words/${id}?page=${p}"), "/words/{}");
    assert_eq!(normalize_path(""), "/");
}
```

- [ ] **Step 2: 실패를 확인한다** — Run: `cargo add sqlparser ignore && cargo test --test extract_sql` / Expected: 컴파일 실패
- [ ] **Step 3: `src/model.rs`, `src/extract/mod.rs`, `src/extract/sql.rs`, `tests/common/mod.rs` 를 구현한다**
- [ ] **Step 4: 통과를 확인한다** — Run: `cargo test --test extract_sql` / Expected: 9 passed
- [ ] **Step 5: 커밋** — `git add -A && git commit -m "feat: 사실 모델과 MySQL DDL·SQL 문자열 추출 추가"`

---

### Task 3: Python 추출기

**Files:**
- Create: `src/extract/python.rs`, 픽스처 `be/**`
- Test: `tests/extract_python.rs`

**픽스처** (`tests/fixtures/app/be/`):

`main.py`:
```python
from fastapi import FastAPI
from apis.routes.v2 import v2_router

app = FastAPI()
app.include_router(v2_router)
```

`apis/routes/v2/__init__.py`:
```python
from fastapi import APIRouter
from .auth import router as auth_router
from .word import router as word_router

v2_router = APIRouter(prefix="/api/v2")
v2_router.include_router(auth_router)
v2_router.include_router(word_router)
```

`apis/routes/v2/auth.py`:
```python
from fastapi import APIRouter
from services.auth_service import AuthService

router = APIRouter(
    prefix="/auth",
    tags=["auth"],
)


@router.get(
    "/me",
    summary="내 정보",
)
async def get_me():
    return AuthService().get_me(1)
```

`apis/routes/v2/word.py`:
```python
from fastapi import APIRouter
from services.word_service import WordService

router = APIRouter(prefix="/words")


@router.get("")
async def list_words():
    return WordService().list_words(1)


@router.post("/{word_id}/stream")
async def stream_word(word_id: int):
    return WordService().list_words(word_id)


@router.delete("/{word_id}")
async def delete_word(word_id: int):
    return WordService().remove(word_id)


@router.get("/export")
async def export_words():
    return []
```

`services/auth_service.py`:
```python
from utils.db import Db


class AuthService:
    def __init__(self):
        self.db = Db()

    def get_me(self, user_id):
        return self.db.execute_raw_query(
            """
            SELECT user_id, nickname
            FROM user
            WHERE user_id = %s
            """,
            (user_id,),
        )
```

`services/word_service.py`:
```python
from utils.db import Db


class WordService:
    def __init__(self):
        self.db = Db()

    def add(self, user_id, text):
        return self.db.insert("word", {"text": text, "user_id": user_id})

    def list_words(self, user_id):
        cond = {"user_id": user_id}
        return self.db.select("word", where=cond)

    def remove(self, word_id):
        return self.db.delete("word", where={"word_id": word_id})

    def log(self, items):
        return items.insert("not_a_table", {})
```

`utils/db.py`:
```python
class Db:
    def execute_raw_query(self, sql, args=None):
        return []
```

`/words/export` 는 일부러 FE 에서 부르지 않는 엔드포인트다(짝 없는 엔드포인트 확인용).

**Interfaces:**
- Consumes: `model::*`, `extract::sql::{is_sql, analyze_sql}`
- Produces: `pub fn extract(root: &Path, files: &[String], known: &KnownTables) -> RepoFacts` — `.py` 파일만 본다. `schema` 는 빈 값으로 둔다.

규칙:

- **import → 파일.** `from a.b import c` / `import a.b`: 레포 루트 기준 `a/b.py`, `a/b/__init__.py`, `a/b/c.py`, `a/b/c/__init__.py` 중 `files` 에 있는 것. 상대 import(`from .x import y`)는 현재 파일의 폴더 기준. 풀리지 않는 것은 외부 패키지로 보고 버린다.
- **라우터.** `NAME = APIRouter(prefix="…")` 를 (파일, 변수, 접두)로 모은다. `prefix` 가 없으면 `""`. `P.include_router(C, prefix="…")` 를 (부모, 자식, 포함 접두)로 모은다. `C` 는 그 파일의 import 를 따라 (파일, 원래 변수 이름)으로 푼다(`import … as` 포함). 부모가 `APIRouter` 변수가 아니면(예: `FastAPI()` 인 `app`) 부모 접두는 `""` 다. 라우터의 전체 접두 = 부모의 전체 접두 + 포함 접두 + 자기 접두. 어디에도 포함되지 않은 라우터는 자기 접두만 쓴다.
- **엔드포인트.** `@R.<get|post|put|patch|delete>(첫 인자, …)` 가 붙은 함수. 첫 인자가 문자열 리터럴이면 `path = normalize_path(전체 접두 + 인자)`, `handler` 는 함수 이름, `line` 은 데코레이터 줄. 첫 인자가 리터럴이 아니면 `ProblemKind::ParseFailure`.
- **SQL 문자열.** 문자열 리터럴(삼중 따옴표, f-string 포함) 중 `is_sql` 인 것을 `analyze_sql` 에 넘겨 `TableUse` 로 만든다. f-string 의 `{…}` 부분은 공백 하나로 바꿔 넘긴다. `function` 은 감싸는 가장 가까운 함수 이름(없으면 `""`), `line` 은 문자열 시작 줄.
- **DB 헬퍼 호출.** `X.<select|insert|update|delete>(…)` 형태이고 첫 위치 인자가 `known` 에 있는 테이블 이름과 같은 문자열 리터럴인 호출. `write` 는 `select` 가 아니면 참. 인자 중 dict 리터럴(위치 인자, 키워드 인자 모두)의 문자열 키 가운데 그 테이블의 컬럼인 것을 `columns` 로 한다. 하나도 없으면 비운다. `Confidence::High`.
- **깨진 파일.** UTF-8 로 읽히지 않으면 `ProblemKind::ParseFailure`(`what: "UTF-8 이 아님"`)를 남기고 건너뛴다. tree-sitter 트리에 오류 노드가 있으면 `ProblemKind::ParseFailure`(`what: "문법 오류"`)를 남기되 **읽힌 부분에서는 계속 추출한다.**

- [ ] **Step 1: 실패하는 테스트를 쓴다** (`tests/extract_python.rs`)

```rust
fn facts(dir: &tempfile::TempDir) -> RepoFacts {
    let root = common::app_root(dir).join("be");
    let files = walk(&root).unwrap();
    let (schema, _) = read_schema(&root, &files);
    python::extract(&root, &files, &known_tables(&[&schema]))
}

#[test]
fn endpoints_get_the_full_prefix_chain() {
    let f = facts(&common::fixture());
    let got: Vec<_> = f.endpoints.iter().map(|e| format!("{} {} {}", e.method, e.path, e.handler)).collect();
    assert_eq!(got, [
        "GET /api/v2/auth/me get_me",
        "GET /api/v2/words list_words",
        "POST /api/v2/words/{}/stream stream_word",
        "DELETE /api/v2/words/{} delete_word",
        "GET /api/v2/words/export export_words",
    ]);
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
        assert!(f.imports.contains(&(edge.0.into(), edge.1.into())), "{edge:?}");
    }
    assert!(!f.imports.iter().any(|(_, to)| to.contains("fastapi")));
}

#[test]
fn raw_sql_becomes_column_level_reads() {
    let f = facts(&common::fixture());
    let u = f.table_uses.iter().find(|u| u.file == "services/auth_service.py").unwrap();
    assert_eq!((u.table.as_str(), u.function.as_str(), u.write), ("user", "get_me", false));
    assert_eq!(u.columns, ["user_id", "nickname"]);
}

#[test]
fn helper_calls_become_table_uses() {
    let f = facts(&common::fixture());
    let of = |func: &str| f.table_uses.iter().find(|u| u.function == func).unwrap().clone();
    assert_eq!((of("add").write, of("add").columns), (true, vec!["text".to_string(), "user_id".to_string()]));
    assert_eq!((of("list_words").write, of("list_words").columns.is_empty()), (false, true));
    assert_eq!(of("remove").columns, ["word_id"]);
    assert!(!f.table_uses.iter().any(|u| u.function == "log"));
}

#[test]
fn broken_files_are_problems_and_extraction_continues() {
    let dir = common::fixture();
    let be = common::app_root(&dir).join("be");
    std::fs::write(be.join("services/bad_syntax.py"), "def broken(:\n    pass\n").unwrap();
    std::fs::write(be.join("services/bad_bytes.py"), [0xff, 0xfe, 0x00]).unwrap();
    let f = facts(&dir);
    assert_eq!(f.endpoints.len(), 5);
    let files: Vec<_> = f.problems.iter().filter(|p| p.kind == ProblemKind::ParseFailure).map(|p| p.file.as_str()).collect();
    assert!(files.contains(&"services/bad_syntax.py") && files.contains(&"services/bad_bytes.py"));
}
```

- [ ] **Step 2: 실패를 확인한다** — Run: `cargo add tree-sitter tree-sitter-python && cargo test --test extract_python` / Expected: 컴파일 실패
- [ ] **Step 3: `src/extract/python.rs` 를 구현한다.** 파일이 800줄에 가까워지면 라우터 해석을 `src/extract/python_routes.rs` 로 나눈다.
- [ ] **Step 4: 통과를 확인한다** — Run: `cargo test --test extract_python` / Expected: 5 passed
- [ ] **Step 5: 커밋** — `git add -A && git commit -m "feat: FastAPI 엔드포인트·import·DB 사용 추출 추가"`

---

### Task 4: TypeScript 추출기

**Files:**
- Create: `src/extract/typescript.rs`, 픽스처 `fe/**`
- Modify: `src/extract/mod.rs` (`repo` 추가)
- Test: `tests/extract_typescript.rs`

**픽스처** (`tests/fixtures/app/fe/`):

`src/config.ts`:
```ts
export const getApiUrl = () => 'http://localhost:8000';
export const cfg = { base: 'http://localhost:8000/api/v2' };
```

`src/api/client.ts`:
```ts
import axios from 'axios';
import { getApiUrl } from '../config';

const client = axios.create({
    baseURL: `${getApiUrl()}/api/v2`,
    timeout: 1000,
});

export default client;
```

`src/api/auth.ts`:
```ts
import client from './client';

export const getMe = async () => {
    const response = await client.get('/auth/me');
    return response.data;
};
```

`src/api/word.ts`:
```ts
import client from './client';
import { cfg } from '../config';

const buildUrl = (id: number) => `/words/${id}/detail`;

export const listWords = async () => client.get('/words');

export async function deleteWord(id: number) {
    return client.delete<void>(
        `/words/${id}`,
    );
}

export async function streamWord(id: number) {
    const baseUrl = cfg.base;
    return fetch(`${baseUrl}/words/${id}/stream`, { method: 'POST' });
}

export async function refresh() {
    const base = client.getUri();
    return fetch(`${base}/words?fresh=1`);
}

export const wordDetail = async (id: number) => client.get(buildUrl(id));

export const external = async () => fetch('https://example.invalid/status');
```

`src/pages/ProfilePage.tsx`:
```tsx
import { getMe } from '../api/auth';
import { helper } from './shared';

export const ProfilePage = () => <div onClick={() => getMe()}>{helper}</div>;
```

`src/pages/WordsPage.tsx`:
```tsx
import { listWords } from '../api/word';
import { helper } from './shared';
import { thing } from '@/missing/alias';

export const WordsPage = () => <div onClick={() => listWords()}>{helper}{thing}</div>;
```

`src/pages/shared.ts`:
```ts
import { other } from './cycle';
export const helper = 'h' + other;
```

`src/pages/cycle.ts`:
```ts
import { helper } from './shared';
export const other = 'o';
export const again = helper;
```

`shared.ts ↔ cycle.ts` 는 일부러 만든 import 순환이다.

**Interfaces:**
- Consumes: `model::*`
- Produces:
  - `pub fn extract(root: &Path, files: &[String]) -> RepoFacts` (`src/extract/typescript.rs`) — `.ts`·`.tsx` 만 본다
  - `pub fn repo(root: &Path, known: &KnownTables) -> anyhow::Result<RepoFacts>` (`src/extract/mod.rs`) — `walk` → `sql::read_schema` + `python::extract` + `typescript::extract` 를 `merge`
  - `pub fn schema_of(root: &Path) -> anyhow::Result<Schema>` (`src/extract/mod.rs`) — 인덱서가 `KnownTables` 를 먼저 만들 때 쓴다

규칙:

- **import → 파일.** `./`·`../` 로 시작하는 지정자를 현재 파일 기준으로 풀어 `X.ts`, `X.tsx`, `X/index.ts`, `X/index.tsx` 중 `files` 에 있는 것. `@/`, `~/`, `src/` 로 시작하는데 풀리지 않는 지정자는 `ProblemKind::UnresolvedImport`. 그 밖의 것은 외부 패키지로 보고 버린다.
- **클라이언트.** `const X = axios.create({ … baseURL: B … })` 를 (파일, 변수, 접두)로 모은다. `B` 가 문자열이면 그대로, 템플릿이면 맨 앞 `${…}` 를 버린 나머지가 접두다. `export default X` 면 그 파일의 기본 내보내기가 `X` 다. 다른 파일에서 import 한 식별자는 import 를 따라가 (기본 내보내기 또는 같은 이름의 변수)로 푼다. `axios` 자체는 접두가 `""` 인 클라이언트다.
- **클라이언트 호출.** `C.<get|post|put|patch|delete>(첫 인자, …)` 에서 `C` 가 클라이언트일 때(타입 인자 `<T>` 가 붙어도 같다). 첫 인자가 문자열·템플릿 리터럴이면 `path = Some(normalize_path(접두 + 인자))`, 아니면 `path = None` 이고 `ProblemKind::UnresolvedCall` 도 남긴다.
- **fetch 호출.** `fetch(URL, 옵션)`. `method` 는 옵션 객체 리터럴의 `method` 문자열, 없으면 `GET`.
  - URL 이 `/` 로 시작하는 문자열·템플릿 → 그대로 경로.
  - URL 템플릿이 `${v}` 로 시작하고, 같은 파일에 `const v = <클라이언트>.getUri()` 가 **뒤에 다른 호출이 붙지 않은 채** 있으면 → 클라이언트 접두 + 나머지.
  - 그 밖에 `${…}` 로 시작하는 템플릿 → 맨 앞 `${…}` 를 버린 나머지를 경로로 하고 `suffix_only = true`.
  - `http://`·`https://` 로 시작하는 리터럴은 외부 호출이므로 만들지 않는다.
  - 그 외(리터럴이 아님) → `path = None` + `ProblemKind::UnresolvedCall`.
- `function` 은 감싸는 가장 가까운 함수 선언 이름, 또는 화살표 함수가 대입된 변수 이름. `line` 은 호출 식이 시작하는 줄.
- 깨진 파일 처리는 Task 3 과 같다.

- [ ] **Step 1: 실패하는 테스트를 쓴다** (`tests/extract_typescript.rs`)

```rust
fn facts() -> RepoFacts {
    let dir = common::fixture();
    let root = common::app_root(&dir).join("fe");
    typescript::extract(&root, &walk(&root).unwrap())
}

#[test]
fn client_calls_get_the_base_url_without_host() {
    let f = facts();
    let call = |func: &str| f.api_calls.iter().find(|c| c.function == func).unwrap().clone();
    assert_eq!((call("getMe").method.as_str(), call("getMe").path.as_deref()), ("GET", Some("/api/v2/auth/me")));
    assert_eq!(call("listWords").path.as_deref(), Some("/api/v2/words"));
    assert_eq!((call("deleteWord").method.as_str(), call("deleteWord").path.as_deref()), ("DELETE", Some("/api/v2/words/{}")));
    assert_eq!(call("getMe").file, "src/api/auth.ts");
    assert_eq!(call("getMe").line, 4);
}

#[test]
fn fetch_with_unknown_base_is_suffix_only() {
    let c = facts().api_calls.into_iter().find(|c| c.function == "streamWord").unwrap();
    assert_eq!((c.method.as_str(), c.path.as_deref(), c.suffix_only), ("POST", Some("/words/{}/stream"), true));
}

#[test]
fn fetch_on_client_get_uri_resolves_fully() {
    let c = facts().api_calls.into_iter().find(|c| c.function == "refresh").unwrap();
    assert_eq!((c.method.as_str(), c.path.as_deref(), c.suffix_only), ("GET", Some("/api/v2/words"), false));
}

#[test]
fn non_literal_path_is_unresolved_and_reported() {
    let f = facts();
    let c = f.api_calls.iter().find(|c| c.function == "wordDetail").unwrap();
    assert_eq!(c.path, None);
    assert!(f.problems.iter().any(|p| p.kind == ProblemKind::UnresolvedCall && p.file == "src/api/word.ts"));
}

#[test]
fn external_fetch_is_not_an_api_call() {
    assert!(!facts().api_calls.iter().any(|c| c.function == "external"));
}

#[test]
fn imports_resolve_and_alias_misses_are_reported() {
    let f = facts();
    assert!(f.imports.contains(&("src/pages/ProfilePage.tsx".into(), "src/api/auth.ts".into())));
    assert!(f.imports.contains(&("src/api/auth.ts".into(), "src/api/client.ts".into())));
    assert!(f.imports.contains(&("src/pages/shared.ts".into(), "src/pages/cycle.ts".into())));
    assert!(f.problems.iter().any(|p| p.kind == ProblemKind::UnresolvedImport && p.what.contains("@/missing/alias")));
}
```

- [ ] **Step 2: 실패를 확인한다** — Run: `cargo add tree-sitter-typescript && cargo test --test extract_typescript` / Expected: 컴파일 실패
- [ ] **Step 3: `src/extract/typescript.rs` 와 `extract::repo`, `extract::schema_of` 를 구현한다**
- [ ] **Step 4: 통과를 확인한다** — Run: `cargo test` / Expected: 지금까지의 테스트 전부 통과
- [ ] **Step 5: 커밋** — `git add -A && git commit -m "feat: axios·fetch 호출과 TS import 추출 추가"`

---

### Task 5: 등록과 인덱싱

**Files:**
- Create: `src/registry.rs`, `src/index.rs`
- Modify: `tests/common/mod.rs` (`indexed` 추가)
- Test: `tests/index.rs`

**Interfaces:**
- Consumes: `Store`, `extract::{repo, schema_of}`, `extract::sql::known_tables`, `model::*`
- Produces (`src/registry.rs`):

```rust
pub struct RepoSpec { pub name: String, pub path: PathBuf, pub remote: Option<String> }
pub struct AppSpec { pub uid: String, pub name: String, pub root: Option<PathBuf>, pub repos: Vec<RepoSpec> }
pub struct RepoRef { pub name: String, pub path: PathBuf, pub project: String,
                     pub head_commit: String, pub fingerprint: String }
pub struct AppRef { pub uid: String, pub name: String, pub repos: Vec<RepoRef> }

pub fn discover(path: &Path) -> anyhow::Result<AppSpec>;
pub fn group(name: &str, paths: &[PathBuf]) -> anyhow::Result<AppSpec>;
pub fn project_of(repo: &RepoSpec) -> String;
pub fn save(store: &mut Store, app: &AppSpec) -> anyhow::Result<AppRef>;
pub fn app_for(store: &mut Store, cwd: &Path) -> anyhow::Result<Option<AppRef>>;
pub fn app_named(store: &mut Store, name: &str) -> anyhow::Result<Option<AppRef>>;
```

  - `discover`: 경로를 절대 경로로 정규화한다. `repos.txt` 가 있으면 앱 이름은 폴더 이름, 각 줄 `<폴더> <URL>`(`#` 주석과 빈 줄 무시)이 레포다. 없고 `.git` 이 있으면 레포 하나짜리 앱(이름은 폴더 이름). 둘 다 아니면 오류 `"{path} 는 repos.txt 도 없고 git 레포도 아닙니다"`. `repos.txt` 에 적힌 폴더가 없으면 오류 `"{폴더} 가 없습니다. bootstrap 을 먼저 실행하세요"`.
  - `remote`: `repos.txt` 의 URL → 없으면 `git -C <path> remote get-url origin` → 없으면 `None`.
  - `group`: `uid = "group:{name}"`, `root = None`, 레포 이름은 각 폴더 이름.
  - `save`: `App`·`Repo` 노드와 `HAS_REPO` 를 `MERGE` 한다. 같은 `uid` 로 다시 저장하면 레포 목록을 교체한다. 새 `Repo` 의 `fingerprint` 는 `""`.
  - `app_for`: `cwd` 의 조상인 `Repo.path` 중 가장 긴 것의 앱, 없으면 조상인 `App.root` 중 가장 긴 것.
  - `app_named`: 같은 이름이 여러 개면 오류 `"이름이 {name} 인 앱이 여러 개입니다: {루트 목록}"`.

- Produces (`src/index.rs`):

```rust
pub struct IndexSummary { pub files: usize, pub endpoints: usize, pub api_calls: usize,
                          pub matched_calls: usize, pub tables: usize, pub problems: usize }
pub struct Status { pub app: String, pub repos: Vec<RepoStatus>, pub problems: Vec<StoredProblem> }
pub struct RepoStatus { pub name: String, pub path: PathBuf, pub head_commit: String,
                        pub indexed_at: i64, pub stale: bool }
pub struct StoredProblem { pub repo: String, pub kind: String, pub file: String, pub line: u32, pub what: String }

pub fn fingerprint(root: &Path) -> String;
pub fn stale_repos(app: &AppRef) -> Vec<String>;
pub fn index_app(store: &mut Store, app: &AppRef) -> anyhow::Result<IndexSummary>;
pub fn status(store: &mut Store, app: &AppRef) -> anyhow::Result<Status>;
pub fn render_status(status: &Status) -> String;
```

  - `fingerprint`: `extract::walk` 의 각 파일에 대해 (경로, 크기, 수정 시각 나노초)를 순서대로 해시한 16진 문자열. 폴더가 없으면 `"missing"`.
  - `stale_repos`: 저장된 `fingerprint` 와 지금 값이 다른 레포의 이름.
  - `index_app`: 한 `Store::transaction` 안에서 (1) 앱의 모든 레포에서 `schema_of` → `known_tables`, (2) 레포마다 `extract::repo`, (3) `app` 속성이 이 앱인 추출 노드와 `Problem` 노드를 모두 지우고, (4) 새로 쓴다(`UNWIND $rows` 로 묶어서), (5) 호출을 짝짓고, (6) 각 `Repo` 의 `fingerprint`, `head_commit`(`git -C <path> rev-parse HEAD`, 실패하면 `""`), `indexed_at`(유닉스 초)을 갱신한다. 폴더가 없어진 레포는 건너뛰고 `Problem`(`kind: "ParseFailure"`, `what: "레포 폴더가 없음"`)을 남긴다.
  - **짝짓기.** `path` 가 있는 `ApiCall` 마다 같은 앱의 `Endpoint` 중 `method` 가 같고 (`suffix_only` 가 아니면 `path` 가 같은 것 → `CALLS {confidence: "high"}`, `suffix_only` 면 `Endpoint.path` 가 `ApiCall.path` 로 끝나는 것 전부 → `CALLS {confidence: "low"}`). 짝이 없는 `ApiCall`(`path` 있음)은 `UnmatchedCall`, 들어오는 `CALLS` 가 없는 `Endpoint` 는 `UnmatchedEndpoint` 로 `Problem` 을 남긴다.
  - **쓰는 노드·관계**는 스펙의 "그래프 모델" 표와 이 문서의 "공통 정의" 를 따른다. `TableUse.columns` 가 있으면 컬럼마다 `File → Column`, 비어 있으면 `File → Table` 에 `column_unknown: true`. `Problem` 노드는 `{app, repo, kind, file, line, what}`.
  - `matched_calls` 는 `CALLS` 가 하나 이상 생긴 `ApiCall` 수.

- [ ] **Step 1: 실패하는 테스트를 쓴다** (`tests/index.rs`)

```rust
// tests/common/mod.rs 에 둔다 (Task 6·7 도 쓴다)
pub fn indexed(dir: &tempfile::TempDir) -> (Store, AppRef, IndexSummary) {
    let mut store = Store::open_write(&dir.path().join("home"), LOCK_TIMEOUT).unwrap();
    let app = registry::save(&mut store, &registry::discover(&common::app_root(dir)).unwrap()).unwrap();
    let summary = index::index_app(&mut store, &app).unwrap();
    let app = registry::app_for(&mut store, &common::app_root(dir)).unwrap().unwrap();
    (store, app, summary)
}

#[test]
fn discover_reads_repos_txt() {
    let dir = common::fixture();
    let spec = registry::discover(&common::app_root(&dir)).unwrap();
    assert_eq!(spec.name, "app");
    assert_eq!(spec.repos.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["fe", "be"]);
    assert_eq!(registry::project_of(&spec.repos[1]), "https://example.invalid/demo/demo-be");
}

#[test]
fn discover_rejects_a_plain_folder() {
    let dir = tempfile::tempdir().unwrap();
    assert!(registry::discover(dir.path()).unwrap_err().to_string().contains("repos.txt"));
}

#[test]
fn index_counts_and_matches_calls() {
    let dir = common::fixture();
    let (_s, _app, sum) = common::indexed(&dir);
    assert_eq!((sum.endpoints, sum.api_calls, sum.matched_calls, sum.tables), (5, 6, 5, 2));
}

#[test]
fn cross_repo_calls_edges_exist() {
    let dir = common::fixture();
    let (mut s, _, _) = common::indexed(&dir);
    let rows = s.run(
        "MATCH (f:File)-[:MAKES]->(:ApiCall)-[c:CALLS]->(e:Endpoint) \
         RETURN f.path, e.method, e.path, c.confidence ORDER BY e.path, e.method", Params::new()).unwrap();
    let got: Vec<String> = rows.iter().map(|r| r.iter().map(text).collect::<Vec<_>>().join(" ")).collect();
    assert_eq!(got, [
        "src/api/auth.ts GET /api/v2/auth/me high",
        "src/api/word.ts GET /api/v2/words high",
        "src/api/word.ts GET /api/v2/words high",
        "src/api/word.ts DELETE /api/v2/words/{} high",
        "src/api/word.ts POST /api/v2/words/{}/stream low",
    ]);
}

#[test]
fn problems_list_what_could_not_be_linked() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let st = index::status(&mut s, &app).unwrap();
    let has = |kind: &str, needle: &str| st.problems.iter().any(|p| p.kind == kind && format!("{} {}", p.file, p.what).contains(needle));
    assert!(has("UnresolvedCall", "src/api/word.ts"));
    assert!(has("UnmatchedEndpoint", "/api/v2/words/export"));
    assert!(has("UnresolvedImport", "@/missing/alias"));
    assert!(st.repos.iter().all(|r| !r.stale));
    assert!(index::render_status(&st).contains("/api/v2/words/export"));
}

#[test]
fn group_binds_sibling_folders_into_one_app() {
    let dir = common::fixture();
    let root = common::app_root(&dir);
    let mut s = Store::open_write(&dir.path().join("home"), LOCK_TIMEOUT).unwrap();
    let spec = registry::group("demo", &[root.join("be"), root.join("fe")]).unwrap();
    assert_eq!((spec.uid.as_str(), spec.root.is_none()), ("group:demo", true));
    let app = registry::save(&mut s, &spec).unwrap();
    assert_eq!(index::index_app(&mut s, &app).unwrap().matched_calls, 5);
    assert_eq!(registry::app_for(&mut s, &root.join("be/services")).unwrap().unwrap().name, "demo");
}

#[test]
fn editing_a_file_makes_the_repo_stale_and_reindex_replaces() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    assert!(index::stale_repos(&app).is_empty());
    let svc = common::app_root(&dir).join("be/services/auth_service.py");
    std::fs::write(&svc, std::fs::read_to_string(&svc).unwrap().replace("user_id, nickname", "user_id, email")).unwrap();
    assert_eq!(index::stale_repos(&app), ["be"]);
    index::index_app(&mut s, &app).unwrap();
    let rows = s.run("MATCH (:File {path: 'services/auth_service.py'})-[:READS]->(c:Column) RETURN c.name ORDER BY c.name", Params::new()).unwrap();
    assert_eq!(rows.iter().map(|r| text(&r[0])).collect::<Vec<_>>(), ["email", "user_id"]);
    let files = s.run("MATCH (f:File) RETURN count(f)", Params::new()).unwrap();
    assert_eq!(int(&files[0][0]), 16);
}

#[test]
fn a_deleted_repo_folder_is_reported_not_fatal() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    std::fs::remove_dir_all(common::app_root(&dir).join("fe")).unwrap();
    index::index_app(&mut s, &app).unwrap();
    let st = index::status(&mut s, &app).unwrap();
    assert!(st.problems.iter().any(|p| p.repo == "fe" && p.what.contains("레포 폴더가 없음")));
}

#[test]
fn app_for_finds_the_app_from_inside_a_repo() {
    let dir = common::fixture();
    let (mut s, _, _) = common::indexed(&dir);
    let app = registry::app_for(&mut s, &common::app_root(&dir).join("be/services")).unwrap().unwrap();
    assert_eq!(app.name, "app");
    assert!(registry::app_for(&mut s, dir.path()).unwrap().is_none());
}
```

  `api_calls` 6 = `getMe`, `listWords`, `deleteWord`, `streamWord`, `refresh`, `wordDetail`. `matched_calls` 5 = `wordDetail` 을 뺀 것. `File` 16 = `be` 8개(`.py` 7 + `.sql` 1) + `fe` 8개. 픽스처를 바꾸면 이 숫자도 함께 고친다.

- [ ] **Step 2: 실패를 확인한다** — Run: `cargo test --test index` / Expected: 컴파일 실패
- [ ] **Step 3: `src/registry.rs`, `src/index.rs` 를 구현한다**
- [ ] **Step 4: 통과를 확인한다** — Run: `cargo test --test index` / Expected: 9 passed
- [ ] **Step 5: 커밋** — `git add -A && git commit -m "feat: 앱 등록과 그래프 인덱싱·호출 짝짓기 추가"`

---

### Task 6: 영향 범위 조회

**Files:**
- Create: `src/impact.rs`
- Test: `tests/impact.rs`

**Interfaces:**
- Consumes: `Store`, `AppRef`, `model::{Confidence, DEPENDENCY_TYPES, normalize_path}`
- Produces:

```rust
pub enum Target {
    Endpoint { method: String, path: String },
    File { repo: String, path: String },   // repo 는 레포 이름
    Table(String),
    Column { table: String, column: String },
    Repo(String),
    App,
}
pub struct Hit { pub repo: String, pub label: String, pub name: String, pub file: String,
                 pub line: Option<u32>, pub distance: u32, pub confidence: Confidence,
                 pub column_unknown: bool, pub via: String }
pub struct RepoCoverage { pub name: String, pub head_commit: String, pub indexed_at: i64 }
pub struct Coverage { pub repos: Vec<RepoCoverage>, pub stale: Vec<String>,
                      pub unresolved_calls: usize, pub unmatched_calls: usize,
                      pub unmatched_endpoints: usize, pub unresolved_imports: usize,
                      pub parse_failures: usize }
pub struct ImpactReport { pub target: String, pub dependents: Vec<Hit>, pub dependencies: Vec<Hit>,
                          pub notes: Vec<crate::notes::NoteView>, pub coverage: Coverage }

pub fn parse_target(store: &mut Store, app: &AppRef, cwd: &Path, raw: &str) -> anyhow::Result<Target>;
pub fn target_uids(store: &mut Store, app: &AppRef, target: &Target) -> anyhow::Result<Vec<String>>;
pub fn impact(store: &mut Store, app: &AppRef, target: &Target, stale: Vec<String>) -> anyhow::Result<ImpactReport>;
pub fn render(report: &ImpactReport) -> String;
pub const MAX_HITS_SHOWN: usize = 200;
```

  `notes::NoteView` 는 Task 7 에서 만든다. 이 작업에서는 `src/notes.rs` 에 `pub struct NoteView { pub id: String, pub kind: String, pub text: String, pub targets: Vec<String>, pub created_at: i64 }` 만 두고 `ImpactReport.notes` 는 빈 `Vec` 으로 채운다.

`parse_target` 의 순서:

1. `app` → `Target::App`. `repo:<이름>` → `Target::Repo`(앱에 그 레포가 없으면 오류).
2. `<METHOD> <경로>`(METHOD 는 대소문자 무시 `GET|POST|PUT|PATCH|DELETE`) → `Target::Endpoint`, 경로는 `normalize_path`.
3. 파일: `raw` 를 `cwd` 기준 절대 경로로 풀어 앱의 어느 `Repo.path` 아래이면 그 레포 기준 경로로, 아니면 `raw` 자체를 `<레포 이름>/<경로>` 또는 레포 기준 경로로 보고, `File` 노드가 **정확히 하나** 일치하면 `Target::File`. 여럿이면 오류 `"{raw} 가 여러 파일과 일치합니다: …"`.
4. `<테이블>.<컬럼>` 또는 `<테이블>` 이 그래프에 있으면 `Target::Column`/`Target::Table`.
5. 위에서 해석은 됐지만 그래프에 그 노드가 없거나, 아무것도 아니면 오류 `"대상 '{raw}' 을(를) 찾지 못했습니다. search 로 이름을 확인하세요."`

`impact` 의 탐색:

- 시작 집합은 `target_uids`: `Table` 은 테이블과 그 컬럼 전부, `Repo` 는 레포의 `File` 전부, `App` 은 앱의 `File` 전부, 나머지는 노드 하나.
- **dependents**(따라 고칠 곳): 시작 집합에서 `DEPENDENCY_TYPES` 관계를 **거꾸로** 한 단계씩 넓힌다. 단계마다 질의 하나(`MATCH (a)<-[r]-(b) WHERE a.uid IN $uids AND type(r) IN $types RETURN …`)를 쓰고, 이미 본 `uid` 는 다시 넣지 않는다(순환 방지). 새 노드가 없으면 멈춘다.
- **dependencies**(이 대상이 기대는 곳): 같은 방식으로 **정방향**.
- `distance` 는 단계 수. `confidence` 는 거쳐 온 관계 중 하나라도 `low` 면 `Low`. `via` 는 그 노드에 처음 닿게 한 관계와 직전 노드(예: `"READS ← services/auth_service.py"`).
- `Target::Column` 은 추가로, 그 테이블에 `column_unknown: true` 로 이어진 `File` 들을 `distance: 1`, `column_unknown: true` 로 dependents 에 넣고 거기서부터도 넓힌다. 같은 노드에 컬럼을 아는 경로로도 닿으면 `column_unknown` 은 `false` 다.
- `Hit.file`/`line`: `File` 은 자기 경로, `Endpoint`·`ApiCall` 은 `HANDLED_IN`/`MAKES` 로 이어진 파일과 자기 `line`, `Table`·`Column` 은 `DECLARED_IN` 파일.
- `Coverage` 는 `Repo` 노드와 `Problem` 노드 수에서 채운다. `stale` 은 인자를 그대로 넣는다.

`render` 형식 (한국어, 레포별로 묶고 `distance` 오름차순, `MAX_HITS_SHOWN` 을 넘으면 `"… 외 N개"`):

```
대상: user.nickname

따라 확인할 곳 (이 대상에 의존)
  be
    services/auth_service.py:9  [File] ← READS
    GET /api/v2/auth/me  apis/routes/v2/auth.py:10  [Endpoint]
  fe
    src/api/auth.ts:4  [ApiCall]
    src/pages/ProfilePage.tsx  [File]

이 대상이 의존하는 곳
  be
    sql/schema.sql:1  [Table user]

기록
  (없음)

범위
  be @ <커밋 또는 "git 아님">  fe @ …
  미해석 호출 1 · 짝 없는 호출 0 · 짝 없는 엔드포인트 1 · 미해석 import 1 · 파싱 실패 0
```

  `low` 인 줄 끝에는 ` (확신 낮음)`, `column_unknown` 인 줄 끝에는 ` (컬럼 미상)` 을 붙인다. `coverage.stale` 이 있으면 범위 맨 위에 `⚠ 낡음: be — 인덱스가 현재 파일과 다릅니다. 이 레포는 직접 확인하세요.` 를 넣는다.

- [ ] **Step 1: 실패하는 테스트를 쓴다** (`tests/impact.rs`)

```rust
fn report(dir: &tempfile::TempDir, raw: &str) -> ImpactReport {
    let (mut s, app, _) = common::indexed(dir);
    let t = impact::parse_target(&mut s, &app, &common::app_root(dir), raw).unwrap();
    impact::impact(&mut s, &app, &t, vec![]).unwrap()
}
fn files(hits: &[Hit]) -> Vec<String> {
    let mut v: Vec<_> = hits.iter().map(|h| format!("{}/{}", h.repo, h.file)).collect();
    v.sort(); v.dedup(); v
}

#[test]
fn column_change_reaches_the_frontend_page() {
    let dir = common::fixture();
    let r = report(&dir, "user.nickname");
    let f = files(&r.dependents);
    for must in ["be/services/auth_service.py", "be/apis/routes/v2/auth.py", "fe/src/api/auth.ts", "fe/src/pages/ProfilePage.tsx"] {
        assert!(f.contains(&must.to_string()), "{must} 가 빠짐: {f:?}");
    }
    assert!(!f.contains(&"fe/src/pages/WordsPage.tsx".to_string()));
    assert!(r.dependents.iter().any(|h| h.label == "Endpoint" && h.name == "GET /api/v2/auth/me"));
}

#[test]
fn column_query_includes_table_level_uses_marked_unknown() {
    let dir = common::fixture();
    let r = report(&dir, "word.created_at");
    let unknown: Vec<_> = r.dependents.iter().filter(|h| h.column_unknown).map(|h| h.file.as_str()).collect();
    assert!(unknown.contains(&"services/word_service.py"));
    assert!(report(&dir, "word.text").dependents.iter().any(|h| h.file == "services/word_service.py" && !h.column_unknown));
}

#[test]
fn table_only_used_through_helpers_is_found() {
    let dir = common::fixture();
    let f = files(&report(&dir, "word").dependents);
    assert!(f.contains(&"be/services/word_service.py".to_string()));
    assert!(f.contains(&"fe/src/pages/WordsPage.tsx".to_string()));
}

#[test]
fn frontend_file_lists_what_it_depends_on() {
    let dir = common::fixture();
    let r = report(&dir, "fe/src/api/auth.ts");
    assert!(r.dependencies.iter().any(|h| h.label == "Endpoint" && h.name == "GET /api/v2/auth/me"));
    assert!(r.dependencies.iter().any(|h| h.label == "Column" && h.name == "user.nickname"));
}

#[test]
fn suffix_matched_link_is_low_confidence() {
    let dir = common::fixture();
    let r = report(&dir, "POST /api/v2/words/{word_id}/stream");
    let hit = r.dependents.iter().find(|h| h.label == "ApiCall").unwrap();
    assert_eq!(hit.confidence, Confidence::Low);
}

#[test]
fn import_cycle_terminates() {
    let dir = common::fixture();
    let f = files(&report(&dir, "fe/src/pages/cycle.ts").dependents);
    assert!(f.contains(&"fe/src/pages/shared.ts".to_string()));
    assert!(f.contains(&"fe/src/pages/ProfilePage.tsx".to_string()));
}

#[test]
fn unknown_target_is_an_error_not_an_empty_report() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let err = impact::parse_target(&mut s, &app, &common::app_root(&dir), "nosuch_table").unwrap_err();
    assert!(err.to_string().contains("찾지 못했습니다"));
    let err = impact::parse_target(&mut s, &app, &common::app_root(&dir), "GET /api/v2/nope").unwrap_err();
    assert!(err.to_string().contains("찾지 못했습니다"));
}

#[test]
fn coverage_and_render_state_the_limits() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let t = impact::parse_target(&mut s, &app, &common::app_root(&dir), "user.nickname").unwrap();
    let r = impact::impact(&mut s, &app, &t, vec!["be".into()]).unwrap();
    assert_eq!((r.coverage.unresolved_calls, r.coverage.unmatched_endpoints), (1, 1));
    let text = impact::render(&r);
    assert!(text.contains("낡음: be"));
    assert!(text.contains("src/pages/ProfilePage.tsx"));
    assert!(text.contains("미해석 호출 1"));
}
```

  "등록되지 않은 폴더" 는 `ops` 의 책임이라 Task 8 의 테스트에 있다.

- [ ] **Step 2: 실패를 확인한다** — Run: `cargo test --test impact` / Expected: 컴파일 실패
- [ ] **Step 3: `src/impact.rs` 를 구현한다**
- [ ] **Step 4: 통과를 확인한다** — Run: `cargo test` / Expected: 전부 통과
- [ ] **Step 5: 커밋** — `git add -A && git commit -m "feat: 레포를 넘는 영향 범위 조회 추가"`

---

### Task 7: 기록, 삭제, 검색

**Files:**
- Modify: `src/notes.rs`, `src/impact.rs`(`impact` 가 `notes` 를 채운다), `src/index.rs`(`Status` 에 `orphan_notes: Vec<NoteView>` 추가, `render_status` 에 표시)
- Test: `tests/notes.rs`

**Interfaces:**
- Consumes: `Store`, `AppRef`, `impact::{Target, target_uids}`
- Produces:

```rust
pub enum NoteKind { Rule, Pitfall, Review, Summary }   // 문자열: "rule" | "pitfall" | "review" | "summary"
impl std::str::FromStr for NoteKind;                    // 그 밖의 값은 오류 "kind 는 rule, pitfall, review, summary 중 하나입니다"
pub struct SearchHit { pub label: String, pub repo: String, pub name: String, pub target: String }

pub fn anchor_keys(store: &mut Store, app: &AppRef, target: &Target) -> anyhow::Result<Vec<String>>;
pub fn add_note(store: &mut Store, app: &AppRef, targets: &[Target], text: &str, kind: NoteKind) -> anyhow::Result<String>;
pub fn forget(store: &mut Store, id: &str) -> anyhow::Result<bool>;
pub fn notes_for(store: &mut Store, akeys: &[String]) -> anyhow::Result<Vec<NoteView>>;
pub fn orphans(store: &mut Store, app: &AppRef) -> anyhow::Result<Vec<NoteView>>;
pub fn search(store: &mut Store, app: &AppRef, query: &str) -> anyhow::Result<Vec<SearchHit>>;
pub const SEARCH_LIMIT: usize = 50;
```

  - 저장 형태: `(:Note {id, kind, text, created_at})-[:ABOUT]->(:Anchor {key})`. `Anchor` 는 `key` 로 `MERGE` 한다. `Note`·`Anchor` 는 `app`·`repo` 속성이 없으므로 재인덱싱 때 지워지지 않는다.
  - `anchor_keys`: 대상 노드의 `akey`(`Table` 은 테이블 하나의 키만, 컬럼으로 넓히지 않는다). `App` 은 `"app:{name}|App|"`.
  - `add_note`: `text` 가 공백뿐이면 오류. `id` 는 8자리 16진수(생성 시각 나노초와 내용의 해시). 돌려주는 값은 `id`.
  - `forget`: 그 `Note` 와 `ABOUT` 을 지우고, 더는 `Note` 가 없는 `Anchor` 도 지운다. 없는 `id` 면 `false`.
  - `impact` 는 시작 집합 + dependents + dependencies 의 모든 노드 `akey` 에 `App` 키를 더해 `notes_for` 를 부른다. `render` 의 "기록" 은 `[kind] 내용 (id, 대상)` 형식.
  - `orphans`: 이 앱의 레포 `project` 로 시작하는 `Anchor.key` 중, 이 앱의 노드(`Repo` 포함) `akey` 에 없는 것에 붙은 `Note`.
  - `search`: `File.path`, `Endpoint.path`, `Table.name`, `Column.name` 에 `query` 가 대소문자 무시로 들어 있는 노드를 `SEARCH_LIMIT` 개까지. `target` 은 `impact` 에 그대로 넘길 수 있는 문자열(`be/services/auth_service.py`, `GET /api/v2/auth/me`, `user`, `user.nickname`).

- [ ] **Step 1: 실패하는 테스트를 쓴다** (`tests/notes.rs`)

```rust
const TRICKY: &str = "BE 먼저 머지한 뒤 FE.\n'Y'/'N' 은 \"불리언\" 이 아니다";

#[test]
fn note_shows_up_in_impact_of_anything_on_the_chain() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let root = common::app_root(&dir);
    let ep = impact::parse_target(&mut s, &app, &root, "GET /api/v2/auth/me").unwrap();
    let id = notes::add_note(&mut s, &app, &[ep], TRICKY, NoteKind::Rule).unwrap();
    let col = impact::parse_target(&mut s, &app, &root, "user.nickname").unwrap();
    let r = impact::impact(&mut s, &app, &col, vec![]).unwrap();
    assert_eq!(r.notes.len(), 1);
    assert_eq!((r.notes[0].id.as_str(), r.notes[0].text.as_str(), r.notes[0].kind.as_str()), (id.as_str(), TRICKY, "rule"));
    assert!(impact::render(&r).contains("'Y'/'N'"));
}

#[test]
fn note_survives_reindex() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let t = impact::parse_target(&mut s, &app, &common::app_root(&dir), "user").unwrap();
    notes::add_note(&mut s, &app, &[t.clone()], "스키마 변경은 마이그레이션 SQL 과 함께", NoteKind::Pitfall).unwrap();
    index::index_app(&mut s, &app).unwrap();
    assert_eq!(impact::impact(&mut s, &app, &t, vec![]).unwrap().notes.len(), 1);
}

#[test]
fn note_is_shared_across_checkouts_of_the_same_project() {
    let a = common::fixture();
    let b = common::fixture();
    let home = a.path().join("home");
    let mut s = Store::open_write(&home, LOCK_TIMEOUT).unwrap();
    let mut apps = vec![];
    for dir in [&a, &b] {
        let app = registry::save(&mut s, &registry::discover(&common::app_root(dir)).unwrap()).unwrap();
        index::index_app(&mut s, &app).unwrap();
        apps.push(registry::app_for(&mut s, &common::app_root(dir)).unwrap().unwrap());
    }
    let ta = impact::parse_target(&mut s, &apps[0], &common::app_root(&a), "GET /api/v2/auth/me").unwrap();
    notes::add_note(&mut s, &apps[0], &[ta], "인증 응답을 바꾸면 스토어도", NoteKind::Rule).unwrap();
    let tb = impact::parse_target(&mut s, &apps[1], &common::app_root(&b), "GET /api/v2/auth/me").unwrap();
    assert_eq!(impact::impact(&mut s, &apps[1], &tb, vec![]).unwrap().notes.len(), 1);
}

#[test]
fn orphaned_note_is_listed_and_reattaches() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let root = common::app_root(&dir);
    let file = root.join("be/apis/routes/v2/auth.py");
    let original = std::fs::read_to_string(&file).unwrap();
    let t = impact::parse_target(&mut s, &app, &root, "GET /api/v2/auth/me").unwrap();
    notes::add_note(&mut s, &app, &[t.clone()], "기록", NoteKind::Review).unwrap();
    std::fs::write(&file, original.replace("\"/me\"", "\"/whoami\"")).unwrap();
    index::index_app(&mut s, &app).unwrap();
    assert_eq!(notes::orphans(&mut s, &app).unwrap().len(), 1);
    std::fs::write(&file, original).unwrap();
    index::index_app(&mut s, &app).unwrap();
    assert!(notes::orphans(&mut s, &app).unwrap().is_empty());
    assert_eq!(impact::impact(&mut s, &app, &t, vec![]).unwrap().notes.len(), 1);
}

#[test]
fn forget_removes_and_reports_unknown_ids() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let id = notes::add_note(&mut s, &app, &[Target::App], "앱 요약", NoteKind::Summary).unwrap();
    assert!(notes::forget(&mut s, &id).unwrap());
    assert!(!notes::forget(&mut s, &id).unwrap());
    assert!(impact::impact(&mut s, &app, &Target::App, vec![]).unwrap().notes.is_empty());
}

#[test]
fn search_returns_targets_usable_by_impact() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let hits = notes::search(&mut s, &app, "AUTH").unwrap();
    let targets: Vec<_> = hits.iter().map(|h| h.target.as_str()).collect();
    assert!(targets.contains(&"GET /api/v2/auth/me"));
    assert!(targets.contains(&"be/services/auth_service.py"));
    for h in &hits {
        impact::parse_target(&mut s, &app, &common::app_root(&dir), &h.target).unwrap();
    }
}

#[test]
fn blank_note_and_bad_kind_are_rejected() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    assert!(notes::add_note(&mut s, &app, &[Target::App], "  \n", NoteKind::Rule).is_err());
    assert!("memo".parse::<NoteKind>().is_err());
}
```

- [ ] **Step 2: 실패를 확인한다** — Run: `cargo test --test notes` / Expected: 컴파일 실패
- [ ] **Step 3: `src/notes.rs` 를 구현하고 `impact`·`status` 에 잇는다**
- [ ] **Step 4: 통과를 확인한다** — Run: `cargo test` / Expected: 전부 통과
- [ ] **Step 5: 커밋** — `git add -A && git commit -m "feat: 프로젝트 단위 기록·삭제·검색 추가"`

---

### Task 8: 명령, CLI, MCP 서버, 플러그인

**Files:**
- Create: `src/ops.rs`, `src/mcp.rs`, `.claude-plugin/plugin.json`, `.mcp.json`, `skills/real-graph/SKILL.md`, `README.md`
- Modify: `src/main.rs`, `src/lib.rs`
- Test: `tests/ops.rs`, `tests/cli.rs`

**Interfaces:**
- Consumes: 앞선 작업의 모든 공개 함수
- Produces (`src/ops.rs`). 모두 스토어를 직접 열고 닫으며, 사용자에게 보여 줄 한국어 문자열을 돌려준다:

```rust
pub const REFRESH_WAIT: Duration;   // 2초. 조회 중 재인덱싱이 잠금을 기다리는 한도
pub fn add(home: &Path, path: &Path) -> anyhow::Result<String>;
pub fn add_group(home: &Path, name: &str, paths: &[PathBuf]) -> anyhow::Result<String>;
pub fn index(home: &Path, cwd: &Path, app: Option<&str>) -> anyhow::Result<String>;
pub fn impact(home: &Path, cwd: &Path, app: Option<&str>, target: &str) -> anyhow::Result<String>;
pub fn note(home: &Path, cwd: &Path, app: Option<&str>, targets: &[String], text: &str, kind: &str) -> anyhow::Result<String>;
pub fn forget(home: &Path, id: &str) -> anyhow::Result<String>;
pub fn search(home: &Path, cwd: &Path, app: Option<&str>, query: &str) -> anyhow::Result<String>;
pub fn status(home: &Path, cwd: &Path, app: Option<&str>) -> anyhow::Result<String>;
```

  - 앱 고르기: `app` 이 있으면 `registry::app_named`, 없으면 `registry::app_for(cwd)`. 못 찾으면 오류 `"이 폴더는 등록된 앱이 아닙니다. 앱 루트에서 `real-graph add .` 를 실행하세요."`. 스토어가 아직 없을 때도 같은 오류다.
  - `add`·`add_group`: 등록하고 곧바로 `index_app`. 결과는 `IndexSummary` 를 한 줄씩(`짝지은 호출 5/6` 포함) + 문제 개수.
  - `impact`·`search`·`status`: 먼저 `ReadOnly` 로 열어 앱을 찾고 `stale_repos` 를 본다. 낡은 레포가 있으면 `open_write(home, REFRESH_WAIT)` 로 재인덱싱한다. `Busy` 면 재인덱싱을 건너뛰고 낡은 레포 이름을 `impact::impact` 의 `stale` 로 넘긴다(`search`·`status` 는 출력 첫 줄에 같은 경고). 그 뒤 `ReadOnly` 로 다시 열어 답한다.
  - `note`·`index`·`forget`: `open_write(home, LOCK_TIMEOUT)`. `note` 의 결과는 `"기록했습니다 (id: {id})"`, `forget` 은 `"지웠습니다"` 또는 오류 `"id 가 {id} 인 기록이 없습니다"`.

- Produces (`src/main.rs`, `clap` derive): `add <PATH>` / `add --app <NAME> <PATH>...`, `index [--app NAME]`, `impact <TARGET> [--app NAME]`, `note <TEXT> --on <TARGET>... --kind <KIND> [--app NAME]`, `forget <ID>`, `search <QUERY> [--app NAME]`, `status [--app NAME]`, `serve`. `home` 은 `REAL_GRAPH_HOME` → `$HOME/.real-graph`. 오류는 `stderr` 에 `오류: {메시지}` 로 찍고 종료 코드 1.
  - 스펙의 CLI 표기 `note <대상> <내용>` 은 대상이 여럿일 수 있어 `--on` 으로 받는다.
- Produces (`src/mcp.rs`): `pub async fn serve(home: PathBuf) -> anyhow::Result<()>` — `rmcp` 의 stdio 서버. 도구 네 개가 `ops` 를 `tokio::task::spawn_blocking` 으로 부른다. `cwd` 는 서버 프로세스의 현재 폴더. `ops` 가 `Err` 면 도구 결과를 오류(`isError`)로 돌려주고 메시지를 그대로 싣는다.

| 도구 | 인자 | 설명문(도구 description) |
|---|---|---|
| `impact` | `target: string`, `app?: string` | "파일·엔드포인트·테이블·컬럼을 고치기 전에 호출한다. 레포를 넘어 따라 확인할 위치와 관련 기록을 돌려준다. target 예: `be/services/auth_service.py`, `GET /api/v2/auth/me`, `user`, `user.nickname`." |
| `note` | `targets: string[]`, `text: string`, `kind: "rule"\|"pitfall"\|"review"\|"summary"`, `app?: string` | "코드에 없는 규칙·함정·리뷰 지적·요약을 대상에 붙여 기록한다. 이후 관련 대상의 impact 에 함께 나온다." |
| `forget` | `id: string` | "틀렸거나 낡은 기록을 지운다." |
| `search` | `query: string`, `app?: string` | "이름·경로 일부로 대상을 찾는다. 결과의 target 을 impact 에 넘긴다." |

  `rmcp` 의 현재 API(서버 정의, 도구 등록, stdio 전송)는 구현 시점에 공식 문서로 확인한다. 기억에 의존하지 않는다.

- 플러그인 파일:
  - `.claude-plugin/plugin.json`: `{"name": "real-graph", "version": "0.1.0", "description": "레포를 넘는 연결을 그래프로 기억해 연계 수정을 돕는다"}`
  - `.mcp.json`: `{"mcpServers": {"real-graph": {"command": "real-graph", "args": ["serve"]}}}`
  - `skills/real-graph/SKILL.md`: frontmatter `name: real-graph`, `description: API 경로, 요청·응답 모델, DB 스키마, SQL 을 고치기 전이나 여러 레포에 걸친 변경을 할 때 사용한다`. 본문은 스펙의 "Claude Code 플러그인" 절 세 가지(고치기 전 `impact`, 알게 된 규칙은 `note`, 낡음 경고·미해석 항목이 있는 부분은 직접 확인)를 그대로 지시문으로 적는다.
  - 플러그인 디렉터리 구조와 `plugin.json` 필수 필드는 구현 시점에 Claude Code 플러그인 문서로 확인한다.
- `README.md`(한국어): 무엇을 하는지 세 줄, 설치(`cargo install --path .`), 빠른 시작(`real-graph add .` → `real-graph impact user.nickname`), 지원 스택과 한계(스펙의 비목표·반목표), Claude Code 플러그인 설치, Codex 설정(`~/.codex/config.toml` 의 `[mcp_servers.real-graph]` 에 `command = "real-graph"`, `args = ["serve"]`).

- [ ] **Step 1: 실패하는 테스트를 쓴다**

`tests/ops.rs`:

```rust
#[test]
fn add_then_impact_end_to_end() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    let out = ops::add(&home, &root).unwrap();
    assert!(out.contains("짝지은 호출 5/6"));
    let out = ops::impact(&home, &root.join("be"), None, "user.nickname").unwrap();
    assert!(out.contains("src/pages/ProfilePage.tsx"));
}

#[test]
fn unregistered_folder_gets_guidance() {
    let dir = common::fixture();
    let home = dir.path().join("home");
    let before = ops::impact(&home, dir.path(), None, "user").unwrap_err().to_string();
    assert!(before.contains("real-graph add"));
    ops::add(&home, &common::app_root(&dir)).unwrap();
    let after = ops::impact(&home, dir.path(), None, "user").unwrap_err().to_string();
    assert!(after.contains("real-graph add"));
}

#[test]
fn impact_reindexes_after_an_edit() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    ops::add(&home, &root).unwrap();
    let svc = root.join("be/services/auth_service.py");
    std::fs::write(&svc, std::fs::read_to_string(&svc).unwrap().replace("user_id, nickname", "user_id, email")).unwrap();
    let out = ops::impact(&home, &root, None, "user.nickname").unwrap();
    assert!(!out.contains("ProfilePage.tsx"));
    assert!(!out.contains("낡음"));
}

#[test]
fn impact_answers_with_a_stale_warning_while_another_writer_holds_the_lock() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    ops::add(&home, &root).unwrap();
    let svc = root.join("be/services/auth_service.py");
    std::fs::write(&svc, std::fs::read_to_string(&svc).unwrap() + "\n# 변경\n").unwrap();
    let _held = Store::open_write(&home, LOCK_TIMEOUT).unwrap();
    let out = ops::impact(&home, &root, None, "user.nickname").unwrap();
    assert!(out.contains("낡음: be"));
    assert!(out.contains("ProfilePage.tsx"));
}

#[test]
fn note_forget_search_through_ops() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    ops::add(&home, &root).unwrap();
    let out = ops::note(&home, &root, None, &["GET /api/v2/auth/me".into()], "BE → FE 순서로 배포", "rule").unwrap();
    let id = out.split("id: ").nth(1).unwrap().trim_end_matches(')').to_string();
    assert!(ops::impact(&home, &root, None, "user.nickname").unwrap().contains("BE → FE 순서로 배포"));
    assert!(ops::search(&home, &root, None, "auth").unwrap().contains("GET /api/v2/auth/me"));
    assert_eq!(ops::forget(&home, &id).unwrap(), "지웠습니다");
    assert!(ops::forget(&home, &id).unwrap_err().to_string().contains("기록이 없습니다"));
    assert!(ops::note(&home, &root, None, &["app".into()], "x", "memo").is_err());
}
```

  잠금 테스트는 쓰기 핸들을 쥔 채 같은 프로세스에서 읽기 전용으로 여는 것에 기대고 있다(Task 1 의 `reader_opens_beside_writer`). 그 테스트를 Task 1 에서 옮겼다면, 이 테스트도 `real-graph` 자식 프로세스가 잠금을 쥐는 형태로 바꾼다. 그 방법이 없으면 건너뛰지 말고 멈춰서 보고한다.

`tests/cli.rs` (`env!("CARGO_BIN_EXE_real-graph")` 를 `REAL_GRAPH_HOME` 과 함께 실행):

```rust
#[test]
fn cli_add_and_impact() {
    let dir = common::fixture();
    let run = |cwd: &Path, args: &[&str]| common::run_cli(&dir.path().join("home"), cwd, args);
    let add = run(&common::app_root(&dir), &["add", "."]);
    assert!(add.status.success());
    let out = run(&common::app_root(&dir).join("fe"), &["impact", "user.nickname"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("src/pages/ProfilePage.tsx"));
}

#[test]
fn cli_errors_go_to_stderr_with_exit_code_1() {
    let dir = common::fixture();
    let out = common::run_cli(&dir.path().join("home"), dir.path(), &["impact", "user"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("오류: "));
}

#[test]
fn mcp_server_lists_four_tools_and_answers_impact() {
    let dir = common::fixture();
    common::run_cli(&dir.path().join("home"), &common::app_root(&dir), &["add", "."]);
    let replies = common::mcp_session(&dir.path().join("home"), &common::app_root(&dir), &[
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"impact","arguments":{"target":"user.nickname"}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"impact","arguments":{"target":"nosuch"}}}"#,
    ]);
    let names: Vec<&str> = replies[1]["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), 4);
    for n in ["impact", "note", "forget", "search"] { assert!(names.contains(&n)); }
    assert!(replies[2]["result"]["content"][0]["text"].as_str().unwrap().contains("src/pages/ProfilePage.tsx"));
    assert_eq!(replies[3]["result"]["isError"], true);
    assert!(replies[3]["result"]["content"][0]["text"].as_str().unwrap().contains("찾지 못했습니다"));
}
```

  `common::run_cli(home, cwd, args) -> std::process::Output` 과 `common::mcp_session(home, cwd, lines) -> Vec<serde_json::Value>`(줄 단위로 써 넣고 `id` 가 있는 요청 수만큼 응답 줄을 읽은 뒤 표준 입력을 닫는다)를 `tests/common/mod.rs` 에 추가한다. `rmcp` 가 지원하는 프로토콜 버전이 다르면 `protocolVersion` 값을 맞춘다.

- [ ] **Step 2: 실패를 확인한다** — Run: `cargo add clap --features derive && cargo add rmcp tokio serde serde_json && cargo test --test ops --test cli` / Expected: 컴파일 실패. `rmcp`·`tokio` 에 필요한 기능 플래그는 `rmcp` 문서의 stdio 서버 예제를 따른다.
- [ ] **Step 3: `src/ops.rs` 를 구현하고 `tests/ops.rs` 를 통과시킨다** — Run: `cargo test --test ops` / Expected: 5 passed
- [ ] **Step 4: `src/main.rs`, `src/mcp.rs` 를 구현하고 `tests/cli.rs` 를 통과시킨다** — Run: `cargo test --test cli` / Expected: 3 passed
- [ ] **Step 5: 플러그인 파일과 `README.md` 를 쓴다**
- [ ] **Step 6: 전체 확인** — Run: `cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check` / Expected: 전부 통과, 경고 없음
- [ ] **Step 7: 커밋** — `git add -A && git commit -m "feat: CLI·MCP 서버·Claude Code 플러그인 추가"`

---

### Task 9: english-note 수용 확인

**Files:**
- Create: `docs/acceptance/2026-12-english-note.md`

실제 프로젝트에서 돌려 보고 숫자를 남긴다. `../english-note` 는 읽기만 하고, 스토어는 임시 위치를 쓴다.

- [ ] **Step 1: 설치하고 등록한다**

Run: `cargo install --path . && export REAL_GRAPH_HOME=$(mktemp -d) && (cd ../english-note && real-graph add . && real-graph status)`
Expected: 오류 없이 끝나고 요약이 나온다. 여기서 추출기가 죽으면 원인을 고치고 재현 사례를 픽스처와 해당 작업의 테스트에 추가한 뒤 다시 돌린다.

- [ ] **Step 2: 세 가지를 조회한다**

Run (`../english-note` 에서): `real-graph impact "GET /api/v2/auth/me"`, `real-graph impact user`, `real-graph impact fe/src/api/v2/vocabulary.ts`
Expected: 첫 번째의 "따라 확인할 곳" 에 `fe/src/api/v2/auth.ts` 가 있다. 두 번째에 `be/services/user_profile_service.py`(헬퍼 호출 `self.db.select("user", …)`)가 있다. 세 번째의 "이 대상이 의존하는 곳" 에 BE 엔드포인트와 테이블이 있다.

- [ ] **Step 3: 결과를 `docs/acceptance/2026-12-english-note.md` 에 적는다**

적을 것: 파일·엔드포인트·호출·테이블 수, 짝지은 호출 비율, 문제 종류별 개수, 테이블 연결이 하나도 없는 `be/services/*.py` 목록(`real-graph` 로 질의하거나 `status` 출력에서 추린다), `impact` 한 번에 걸린 시간, 그리고 **눈으로 확인한 표본**: 짝 없는 호출 5개와 짝 없는 엔드포인트 5개를 골라 실제 코드와 대조해 "추출기가 놓친 것" 인지 "정말 짝이 없는 것" 인지 적는다. 놓친 것의 유형이 있으면 다음 작업 후보로 적되 이 계획에서 고치지 않는다.

- [ ] **Step 4: 커밋** — `git add -A && git commit -m "docs: english-note 수용 확인 결과 기록"`
