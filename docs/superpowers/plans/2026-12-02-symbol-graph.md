# 심볼 단위 그래프 (1단계: Python · TypeScript · React) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 파일 단위인 real-graph 에 심볼(함수·클래스·메서드·컴포넌트)과 그 사용 관계를 더해, AI 가 파일을 열지 않고 구조를 읽고(`outline`) 영향 범위를 함수 단위로 좁힐 수 있게 한다.

**Architecture:** 언어별 추출기는 파일마다 "심볼 + import 로 묶인 이름 + 아직 안 풀린 참조"(`FileScope`)만 만든다. 언어를 모르는 해석기(`resolve`) 하나가 스펙의 규칙 1~7 로 참조를 풀어 `SymbolLink` 를 낸다. 그래프·조회는 기존 구조에 Symbol 노드와 관계 넷(`USES`, `EXTENDS`, `OVERRIDES`, `HANDLED_BY`)을 더하고, 조회 시점에 "이름만 일치"와 "모르는 importer" 를 보충한다.

**Tech Stack:** 기존 그대로(Rust, tree-sitter 0.27, tree-sitter-python 0.25, tree-sitter-typescript 0.23, Relate, clap, rmcp). 새 의존성 없음.

**Spec:** `docs/superpowers/specs/2026-12-02-symbol-graph-design.md` (바탕 스펙: `docs/superpowers/specs/2026-12-02-real-graph-design.md`)

## Global Constraints

- 응답·주석·문서·커밋 본문은 한국어, 식별자와 커밋 접두어(`feat:` 등)는 영어. 커밋에 도구 표기 줄을 넣지 않는다.
- 원격 없는 로컬 레포: `master` 에 직접 커밋한다.
- 작업마다 `cargo fmt` 와 `cargo clippy --all-targets -- -D warnings` 가 깨끗해야 한다.
- 함수 50줄, 파일 800줄을 넘기지 않는다. 넘으면 나눈다.
- Cypher 값은 항상 매개변수. `format!` 은 상수 라벨·관계 타입에만.
- `../english-note` 는 읽기만 한다. 스토어는 임시 `REAL_GRAPH_HOME` 을 쓴다.
- 새 의존성을 넣지 않는다.
- codegraph(MIT, 커밋 `0ae1ecd`, `/tmp/codegraph-ref/repo` 에 받아 둠)에서 **추출 규칙만** 참조한다. 코드를 그대로 옮긴 함수에는 `// 출처: codegraph <경로> (MIT)` 주석을 단다. 해석기(`src/resolution/`)는 옮기지 않는다. 받아 둔 레포의 코드는 실행하지 않는다.
- 해석하지 못한 것은 버리지 않는다(바탕 스펙의 반목표). 이 계획의 새 반목표: 심볼 단위로 좁힌 결과에서 "모른다" 가 "안 쓴다" 로 보이면 안 된다.
- 성능 한도(english-note 기준): 전체 인덱싱 2초, `impact`·`outline` 0.2초.

## Review Focus

1. **한 파일에 같은 이름의 심볼이 둘.** TS 함수 오버로드 선언, `if` 로 갈라 두 번 정의한 Python 함수. 인덱싱이 실패하지 않고 첫 선언 하나가 남는다. (Task 4)
2. **순환.** 서로를 `export * from` 하는 배럴, 서로를 상속하는 클래스. 해석이 끝난다. (Task 1)
3. **문법 오류가 있는 파일.** 심볼 추출이 멈추지 않고 읽을 수 있는 만큼 나온다. 기존 "문법 오류" `Problem` 은 그대로 남는다. (Task 2)
4. **없는 심볼을 가리키는 대상.** `impact be/x.py::nosuch` 는 빈 결과가 아니라 오류다. (Task 5)
5. **한글 이름과 긴 시그니처.** 한글 함수 이름이 그대로 저장·조회되고, 200자에서 자를 때 멀티바이트 경계에서 죽지 않는다. (Task 2)

## 파일 구조

| 파일 | 책임 |
|---|---|
| `src/model.rs` (수정) | `SymbolKind`, `SymbolFact`, `LinkKind`, `SymbolLink`, `RepoFacts` 필드 추가 |
| `src/extract/resolve.rs` (새로) | 언어 무관 해석기: `FileScope` → `Resolved` |
| `src/extract/python_symbols.rs` (새로) | Python 심볼·참조 추출 |
| `src/extract/typescript_symbols.rs` (새로) | TS/React 심볼·참조 추출 |
| `src/extract/python.rs`, `typescript.rs` (수정) | 위 모듈을 불러 `RepoFacts` 를 채움, `function` 필드를 심볼 이름으로 |
| `src/graph.rs`, `src/index.rs` (수정) | Symbol 노드와 새 관계 쓰기 |
| `src/impact.rs` (수정), `src/impact_symbols.rs` (새로) | 심볼 대상·출발 집합, 보충 1·2 |
| `src/outline.rs` (새로) | `outline` 조회와 출력 |
| `src/notes.rs`, `src/ops.rs`, `src/main.rs`, `src/mcp.rs` (수정) | 검색·기록·명령·도구 |
| `NOTICE`, `README.md`, `skills/real-graph/SKILL.md` | 고지와 문서 |

공통 정의(모든 작업이 따른다):

- 심볼 이름 `name` 은 파일 안 이름이다. 메서드는 `Class.method`. 중첩 함수·중첩 클래스는 심볼이 아니다(바깥 심볼의 본문으로 본다).
- 사용처가 속한 심볼은 "그 위치를 감싸는 가장 바깥 심볼 중 가장 안쪽의 심볼"(메서드면 `Class.method`, 아니면 최상위 함수). 없으면 빈 문자열(모듈 수준).
- Symbol 노드의 그래프 이름은 `{파일}::{name}`, `uid = {레포경로}|Symbol|{파일}::{name}`, `akey = {프로젝트}|Symbol|{파일}::{name}`.

---

### Task 1: 모델과 해석기

**Files:**
- Modify: `src/model.rs`, `src/extract/mod.rs`(`pub mod resolve;`)
- Create: `src/extract/resolve.rs`
- Test: `tests/resolve.rs`

**Interfaces:**
- Produces (`src/model.rs`):

```rust
pub const SIGNATURE_MAX_CHARS: usize = 200;

pub enum SymbolKind { Function, Method, Class, Interface, TypeAlias, Enum, Constant, Component, Hook }
impl SymbolKind { pub fn as_str(self) -> &'static str }   // "function" "method" "class" "interface" "type_alias" "enum" "constant" "component" "hook"

pub struct SymbolFact {
    pub file: String, pub name: String, pub kind: SymbolKind, pub signature: String,
    pub line: u32, pub end_line: u32, pub doc: String, pub exported: bool,
    /// 메서드면 클래스 이름, 아니면 빈 문자열.
    pub parent: String,
    /// 수신자를 몰라 풀지 못한 메서드 호출의 이름(중복 없음, 처음 나온 순서).
    pub unresolved_calls: Vec<String>,
}

pub enum LinkKind { Uses, Extends, Overrides }   // as_str: "USES" "EXTENDS" "OVERRIDES"
pub struct SymbolLink {
    pub kind: LinkKind, pub file: String,
    /// 빈 문자열이면 모듈 수준 코드(파일에서 나가는 관계).
    pub from: String,
    pub to_file: String, pub to: String, pub line: u32,
}

// RepoFacts 에 추가 (merge 도 함께)
pub symbols: Vec<SymbolFact>, pub links: Vec<SymbolLink>,
/// (가져오는 파일, 가져온 파일): 통째로 가져와 풀 수 없게 쓰는 import.
pub opaque_imports: Vec<(String, String)>,
/// (재내보내는 파일, 원래 파일): `export * from`, `from x import *`.
pub star_reexports: Vec<(String, String)>,
```

- Produces (`src/extract/resolve.rs`):

```rust
pub enum Binding {
    Symbol { file: String, name: String },   // from a import f / import { f } from './a'
    Default { file: String },                // import x from './a'
    Module { file: String },                 // import a / import * as a from './a'
}
pub enum RefKind {
    Name(String),                                            // foo, Foo(), <Foo />, 타입 표기
    Member { object: String, name: String, is_call: bool },  // obj.name / obj.name()
    SelfMember { name: String },                             // self.m, this.m
    Typed { class: String, name: String },                   // 수신자 타입을 아는 obj.m
}
pub struct RawRef { pub from: String, pub line: u32, pub kind: RefKind }
pub struct ClassBase { pub class: String, pub base: String }   // base 는 이 파일에서 보이는 이름: `Base` 또는 `mod.Base`
#[derive(Default)]
pub struct FileScope {
    pub path: String, pub symbols: Vec<SymbolFact>,
    pub bindings: HashMap<String, Binding>,
    pub star_sources: Vec<String>,          // 이 파일이 통째로 재내보내는/가져오는 파일
    pub default_export: Option<String>,     // 기본 내보내기가 가리키는 이 파일의 이름
    pub bases: Vec<ClassBase>, pub refs: Vec<RawRef>,
    pub dynamic_imports: Vec<String>,       // 동적 import 로 가져온 파일
}
pub struct Resolved {
    pub symbols: Vec<SymbolFact>,           // unresolved_calls 가 채워진 것
    pub links: Vec<SymbolLink>,
    pub opaque_imports: Vec<(String, String)>,
    pub star_reexports: Vec<(String, String)>,
}
pub fn resolve(scopes: Vec<FileScope>) -> Resolved
```

- [ ] **Step 1: 실패하는 테스트를 쓴다** — `tests/resolve.rs`. 도우미: `sym(file, name, kind) -> SymbolFact`(메서드면 `parent` 를 점 앞으로), `uses(r: &Resolved) -> Vec<String>`(`"{file}::{from} -> {to_file}::{to}"`, `Uses` 만, 정렬).

```rust
#[test]
fn same_file_imported_and_reexported_names_resolve() {
    // a.py: f, g(f 를 부름).  barrel.py: from a import *.  b.py: from barrel import f; h 가 f 와 g2(별칭) 를 부름
    let r = resolve(vec![
        FileScope { path: "a.py".into(), symbols: vec![sym("a.py", "f", Function), sym("a.py", "g", Function)],
            refs: vec![name_ref("g", "f")], ..Default::default() },
        FileScope { path: "barrel.py".into(), star_sources: vec!["a.py".into()], ..Default::default() },
        FileScope { path: "b.py".into(), symbols: vec![sym("b.py", "h", Function)],
            bindings: bind(&[("f", sym_binding("barrel.py", "f")), ("g2", sym_binding("a.py", "g"))]),
            refs: vec![name_ref("h", "f"), name_ref("h", "g2"), name_ref("", "f"), name_ref("h", "print")],
            ..Default::default() },
    ]);
    assert_eq!(uses(&r), ["a.py::g -> a.py::f", "b.py:: -> a.py::f", "b.py::h -> a.py::f", "b.py::h -> a.py::g"]);
    assert_eq!(r.star_reexports, [("barrel.py".to_string(), "a.py".to_string())]);
}

#[test]
fn module_member_resolves_and_bare_module_use_is_opaque() {
    // b: import a → a.f() 는 풀림.  c: import a → pass(a) 는 opaque.  d: 동적 import → opaque
    let r = resolve(vec![a_with_f(),
        scope_with("b.py", "h", &[("a", module("a.py"))], vec![member_ref("h", "a", "f", true)]),
        scope_with("c.py", "h", &[("a", module("a.py"))], vec![name_ref("h", "a")]),
        FileScope { path: "d.py".into(), dynamic_imports: vec!["a.py".into()], ..Default::default() },
    ]);
    assert_eq!(uses(&r), ["b.py::h -> a.py::f"]);
    assert_eq!(r.opaque_imports, [("c.py".to_string(), "a.py".to_string()), ("d.py".to_string(), "a.py".to_string())]);
}

#[test]
fn self_inherited_class_and_typed_receivers_resolve() {
    // base.py: Base, Base.ping, Base.save.  s.py: class S(Base) with S.run, S.save
    // S.run 의 참조: self.ping()(상속), self.save()(자기 것), Base(...)(클래스), Typed{class: "Base", name: "ping"}
    let r = resolve(inheritance_fixture());
    assert_eq!(uses(&r), ["s.py::S.run -> base.py::Base", "s.py::S.run -> base.py::Base.ping", "s.py::S.run -> s.py::S.save"]);
    assert_eq!(links(&r, LinkKind::Extends), ["s.py::S -> base.py::Base"]);
    assert_eq!(links(&r, LinkKind::Overrides), ["s.py::S.save -> base.py::Base.save"]);
}

#[test]
fn unknown_receiver_call_is_recorded_by_name() {
    // h 안: repo.save(x), repo.save(y), repo.name (호출 아님), cache.get(k)
    let r = resolve(vec![scope_with("b.py", "h", &[], vec![
        member_ref("h", "repo", "save", true), member_ref("h", "repo", "save", true),
        member_ref("h", "repo", "name", false), member_ref("h", "cache", "get", true)])]);
    assert!(r.links.is_empty());
    assert_eq!(r.symbols[0].unresolved_calls, ["save", "get"]);
}

#[test]
fn cycles_terminate() {
    // x.ts 와 y.ts 가 서로 star_sources, 클래스 A(B) 와 B(A). 없는 이름 `zzz` 를 찾아도 끝난다.
    let r = resolve(cyclic_fixture());
    assert!(uses(&r).is_empty());
}
```

- [ ] **Step 2: 실패를 확인한다** — Run: `cargo test --test resolve` / Expected: 컴파일 실패(`resolve` 없음).

- [ ] **Step 3: `src/model.rs` 에 타입을 더하고 `resolve` 를 구현한다**

스펙 "사용 관계를 푸는 규칙" 1~7 을 그대로 따른다. 이 계획이 더 정하는 것:

- "파일 `F` 에서 이름 `n` 찾기" 는 한 함수로 둔다: ① `F` 의 최상위 심볼, ② `F` 의 `bindings[n]` 을 따라감(`Symbol` → 그 파일에서 다시 찾기, `Default` → 그 파일의 `default_export` 이름으로 찾기), ③ `F` 의 `star_sources` 를 차례로. 깊이 한도 8(상수 `MAX_RESOLVE_DEPTH`), 넘으면 `None`.
- `Name(n)`: 같은 파일에서 `n` 찾기. 못 찾으면 버린다(지역 변수·내장). 단 `bindings[n]` 이 `Module { file }` 이면 `(이 파일, file)` 을 `opaque_imports` 에 넣는다.
- `Member { object, name, is_call }`: `object` 가 `Module` 바인딩이면 그 파일에서 `name` 찾기(못 찾아도 opaque 가 아니다). `object` 가 클래스 심볼로 풀리면 메서드 찾기. 둘 다 아니고 `is_call` 이면 `from` 심볼의 `unresolved_calls` 에 `name`. `from` 이 빈 문자열이면 버린다.
- 메서드 찾기: 클래스에 `Class.name` 이 없으면 `bases` 로 풀린 부모를 차례로(깊이 한도 같음).
- `SelfMember`: `from` 의 `parent` 클래스에서 메서드 찾기. 못 찾으면 버린다(속성 접근).
- `Typed { class, name }`: `class` 를 `Name` 처럼 풀어 클래스 심볼을 얻고 메서드 찾기. 실패하면 `Member { is_call: true }` 처럼 `unresolved_calls`.
- `Extends`: `bases` 마다 부모 클래스를 풀어 만든다. `Overrides`: 자식 클래스의 메서드마다, 풀린 부모(조상 포함)에 같은 이름 메서드가 있으면 가장 가까운 것 하나.
- 자기 자신으로 가는 링크는 만들지 않는다. `(kind, file, from, to_file, to)` 가 같은 링크는 첫 줄 번호 하나만 남긴다.
- `dynamic_imports` 는 전부 `opaque_imports` 에. `star_sources` 는 전부 `star_reexports` 에.

- [ ] **Step 4: 통과를 확인한다** — Run: `cargo test --test resolve` / Expected: 5 passed.

- [ ] **Step 5: 커밋** — `git add -A && git commit -m "feat: 심볼 모델과 언어 무관 참조 해석기 추가"`

---

### Task 2: Python 심볼·참조 추출

**Files:**
- Create: `src/extract/python_symbols.rs`
- Modify: `src/extract/python.rs`, `src/extract/mod.rs`
- Test: `tests/extract_python.rs`(추가)

**Interfaces:**
- Consumes: Task 1 의 `FileScope`, `resolve`, `SymbolFact`.
- Produces: `python::extract` 가 돌려주는 `RepoFacts` 의 `symbols`, `links`, `opaque_imports`, `star_reexports` 가 채워진다. `TableUse.function` 과 `EndpointFact.handler` 는 **심볼 이름**(`AuthService.get_me`)이 된다. 모듈 수준이면 빈 문자열.

추출 규칙(codegraph `codegraph-kernel/src/python.rs` 를 참조):

| 심볼 | 조건 |
|---|---|
| `function` | 모듈 수준 `def` (데코레이터가 붙은 것 포함, `async` 포함) |
| `class` | 모듈 수준 `class` |
| `method` | 모듈 수준 클래스 바로 아래의 `def` |
| `constant` | 모듈 수준 대입의 왼쪽이 전부 대문자·숫자·밑줄인 식별자 |

- `signature`: `def`/`class` 줄부터 본문 직전의 `:` 앞까지, 줄바꿈과 연속 공백을 공백 하나로. 상수는 `NAME = <오른쪽 60자>`. 글자 수 기준 `SIGNATURE_MAX_CHARS` 에서 자르고 `…` 를 붙인다.
- `doc`: 본문 첫 문장이 문자열이면 그 첫 줄(앞뒤 공백 제거). 없으면 빈 문자열.
- `exported`: 이름(메서드는 메서드 이름)이 `_` 로 시작하지 않는다.
- 참조: 심볼 본문(과 모듈 수준 코드)에서
  - 식별자 읽기 → `Name`(대입 왼쪽, 매개변수 이름, 속성 이름은 제외)
  - `a.b` → `Member { object: "a", name: "b", is_call }` (`a` 가 단순 식별자일 때). `self.b` → `SelfMember`.
  - 수신자 타입: 파일 전체에서 `X = Cls(...)`, `self.X = Cls(...)`, 매개변수 `X: Cls` 를 모아 `수신자 글자("x", "self.x") → 클래스 이름` 표를 만든다. `self.x = x` 이고 `x: Cls` 면 `self.x` 도 `Cls`. 같은 수신자에 클래스가 둘이면 표에서 뺀다. 표에 있는 수신자의 `recv.m` → `Typed`.
  - 바로 만든 객체의 호출 `Cls(...).m()` → `Typed { class: "Cls", name: "m" }` (TS 의 `new Cls().m()` 도 같다).
  - 그 밖의 `expr.m()` → `Member { object: <식의 글자>, name: "m", is_call: true }`.
- `bases`: `class S(Base, mod.Other)` 의 인자 글자 그대로.
- `bindings`: 기존 import 해석(`Binding::Symbol`/`Module`)을 `resolve::Binding` 으로 옮긴다. `from a import *` → `star_sources`. `importlib.import_module("a.b")`, `__import__("a")` 의 문자열 인자가 레포 파일로 풀리면 `dynamic_imports`.

- [ ] **Step 1: 실패하는 테스트를 쓴다** — 기존 `mini(files)` 도우미를 쓴다.

```rust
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

#[test]
fn python_symbols_have_kind_signature_range_and_doc() {
    let f = mini(&[("svc.py", SVC), ("base.py", "class Base:\n    def ping(self):\n        pass\n"),
        ("auth.py", "class AuthService:\n    def get_me(self, user_id):\n        pass\n"),
        ("helpers.py", "def fmt(x):\n    return x\n")]);
    let got: Vec<_> = f.symbols.iter().filter(|s| s.file == "svc.py")
        .map(|s| (s.name.as_str(), s.kind.as_str(), s.line, s.exported)).collect();
    assert_eq!(got, [("MAX_ROWS", "constant", 5, true), ("helper", "function", 7, true), ("Report", "class", 13, true),
        ("Report.__init__", "method", 14, false), ("Report.build", "method", 18, true), ("Report._private", "method", 26, false)]);
    let helper = f.symbols.iter().find(|s| s.name == "helper").unwrap();
    assert_eq!((helper.signature.as_str(), helper.doc.as_str(), helper.end_line), ("def helper(n)", "행 수를 더한다.", 11));
    let build = f.symbols.iter().find(|s| s.name == "Report.build").unwrap();
    assert_eq!((build.signature.as_str(), build.parent.as_str()), ("async def build(self, user_id, repo)", "Report"));
    assert_eq!(build.unresolved_calls, ["save"]);
}

#[test]
fn python_references_resolve_by_the_spec_rules() {
    let f = mini(/* 위와 같은 네 파일 */);
    assert_eq!(link_lines(&f, "USES", "svc.py::Report.build"), [
        "auth.py::AuthService.get_me",   // 규칙 6: 매개변수 표기와 생성자 대입 (한 줄로 합쳐진다)
        "base.py::Base.ping",            // 규칙 4: 상속
        "helpers.py::fmt",               // 규칙 3
        "svc.py::helper",                // 규칙 1
    ]);
    assert_eq!(link_lines(&f, "USES", "svc.py::helper"), ["svc.py::MAX_ROWS"]);
    assert_eq!(link_lines(&f, "EXTENDS", "svc.py::Report"), ["base.py::Base"]);
}

#[test]
fn table_uses_and_handlers_name_their_symbol() {
    let f = mini(&[("schema.sql", USER_DDL), ("svc.py",
        "class Svc:\n    def load(self, db):\n        return db.run(\"SELECT email FROM user\")\n\nTOP = db.run(\"SELECT email FROM user\")\n")]);
    let who: Vec<_> = f.table_uses.iter().map(|u| u.function.as_str()).collect();
    assert_eq!(who, ["Svc.load", ""]);
}

#[test]
fn broken_file_still_yields_its_readable_symbols() {      // Review Focus 3
    let f = mini(&[("svc.py", "def ok():\n    pass\n\ndef broken(:\n    pass\n\ndef also_ok():\n    pass\n")]);
    let names: Vec<_> = f.symbols.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"ok") && names.contains(&"also_ok"), "{names:?}");
    assert!(f.problems.iter().any(|p| p.what.contains("문법 오류")));
}

#[test]
fn korean_names_and_long_signatures_are_safe() {          // Review Focus 5
    let params = (0..60).map(|i| format!("매개변수{i}")).collect::<Vec<_>>().join(", ");
    let f = mini(&[("svc.py", &format!("def 합계({params}):\n    pass\n"))]);
    let s = &f.symbols[0];
    assert_eq!(s.name, "합계");
    assert_eq!(s.signature.chars().count(), SIGNATURE_MAX_CHARS + 1);   // 잘린 200자 + '…'
}
```

- [ ] **Step 2: 실패를 확인한다** — Run: `cargo test --test extract_python` / Expected: 새 테스트 5개 FAIL(컴파일 오류 또는 빈 `symbols`).

- [ ] **Step 3: `src/extract/python_symbols.rs` 를 구현하고 `python::extract` 에 잇는다**

`pub(super) fn scope(node: Node /* module */, source: &str, path: &str, bindings…) -> FileScope` 형태로 파일 하나의 `FileScope` 를 만들고, `python::extract` 가 모든 파일의 `FileScope` 를 `resolve` 에 넘겨 `RepoFacts` 에 싣는다. 기존 `visit` 의 `function` 인자는 "감싸는 심볼 이름" 으로 바꾼다(공통 정의). 엔드포인트의 `handler` 도 같은 규칙(모듈 수준 함수면 함수 이름).

- [ ] **Step 4: 전체를 확인한다** — Run: `cargo test` / Expected: 전부 PASS. 기존 테스트가 `function`/`handler` 값에 기대던 것이 있으면 새 규칙에 맞는지 확인하고, 맞으면 기대값을 고친다(예: `(get_me)` → `(AuthService.get_me)`).

- [ ] **Step 5: 커밋** — `git add -A && git commit -m "feat: Python 심볼과 참조 추출 추가"`

---

### Task 3: TypeScript · React 심볼·참조 추출

**Files:**
- Create: `src/extract/typescript_symbols.rs`
- Modify: `src/extract/typescript.rs`
- Test: `tests/extract_typescript.rs`(추가)

**Interfaces:**
- Consumes: Task 1.
- Produces: `typescript::extract` 의 `RepoFacts` 에 `symbols`, `links`, `opaque_imports`, `star_reexports`. `ApiCallFact.function` 은 심볼 이름.

추출 규칙(codegraph `codegraph-kernel/src/tsjs/`, `src/resolution/frameworks/react.ts` 를 참조):

| 심볼 | 조건 (모두 모듈 수준, `export` 여부 무관) |
|---|---|
| `component` | `.tsx` 파일의 PascalCase 함수 선언, 또는 값이 화살표·함수식인 PascalCase `const`. `memo(...)`·`forwardRef(...)` 로 감싼 것도 포함 |
| `hook` | 이름이 `use` + 대문자로 시작하는 함수(선언 또는 화살표 `const`) |
| `function` | 그 밖의 함수 선언, 값이 화살표·함수식인 `const` |
| `class`, `method` | 클래스 선언과 그 메서드(`constructor` 포함, 접근자 포함) |
| `interface`, `type_alias`, `enum` | 각 선언 |
| `constant` | `export` 된 `const` 중 위에 해당하지 않는 것 |

- 함수 오버로드 선언(본문 없는 `function f(...): T;`)은 심볼이 아니다. 구현 선언만.
- `signature`: 선언 시작부터 본문 `{` 또는 `=>` 직전까지 한 줄로(`export`·`default` 는 뗀다). 인터페이스·타입·enum 은 `interface Name` 처럼 이름까지만. 자르는 규칙은 Python 과 같다.
- `doc`: 선언 바로 앞 `/** … */` 의 첫 문장(`*` 와 공백을 뗀 첫 비어 있지 않은 줄).
- `exported`: `export` 가 붙었거나 `export { name }`, `export default name` 으로 내보낸다.
- 참조: 식별자 읽기(타입 표기의 `type_identifier`, JSX `<Foo />`·`<ns.Foo />` 의 이름 포함) → `Name`. `a.b` → `Member`. `this.b` → `SelfMember`. `new Cls()` → `Name("Cls")`.
  - 수신자 타입: `const x = new Cls()`, `this.x = new Cls()`, 매개변수·속성의 `x: Cls`(생성자 매개변수 속성 `private x: Cls` 는 `this.x` 도) → `Typed`.
- `bases`: `extends A`, `implements B, C`, 인터페이스의 `extends`.
- `bindings`: 기존 import 해석을 옮긴다(`Imported::Default` → `Binding::Default`, 이름 지정 → `Symbol`, `import * as ns` → `Module`). `export { a as b } from './x'` 는 이 파일의 바인딩 `b`. `export * from './x'` → `star_sources`. `default_export`: `export default Name`, `export default function Name`. 동적 `import('./x')` → `dynamic_imports`.

- [ ] **Step 1: 실패하는 테스트를 쓴다**

```rust
const PAGE: &str = "\
import { useMe, formatName } from '../api';
import * as wordApi from '../api/word';
import Badge from './Badge';
import type { User } from '../types';

/** 프로필 화면. */
export function ProfilePage({ id }: { id: number }) {
    const me: User = useMe(id);
    wordApi.listWords();
    return <Badge label={formatName(me)} />;
}

export const Small = () => <span />;
const helper = (x: number) => x + 1;
export const LIMIT = 10;
";

#[test]
fn react_symbols_are_classified() {
    let f = mini(&react_fixture());   // 아래 파일들 + src/pages/ProfilePage.tsx = PAGE
    let got: Vec<_> = f.symbols.iter().filter(|s| s.file == "src/pages/ProfilePage.tsx")
        .map(|s| (s.name.as_str(), s.kind.as_str(), s.exported)).collect();
    assert_eq!(got, [("ProfilePage", "component", true), ("Small", "component", true),
        ("helper", "function", false), ("LIMIT", "constant", true)]);
    let page = f.symbols.iter().find(|s| s.name == "ProfilePage").unwrap();
    assert_eq!((page.signature.as_str(), page.doc.as_str()),
        ("function ProfilePage({ id }: { id: number })", "프로필 화면."));
}

#[test]
fn ts_references_follow_barrels_namespaces_jsx_and_types() {
    // src/api/index.ts: `export * from './me'; export { formatName } from './format';`
    // src/api/me.ts: `export function useMe(id: number) {…}`   src/api/format.ts: `export const formatName = (u: User) => …`
    // src/api/word.ts: `export async function listWords() {…}` src/pages/Badge.tsx: `export default function Badge(…) {…}`
    // src/types.ts: `export interface User { name: string }`
    let f = mini(&react_fixture());
    assert_eq!(link_lines(&f, "USES", "src/pages/ProfilePage.tsx::ProfilePage"), [
        "src/api/format.ts::formatName", "src/api/me.ts::useMe", "src/api/word.ts::listWords",
        "src/pages/Badge.tsx::Badge", "src/types.ts::User"]);
    assert_eq!(f.star_reexports, [("src/api/index.ts".to_string(), "src/api/me.ts".to_string())]);
    let kinds: Vec<_> = ["useMe", "User", "Badge"].iter()
        .map(|n| f.symbols.iter().find(|s| s.name == *n).unwrap().kind.as_str()).collect();
    assert_eq!(kinds, ["hook", "interface", "component"]);
}

#[test]
fn ts_classes_resolve_this_typed_receivers_and_record_unknown_calls() {
    let f = mini(&[("a.ts", "export class Repo { save(x: number) {} }\n"),
        ("b.ts", "import { Repo } from './a';\nexport class Svc {\n  constructor(private repo: Repo) {}\n  run(other: any) {\n    this.repo.save(1);\n    this.log();\n    other.flush();\n  }\n  log() {}\n}\n")]);
    assert_eq!(link_lines(&f, "USES", "b.ts::Svc.run"), ["a.ts::Repo.save", "b.ts::Svc.log"]);
    let run = f.symbols.iter().find(|s| s.name == "Svc.run").unwrap();
    assert_eq!(run.unresolved_calls, ["flush"]);
}

#[test]
fn overload_declarations_yield_one_symbol_and_namespace_misuse_is_opaque() {
    let f = mini(&[("a.ts", "export function f(x: string): string;\nexport function f(x: number): number;\nexport function f(x: any) { return x; }\n"),
        ("b.ts", "import * as a from './a';\nexport const g = () => register(a);\n")]);
    assert_eq!(f.symbols.iter().filter(|s| s.name == "f").count(), 1);
    assert_eq!(f.opaque_imports, [("b.ts".to_string(), "a.ts".to_string())]);
}

#[test]
fn api_calls_name_their_symbol() {
    let f = mini(&[("a.ts", "import axios from 'axios';\nexport class Api {\n  me() { return axios.get('/api/me'); }\n}\n")]);
    assert_eq!(f.api_calls[0].function, "Api.me");
}
```

- [ ] **Step 2: 실패를 확인한다** — Run: `cargo test --test extract_typescript` / Expected: 새 테스트 5개 FAIL.

- [ ] **Step 3: `src/extract/typescript_symbols.rs` 를 구현하고 `typescript::extract` 에 잇는다** — Task 2 와 같은 모양. `.tsx` 여부는 파일 이름으로 넘긴다.

- [ ] **Step 4: 전체를 확인한다** — Run: `cargo test` / Expected: 전부 PASS(기존 `function` 기대값은 Task 2 와 같은 기준으로 고친다).

- [ ] **Step 5: 커밋** — `git add -A && git commit -m "feat: TypeScript·React 심볼과 참조 추출 추가"`

---

### Task 4: 그래프와 인덱스

**Files:**
- Modify: `src/model.rs`(`DEPENDENCY_TYPES`), `src/graph.rs`, `src/index.rs`
- Modify: `tests/fixtures/app/`(파일 추가만), Test: `tests/index.rs`(추가)

**Interfaces:**
- Consumes: `RepoFacts.symbols/links/opaque_imports/star_reexports`.
- Produces:
  - `DEPENDENCY_TYPES` 에 `"USES"`, `"EXTENDS"`, `"OVERRIDES"`, `"HANDLED_BY"` 추가. 구조 관계에 `"DEFINES"` 추가.
  - 노드 `:Extracted:Symbol`: 공통 속성 + `symbol_kind`, `signature`, `end_line`, `doc`, `exported`(bool), `parent`, `unresolved_calls`. `name` 은 `{파일}::{심볼}`, `file` 은 파일.
  - **`unresolved_calls` 는 문자열 하나로 저장한다**: `|save|get|` (이름마다 앞뒤에 `|`, 없으면 빈 문자열). 조회는 `CONTAINS '|save|'` 로 한다(스파이크에서 확인된 연산).
  - `IMPORTS` 간선 속성 `opaque`(bool), `reexport_all`(bool).
  - 사용처 귀속: `TableUse.function`/`ApiCallFact.function` 이 그 파일의 심볼 이름이면 `READS`/`WRITES`/`MAKES` 는 Symbol 에서, 아니면 File 에서. `EndpointFact.handler` 가 심볼이면 `HANDLED_BY`(Endpoint → Symbol)만, 아니면 `HANDLED_IN` 만.
  - `SymbolLink.from` 이 빈 문자열이면 File 에서 나간다.
  - `IndexSummary` 에 `symbols: usize`, `Status` 에 `symbols`, `unresolved_method_calls`(이름 개수 합), `opaque_imports`.

- [ ] **Step 1: 픽스처에 파일을 더한다** (기존 파일은 고치지 않는다 — 줄 번호를 보는 테스트가 있다)

`tests/fixtures/app/be/services/base_service.py`:
```python
class BaseService:
    def audit(self, what):
        return what
```
`tests/fixtures/app/be/services/report_service.py`:
```python
from services.base_service import BaseService
from services.auth_service import AuthService
import services.word_service as words


def summarize(rows):
    return len(rows)


class ReportService(BaseService):
    def __init__(self):
        self.auth = AuthService()

    def build(self, user_id, sink):
        me = self.auth.get_me(user_id)
        self.audit("build")
        sink.write(summarize(me))
        return me

    def audit(self, what):
        return super().audit(what)


def export_all(registry):
    registry.add(words)
```
`tests/fixtures/app/fe/src/pages/Badge.tsx`:
```tsx
import { getMe } from '../api/auth';

export function useBadge() {
    return getMe();
}

export default function Badge() {
    const me = useBadge();
    return <span>{String(me)}</span>;
}
```
(`getMe` 가 `fe/src/api/auth.ts` 에서 다른 이름으로 내보내져 있으면 그 이름에 맞춘다.)

- [ ] **Step 2: 실패하는 테스트를 쓴다** — `tests/index.rs`. `common::indexed` 로 인덱싱한 뒤 Cypher 로 확인한다.

```rust
#[test]
fn symbols_and_their_links_are_stored() {
    // MATCH (s:Symbol {app:$app}) WHERE s.name STARTS WITH 'services/report_service.py::' RETURN s.name, s.symbol_kind, s.parent
    //   → summarize/function, ReportService/class, ReportService.__init__/method, ReportService.build/method,
    //     ReportService.audit/method, export_all/function
    // MATCH (:Symbol {name:'services/report_service.py::ReportService.build'})-[:USES]->(t) RETURN t.name (정렬)
    //   → services/auth_service.py::AuthService.get_me, services/report_service.py::ReportService.audit,
    //     services/report_service.py::summarize
    // (ReportService)-[:EXTENDS]->(BaseService), (ReportService.audit)-[:OVERRIDES]->(BaseService.audit)
    // (:File {name:'services/report_service.py'})-[:DEFINES]->(s) 가 6개
    // build 의 unresolved_calls = '|write|'
}

#[test]
fn facts_attach_to_the_enclosing_symbol_exactly_once() {
    // (s:Symbol {name:'services/auth_service.py::AuthService.get_me'})-[:READS]->(:Column {name:'user.nickname'}) 가 있다
    // (:File {name:'services/auth_service.py'})-[:READS]->() 는 0개
    // (:Endpoint {name:'GET /api/v2/auth/me'})-[:HANDLED_BY]->(:Symbol) 1개, 같은 엔드포인트의 HANDLED_IN 은 0개
    // (s:Symbol)-[:MAKES]->(:ApiCall) 가 fe 의 getMe 에서 나간다
}

#[test]
fn opaque_and_star_imports_are_flagged() {
    // (:File {name:'services/report_service.py'})-[r:IMPORTS]->(:File {name:'services/word_service.py'}) 의 r.opaque = true
    // 같은 파일 → auth_service.py 의 r.opaque = false
}

#[test]
fn duplicate_symbol_names_keep_the_first() {       // Review Focus 1
    // be 에 dup.py 를 써 넣는다: "if X:\n    def f():\n        pass\nelse:\n    def f():\n        pass\n"
    //   — 조건부 정의는 모듈 수준이 아니므로 심볼이 아니다. 대신 모듈 수준에서 두 번: "def f():\n    pass\n\ndef f():\n    return 1\n"
    // 인덱싱이 성공하고 dup.py::f 는 1개, line 은 1
}
```

- [ ] **Step 3: 실패를 확인한다** — Run: `cargo test --test index` / Expected: 새 테스트 4개 FAIL.

- [ ] **Step 4: `graph.rs`·`index.rs` 를 고친다** — `graph::build` 에 `symbols(builder, repo)` 와 `symbol_links(builder, repo)` 를 더하고, 기존 `table_uses`/`endpoints_and_calls` 의 출발 노드를 "심볼이 있으면 심볼" 로 바꾼다. 같은 `uid` 의 노드는 처음 것만 남긴다. `EdgeRow` 에 `opaque: bool`, `reexport_all: bool` 을 더한다. `status`/`render_status` 에 세 숫자를 더한다.

- [ ] **Step 5: 전체를 확인한다** — Run: `cargo test` / Expected: 전부 PASS. 파일 수를 세는 기존 기대값은 픽스처 3개 추가에 맞춰 고친다. `impact` 기존 테스트 중 "파일 hit" 을 기대하던 것이 심볼 hit 으로 바뀌어 깨지면 Task 5 에서 다루므로, 여기서는 `files()` 도우미가 `hit.file` 을 쓰는지 확인해 그대로 통과하게 둔다(Hit 의 `file` 은 심볼에서도 파일이다).

- [ ] **Step 6: 커밋** — `git add -A && git commit -m "feat: 심볼 노드와 사용 관계를 그래프에 기록"`

---

### Task 5: 심볼 단위 영향 범위

**Files:**
- Modify: `src/impact.rs`
- Create: `src/impact_symbols.rs`(보충 1·2), `src/lib.rs`
- Test: `tests/impact.rs`(추가)

**Interfaces:**
- Consumes: Task 4 의 그래프.
- Produces:
  - `Target::Symbol { repo: String, path: String, name: String }`, `display()` 는 `{repo}/{path}::{name}`. `parse_target` 은 `::` 가 든 문자열을 심볼로 읽는다(앞부분은 기존 파일 해석 규칙).
  - `Hit` 에 `basis: Basis` — `enum Basis { Linked, NameOnly, UnknownImporter }`. 출력에서 `NameOnly` 는 ` (이름만 일치)`, `UnknownImporter` 는 ` (심볼 미상)` 를 붙이고 둘 다 `Confidence::Low`.
  - `Coverage` 에 `name_only: usize`, `unknown_importers: usize`(이 조회에서 넣은 수), `unresolved_method_calls: usize`(앱 전체). `coverage_section` 이 한 줄 더 찍는다: `이름만 일치 N · 심볼 미상 파일 N · 수신자 미상 호출 N`.
  - `hit_line`: Symbol 은 `{파일}::{심볼}:{줄}  [{symbol_kind}]`.

출발 집합과 보충 1·2 는 스펙 "영향 범위 탐색" 을 그대로 따른다. 이 계획이 더 정하는 것:

- 클래스의 메서드는 `MATCH (m:Symbol {app:$app, file:$file, parent:$class})` 로 찾는다.
- 보충 1·2 는 **의존하는 쪽(Dependents) 탐색에만** 넣는다. 각 단계에서 새로 닿은 노드들에 대해 한 번씩 질의하고, 결과는 그 단계의 `extra` 로 다음 단계에 합친다(기존 `column_unknown_users` 와 같은 자리).
- 보충 1: 새로 닿은 노드 중 `symbol_kind = 'method'` 인 것의 메서드 이름(`name` 의 마지막 `.` 뒤)마다 `MATCH (b:Symbol {app:$app}) WHERE b.unresolved_calls CONTAINS $needle`(`$needle = "|m|"`).
- 보충 2: 새로 닿은 Symbol 의 파일 uid 집합에서 시작해 `reexport_all = true` 인 `IMPORTS` 를 거꾸로 따라 닫힘을 구하고(반복 한도 8), 그 파일들로 들어오는 `opaque = true` 인 `IMPORTS` 의 출발 File 을 넣는다.
- 이미 `Linked` 로 닿은 노드는 보충으로 다시 넣지 않는다(기존 "먼저 닿은 것이 남는다" 규칙 그대로).

- [ ] **Step 1: 실패하는 테스트를 쓴다** — 도우미 `names(hits) -> Vec<String>`(`{repo}/{name}`, 정렬).

```rust
#[test]
fn method_target_reaches_callers_not_whole_files() {
    let r = report(&common::fixture(), "be/services/auth_service.py::AuthService.get_me");
    let n = names(&r.dependents);
    assert!(n.contains(&"be/services/report_service.py::ReportService.build".to_string()), "{n:?}");
    assert!(n.contains(&"fe/src/pages/Badge.tsx::useBadge".to_string()), "{n:?}");      // 엔드포인트 → ApiCall → getMe → useBadge
    assert!(!n.iter().any(|x| x.ends_with("report_service.py::summarize")), "{n:?}");   // 같은 파일이지만 부르지 않는다
}

#[test]
fn class_target_starts_from_all_its_methods() {
    let r = report(&common::fixture(), "be/services/base_service.py::BaseService");
    let n = names(&r.dependents);
    assert!(n.contains(&"be/services/report_service.py::ReportService".to_string()));        // EXTENDS
    assert!(n.contains(&"be/services/report_service.py::ReportService.audit".to_string()));  // OVERRIDES + super().audit
}

#[test]
fn name_only_callers_are_shown_as_low_confidence() {
    // 임시 파일 be/services/sink.py: "class Sink:\n    def write(self, n):\n        return n\n"
    let dir = common::fixture();
    std::fs::write(common::app_root(&dir).join("be/services/sink.py"), "class Sink:\n    def write(self, n):\n        return n\n").unwrap();
    let r = report(&dir, "be/services/sink.py::Sink.write");
    let hit = r.dependents.iter().find(|h| h.name.ends_with("ReportService.build")).unwrap();
    assert_eq!((hit.basis, hit.confidence), (Basis::NameOnly, Confidence::Low));
    assert_eq!(r.coverage.name_only, 1);
    assert!(impact::render(&r).contains("(이름만 일치)"));
}

#[test]
fn opaque_importer_is_kept_as_a_file_level_hit() {
    let r = report(&common::fixture(), "be/services/word_service.py");   // 파일 대상이어도 그 심볼들에 닿는다
    let hit = r.dependents.iter().find(|h| h.label == "File" && h.name == "services/report_service.py").unwrap();
    assert!(matches!(hit.basis, Basis::UnknownImporter | Basis::Linked));
    // 심볼 대상으로 보면 반드시 UnknownImporter 로 나온다
    let first = first_symbol_of(&common::fixture(), "be/services/word_service.py");   // search 로 얻는다
    let r = report(&common::fixture(), &first);
    let hit = r.dependents.iter().find(|h| h.label == "File" && h.name == "services/report_service.py").unwrap();
    assert_eq!(hit.basis, Basis::UnknownImporter);
}

#[test]
fn unknown_symbol_target_is_an_error() {              // Review Focus 4
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let err = impact::parse_target(&mut s, &app, &common::app_root(&dir), "be/services/auth_service.py::nosuch").unwrap_err();
    assert!(err.to_string().contains("찾지 못했습니다"));
}

#[test]
fn column_impact_is_narrower_than_before_but_keeps_the_page() {
    let r = report(&common::fixture(), "user.nickname");
    let f = files(&r.dependents);
    assert!(f.contains(&"fe/src/pages/ProfilePage.tsx".to_string()), "{f:?}");
    assert!(!f.contains(&"be/services/word_service.py".to_string()), "{f:?}");
}
```

- [ ] **Step 2: 실패를 확인한다** — Run: `cargo test --test impact` / Expected: 새 테스트 FAIL.

- [ ] **Step 3: 구현한다** — `impact.rs` 가 800줄을 넘지 않게 보충 질의 둘과 `Basis` 를 `src/impact_symbols.rs` 에 둔다.

- [ ] **Step 4: 전체를 확인한다** — Run: `cargo test` / Expected: 전부 PASS. 기존 `column_change_reaches_the_frontend_page` 등은 `files()` 기준이라 그대로 통과해야 한다. 통과하지 않으면 사슬이 끊긴 것이므로(반목표) 기대값이 아니라 원인을 고친다.

- [ ] **Step 5: 커밋** — `git add -A && git commit -m "feat: 심볼 단위 영향 범위와 이름만 일치·심볼 미상 보충 추가"`

---

### Task 6: outline, 검색, 기록, 명령

**Files:**
- Create: `src/outline.rs`, `NOTICE`
- Modify: `src/lib.rs`, `src/notes.rs`, `src/ops.rs`, `src/main.rs`, `src/mcp.rs`, `README.md`, `skills/real-graph/SKILL.md`
- Test: `tests/outline.rs`(새로), `tests/notes.rs`, `tests/cli.rs`(추가)

**Interfaces:**
- Consumes: Task 4·5.
- Produces:
  - `outline::outline(store: &mut Store, app: &AppRef, cwd: &Path, raw: &str) -> Result<String>` — `raw` 는 파일, 폴더(레포 이름으로 시작하거나 cwd 기준), `repo:<이름>`. 아무것도 가리키지 않으면 오류.
  - `ops::outline(home, cwd, app: Option<&str>, target: &str) -> Result<String>`(낡으면 재인덱싱하는 `fresh` 경로).
  - CLI `real-graph outline <TARGET> [--app NAME]`, MCP 도구 `outline`(인자 `target`, `app`).
  - `notes::search` 가 `Symbol` 도 찾는다: label `Symbol`, target `{repo}/{파일}::{심볼}`.
  - `notes::anchor_keys` 가 `Target::Symbol` 을 받는다. `notes_around` 는 심볼 키에서 그 파일 키(`{프로젝트}|File|{파일}`)도 더한다(컬럼 → 테이블과 같은 자리).

`outline` 출력(상수 `MAX_OUTLINE_LINES = 200`, 넘으면 `… 외 N개`):

```
be/services/report_service.py
  def summarize(rows)                                   :5-6
      used by 1곳: services/report_service.py::ReportService.build
  class ReportService(BaseService)                      :9-21
    def __init__(self)                                  :10-11
    def build(self, user_id, sink)                      :13-17
        uses    services/auth_service.py::AuthService.get_me, …
        수신자 미상 호출  write
```

- 파일: 심볼을 줄 순서로, 메서드는 클래스 아래 들여쓰기. 심볼마다 `시그니처  :시작-끝  doc` 한 줄, 그 아래 있는 것만: `reads`/`writes  table(col, …)`, `uses`(직접 나가는 `USES`, 최대 5개 뒤 `…`), `수신자 미상 호출`, `used by N곳: 처음 3개`.
- 폴더·레포: 그 아래 파일마다 한 줄 `경로  — 최상위 심볼 이름들(쉼표)`. 심볼이 없는 파일은 경로만.

- [ ] **Step 1: 실패하는 테스트를 쓴다**

```rust
// tests/outline.rs
#[test]
fn file_outline_shows_signatures_ranges_and_links() {
    let out = outline_of("be/services/report_service.py");
    assert!(out.contains("class ReportService(BaseService)"), "{out}");
    assert!(out.contains("def build(self, user_id, sink)"), "{out}");
    assert!(out.contains(":13-17"), "{out}");
    assert!(out.contains("services/auth_service.py::AuthService.get_me"), "{out}");
    assert!(out.contains("수신자 미상 호출  write"), "{out}");
    let auth = outline_of("be/services/auth_service.py");
    assert!(auth.contains("reads  user(user_id, nickname)"), "{auth}");
    assert!(auth.contains("used by"), "{auth}");
}

#[test]
fn folder_outline_lists_files_with_top_level_symbols() {
    let out = outline_of("be/services");
    assert!(out.contains("services/report_service.py  — summarize, ReportService, export_all"), "{out}");
    assert!(!out.contains("def build"), "{out}");
}

#[test]
fn outline_of_nothing_is_an_error() {
    assert!(try_outline("be/nosuch").unwrap_err().to_string().contains("찾지 못했습니다"));
}

// tests/notes.rs
#[test]
fn notes_on_a_symbol_show_for_the_symbol_and_its_file() {
    // note --on be/services/auth_service.py::AuthService.get_me → impact 그 심볼, impact 그 파일 둘 다에 나온다
    // 파일에 붙인 기록은 그 파일의 심볼을 볼 때도 나온다
}

#[test]
fn search_finds_symbols() {
    // search "get_me" → "[Symbol] be/services/auth_service.py::AuthService.get_me" 가 있다
}

// tests/cli.rs
#[test]
fn cli_and_mcp_expose_outline() {
    // run_cli(["outline", "be/services/auth_service.py"]) 성공, stdout 에 "class AuthService"
    // mcp_session: tools/list 에 outline 이 있고 tools/call outline 이 같은 내용을 준다
}
```

- [ ] **Step 2: 실패를 확인한다** — Run: `cargo test --test outline --test notes --test cli` / Expected: 새 테스트 FAIL.

- [ ] **Step 3: 구현한다**

- [ ] **Step 4: 문서를 고친다**
  - `NOTICE`: codegraph(https://github.com/colbymchenry/codegraph, MIT, Copyright (c) 2026 Colby Mchenry)의 추출 규칙을 참조했다는 고지와 MIT 전문.
  - `README.md`: 명령 표에 `outline`, "무엇을 추출하나" 에 심볼, "한계" 의 "레포 안은 파일 단위다" 를 "Python·TypeScript·React 는 심볼 단위, 수신자를 모르는 호출은 이름만 일치로 나온다" 로 고친다. 배지는 그대로(새 기술 없음).
  - `skills/real-graph/SKILL.md`: "파일을 열기 전에 `outline` 을 먼저", 대상 표기에 `파일::심볼`, 결과의 `(이름만 일치)`·`(심볼 미상)` 을 읽는 법.

- [ ] **Step 5: 전체를 확인한다** — Run: `cargo test && cargo clippy --all-targets -- -D warnings` / Expected: 전부 PASS, 경고 없음.

- [ ] **Step 6: 커밋** — `git add -A && git commit -m "feat: outline 명령과 심볼 검색·기록 추가"`

---

### Task 7: english-note 수용 확인

**Files:**
- Create: `docs/acceptance/2026-12-english-note-symbols.md`

- [ ] **Step 1: 다시 인덱싱한다** — Run: `cargo build --release && export REAL_GRAPH_HOME=$(mktemp -d) && (cd ../english-note && ../real-graph/target/release/real-graph add . && ../real-graph/target/release/real-graph status | head -20)` / Expected: 오류 없이 끝난다. 추출기가 죽거나 한도(인덱싱 2초)를 넘으면 원인을 고치고 재현 테스트를 해당 작업의 테스트 파일에 더한다.

- [ ] **Step 2: 조회한다** — `../english-note` 에서:
  - `outline be/services/auth_service.py`, `outline be/services`, `outline fe/src/api/v2`
  - `impact user`(전: 427건), `impact be/services/auth_service.py::AuthService.<메서드 하나>`, `impact fe/src/api/v2/vocabulary.ts`
  - 각 명령의 소요 시간(한도 0.2초)

- [ ] **Step 3: 표본 대조** — 백엔드 메서드 3개와 프론트 함수 2개를 고른다(호출처가 2곳 이상인 것). 각각 `grep -rn "<이름>(" ../english-note/{be,fe/src}` 로 찾은 실제 호출 위치와 `impact <심볼>` 의 "따라 확인할 곳" 을 비교한다. `grep` 에는 있는데 `impact` 에 어떤 형태로도(확정·이름만 일치·심볼 미상) 없는 호출처가 있으면 **반목표 위반**이다: 원인을 고치고 재현 테스트를 더한 뒤 다시 돌린다.

- [ ] **Step 4: 결과를 적는다** — 심볼 수(종류별), `USES` 수, 수신자 미상 호출 수, `opaque` import 수, `impact user` 건수의 전후, 표본 5개의 대조 표(실제 호출처 수 / 확정 / 이름만 일치 / 빠짐), 소요 시간, 다음 단계(Rust, JS/Node.js)로 넘길 것.

- [ ] **Step 5: 커밋** — `git add -A && git commit -m "docs: 심볼 단위 그래프 english-note 수용 확인 결과 기록"`
