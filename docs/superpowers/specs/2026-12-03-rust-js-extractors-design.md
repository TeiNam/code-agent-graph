# Rust · JavaScript/Node.js 추출기 설계 (심볼 그래프 2·3단계)

- 날짜: 2026-12-03
- 바탕: `2026-12-02-symbol-graph-design.md`. 모델·해석 규칙·명령은 그대로 쓰고 추출기만 더한다.
- 참조: codegraph `codegraph-kernel/src/rustlang.rs`, `tsjs/` (무엇을 심볼로 보는지만 참조, 코드는 옮기지 않음)
- 사용자가 "단계별로 계속 진행" 을 지시해, 아래 선택은 만드는 쪽이 정했다(**내 결정**).

## 의도

1단계와 같다: AI 가 파일을 열지 않고 구조를 파악하고, "이 함수를 고치면 누가 부르나" 를 좁힌다.
대상 언어를 사용자가 주로 쓰는 Rust, JavaScript/Node.js 로 넓힌다.

## 접근

| 방식 | 내용 | 판단 |
|---|---|---|
| **기존 해석기에 추출기만 더하기** | 언어별로 `FileScope` 만 만든다 | 고름. 1단계 모델이 언어를 가정하지 않는다 |
| rust-analyzer·tsserver 를 불러 쓰기 | 정확하지만 외부 도구·빌드 환경이 필요 | 버림. 인덱싱 1초 목표와 "설치만 하면 동작" 을 깬다 |
| JS 에 별도 문법(tree-sitter-javascript) | 의존성 하나 추가 | 버림. TSX 문법이 JS·JSX 를 읽는다 |

## 2단계: Rust

**심볼**

| 심볼 | 조건 |
|---|---|
| `function` | 모듈 수준 `fn` |
| `class` | `struct`, `union` |
| `enum` | `enum` |
| `interface` | `trait` |
| `method` | `impl` 블록과 `trait` 본문의 `fn`. 이름은 `Type.method` |
| `type_alias` | `type X = …` |
| `constant` | `const`, `static` |

- 파일 안의 `mod x { … }` 에 든 것은 `x.이름` 으로 적는다(`tests.it_works`).
- `signature`: `pub` 부터 본문 `{` 직전까지. `doc`: 바로 위 `///` 의 첫 줄. `exported`: `pub`(범위 제한 포함),
  trait 메서드와 trait 구현 메서드는 항상 내보낸 것으로 본다.

**모듈과 `use`**

- 파일의 모듈 경로는 가장 가까운 `src/` 기준이다(`src/a/b.rs`·`src/a/b/mod.rs` → `crate::a::b`).
  `tests/`·`benches/`·`examples/` 의 파일은 각자 크레이트 루트다.
- `crate::`, `self::`, `super::`, 자식 모듈 이름, 그리고 **같은 레포 안 크레이트 이름**(`Cargo.toml` 의
  `[lib] name` 또는 `[package] name`)으로 시작하는 경로를 푼다. 그 밖(외부 크레이트)은 버린다.
- `use a::{b, c as d, self}`, `use a::*`(→ 통째 재내보내기), `pub use`(재내보내기)를 다룬다.
- `IMPORTS` 는 `use` 와 본문 안 경로(`crate::a::f()`)에서만 만든다. `mod x;` 선언만으로는 만들지 않는다
  (루트 파일이 모든 모듈의 의존처로 보이는 잡음을 피한다).

**사용 관계**

- 이름, 타입 표기, `Type { … }`, 경로 `a::f`·`Type::assoc`·`Enum::Variant` → 확정으로 푼다.
  경로로 적은 호출은 못 풀면 외부 것이므로 이름으로 남기지 않는다.
- `self.m()`, `Self::m()` → 자기 타입의 메서드(없으면 구현한 trait 의 기본 메서드).
- 수신자 규칙: `x: &Repo` 매개변수, `let x: Repo`, `let x = Repo::new(…)`(`?`·`.await` 포함),
  `let x = Repo { … }`, 구조체 필드(`self.repo`)의 타입을 안다. `&`, `Box`, `Arc`, `Rc` 는 벗긴다.
- 그 밖의 `x.m()` 은 `unresolved_calls` 에 이름으로 남는다(표준 메서드 `iter`·`map` 포함 — 규칙 7 그대로).
- `impl Trait for Type` → `EXTENDS`(Type → Trait), 같은 이름 메서드는 `OVERRIDES`.
- 매크로 인자(`assert_eq!(f(x), …)`)는 문법 트리가 아니라 토큰 열이다. 토큰에서 이름·경로·`.m(` 호출을 읽는다.
- 함수 안에서 선언한 지역 이름(매개변수, `let`, 클로저 인자, 패턴)과 같은 이름의 읽기는 참조로 세지 않는다
  (호출 자리는 센다: `let line = line(node)`).
- SQL 로 보이는 문자열은 Python 과 같은 분석기로 테이블 읽기·쓰기를 만든다. `{` 가 든 문자열은 조립되는 SQL 로 본다.

**하지 않는 것**: axum·actix 엔드포인트와 reqwest 호출, `macro_rules!` 정의, `#[path]`, 타입이 다른 파일에
정의된 `impl` 의 메서드를 그 타입으로 잇기, 제네릭·trait 객체를 통한 호출 해석.

## 3단계: JavaScript / Node.js

- `.js`, `.jsx`, `.mjs`, `.cjs` 를 TSX 문법으로 읽고 TypeScript 추출기를 그대로 쓴다(심볼, 클래스, JSX 컴포넌트,
  훅, axios·fetch 호출, ESM import/export). PascalCase 함수를 컴포넌트로 보는 파일은 `.jsx` 와
  JSX 를 실제로 쓰는 `.js` 다. `*.min.js` 는 읽지 않는다.
- CommonJS 를 더한다.
  - `const x = require('./a')` → 모듈 묶음. `a` 가 `module.exports = 이름` 이면 기본 내보내기 묶음.
  - `const { f, g: h } = require('./a')` → 이름 묶음.
  - `module.exports = { f, g }`, `module.exports = f`, `exports.f = …`, `module.exports.f = …` → 내보낸 이름.
    `exports.f = function…`/화살표는 심볼 `f` 를 만든다. 이름만 나열하는 내보내기는 ESM 의 `export { a }` 처럼
    사용으로 세지 않는다.
- import 경로는 `.js`·`.jsx`·`.mjs`·`.cjs`·`/index.js` 를 더 본다.

**하지 않는 것**: Express 라우트(엔드포인트), `module.exports = { f() {…} }` 처럼 객체 안에서 바로 정의한 함수,
`require` 를 변수 경로로 부르는 것.

## 검증

- 각 언어에 규칙별 테스트(심볼, `use`/`require` 형태, 수신자, 상속, 매크로, SQL, 깨진 파일).
- Rust 는 이 레포 자신을, JS 는 손에 있는 Node 코드를 인덱싱해 심볼 수·`USES` 수·시간을 적고 표본을 `grep` 과 대조한다.
