# real-graph

![Rust](https://img.shields.io/badge/Rust-1.99-orange.svg)

[![Buy Me A Coffee](https://img.shields.io/badge/Buy%20Me%20A%20Coffee-FFDD00?style=for-the-badge&logo=buy-me-a-coffee&logoColor=black)](https://buymeacoffee.com/teinam)

[English](README.md) | 한국어

AI 코딩 에이전트를 위한 코드 그래프다. 레포를 임베디드 그래프 DB 에 인덱싱해 두고, 에이전트가 코드를 다시 훑지 않아도 두 가지 질문에 답한다.

1. **이 파일에 무엇이 있나?** `outline` 이 심볼마다 시그니처, 줄 범위, 읽고 쓰는 테이블, 부르는 곳을 준다.
2. **이것을 고치면 무엇을 따라 확인해야 하나?** `impact` 가 함수를 부르는 곳, 엔드포인트를 부르는 프론트엔드 호출, 컬럼을 읽는 코드를 레포를 넘어 찾아 준다.

CLI 이면서 MCP 서버이고, Claude Code 와 Codex 양쪽의 플러그인이다. 그래프는 임베디드 그래프 DB [Relate](https://github.com/relatedb/relate) 에 저장하므로 따로 띄울 서버가 없다.

## 목차

- [동작 원리](#동작-원리)
- [설치](#설치)
- [빠른 시작](#빠른-시작)
- [명령](#명령)
- [MCP 도구](#mcp-도구)
- [대상 표기](#대상-표기)
- [출력 읽는 법](#출력-읽는-법)
- [무엇을 추출하나](#무엇을-추출하나)
- [참조를 어떻게 푸나](#참조를-어떻게-푸나)
- [한계](#한계)
- [앱, 레포, 체크아웃](#앱-레포-체크아웃)
- [개발](#개발)

## 동작 원리

```
레포 ──tree-sitter──▶ 사실 ──해석──▶ 그래프(Relate) ──▶ CLI / MCP 도구
 *.py *.ts *.tsx *.js   심볼, import,    File, Symbol,       outline, impact,
 *.jsx *.mjs *.cjs      호출, SQL        Endpoint, ApiCall,  search, note
 *.rs *.sql                              Table, Column
```

- **파싱.** 파일마다 tree-sitter 로 읽는다. 컴파일하거나 실행하지 않고 언어 서버도 필요 없다. 이 레포(58 파일, 심볼 약 800개)를 인덱싱하는 데 1초쯤 걸린다.
- **해석.** 확실히 풀리는 참조만 확정으로 잇는다: 같은 파일, import, `self`/`this`, 코드에 타입이 적힌 수신자. 타입을 모르는 수신자의 메서드 호출은 이름으로 남겨 "이름만 일치" 로 보여 준다. 조용히 버리는 것은 없다.
- **레포를 넘는 연결.** 프론트엔드의 `axios`/`fetch` 호출을 메서드와 경로가 같은 백엔드 엔드포인트와 짝짓는다. SQL 문자열은 스키마 파일의 테이블·컬럼에 잇는다.
- **최신 유지.** 조회할 때 마지막 인덱싱 뒤로 파일이 바뀌었으면 먼저 다시 인덱싱한다.
- **기억.** 기록(규칙, 함정, 리뷰 지적)을 파일·심볼·엔드포인트·테이블·컬럼에 붙여 두면 그 대상의 `impact` 에 계속 함께 나온다.

## 설치

Rust 1.99 이상이 필요하다. 바이너리를 먼저 설치한다. 플러그인의 MCP 서버가 `real-graph serve` 를 실행하므로 `real-graph` 가 `PATH` 에 있어야 한다.

```bash
cargo install --git https://github.com/TeiNam/code-agent-real-graph   # GitHub 에서 바로
cargo install --path .                                            # 받아 둔 폴더에서
real-graph --version
```

### Claude Code 플러그인

이 레포가 플러그인이면서 마켓플레이스다. Claude Code 안에서:

```
/plugin marketplace add TeiNam/code-agent-real-graph
/plugin install real-graph@real-graph
```

Claude Code 2.1.275 이상은 한 줄로 된다: `/plugin install real-graph --marketplace TeiNam/code-agent-real-graph`. 설치하지 않고 받아 둔 폴더로 써 보려면 `claude --plugin-dir /path/to/code-agent-real-graph`.

### Codex 플러그인

```bash
codex plugin marketplace add TeiNam/code-agent-real-graph
codex plugin add real-graph@real-graph
```

받아 둔 폴더도 된다: `codex plugin marketplace add /path/to/code-agent-real-graph`. `codex plugin list --marketplace real-graph` 와 `codex mcp list` 로 확인한다.

두 플러그인 모두 스킬 `real-graph`(언제 어떤 도구를 부를지)와 MCP 도구 다섯 개를 붙인다. 도구가 뜨지 않으면 같은 셸에서 `real-graph --version` 이 되는지 본다.

### MCP 서버만 쓰기

플러그인 없이도 MCP 클라이언트가 stdio 로 서버를 실행할 수 있다. Codex 는 `~/.codex/config.toml` 에 추가한다.

```toml
[mcp_servers.real-graph]
command = "real-graph"
args = ["serve"]
```

## 빠른 시작

```bash
cd ~/projects/my-app             # git 레포 하나, 또는 repos.txt 가 있는 폴더
real-graph add .                 # 앱으로 등록하고 인덱싱한다
real-graph outline src/notes.rs  # 파일을 열지 않고 구조 보기
real-graph impact src/extract/tree.rs::line   # 이 함수에 의존하는 곳
real-graph impact user.nickname  # 이 컬럼을 읽고 쓰는 곳
real-graph search receiver_key   # 이름 일부로 대상 찾기
```

파일의 `outline`:

```
real-graph/src/notes.rs
  pub const SEARCH_LIMIT: usize = 50                    :17  검색 결과 최대 개수.
      used by 1곳: src/notes.rs::search
  pub enum NoteKind                                     :21-26
      used by 12곳: src/notes.rs::NoteKind.as_str, src/notes.rs::NoteKind.from_str, src/notes.rs::add_note, …
    pub fn as_str(self) -> &'static str                 :29-36
        uses    src/notes.rs::NoteKind
        used by 1곳: src/notes.rs::add_note
  fn strings(values: &[String]) -> Value                :72-74
      uses    src/store.rs::list, src/store.rs::s
      수신자 미상 호출  collect, map, iter
      used by 2곳: src/notes.rs::akeys_of, src/notes.rs::notes_for
```

함수의 `impact`:

```
대상: real-graph/src/extract/tree.rs::line

따라 확인할 곳 (이 대상에 의존)
  real-graph
    src/extract/python.rs::routes:513  [function]  USES → src/extract/tree.rs::line
    src/extract/rust_symbols.rs::Builder.add:133  [method]  USES → src/extract/tree.rs::line
    src/extract/python.rs::visit:126  [function]  USES → src/extract/python.rs::routes
    …
```

## 명령

| 명령 | 하는 일 |
|---|---|
| `real-graph add <경로>` | git 레포나 `repos.txt` 가 있는 폴더를 앱으로 등록하고 인덱싱한다 |
| `real-graph add --app <이름> <경로>...` | 떨어져 있는 레포 폴더들을 한 앱으로 묶는다 |
| `real-graph index` | 다시 인덱싱한다. 조회할 때 파일이 바뀌었으면 알아서 한다 |
| `real-graph impact <대상>` | 대상에 의존하는 곳과 대상이 의존하는 곳을 보여 준다 |
| `real-graph outline <파일\|폴더\|repo:이름>` | 파일이면 심볼의 시그니처·줄 범위·테이블·부르는 곳과 불리는 곳을, 폴더나 레포면 파일별 최상위 심볼 이름을 보여 준다 |
| `real-graph search <검색어>` | 이름·경로 일부로 파일, 심볼, 엔드포인트, 테이블·컬럼을 찾는다 |
| `real-graph note <내용> --on <대상> --kind <종류>` | 기록을 붙인다. `--on` 은 여러 번 줄 수 있고, 종류는 `rule`·`pitfall`·`review`·`summary` |
| `real-graph forget <id>` | 기록을 지운다 |
| `real-graph status` | 레포 상태, 심볼 수, 해석하지 못한 것 전부, 대상이 사라진 기록을 보여 준다 |
| `real-graph serve` | stdio MCP 서버로 실행한다 |

앱은 명령을 실행한 폴더로 정해진다. 다른 앱을 보려면 `--app <이름>` 을 준다. 그래프는 `~/.real-graph/` 에 있고 `REAL_GRAPH_HOME` 으로 옮길 수 있다.

## MCP 도구

| 도구 | 에이전트가 부르는 때 |
|---|---|
| `outline` | 파일을 열기 전. 그 뒤에는 필요한 줄 범위만 읽는다 |
| `impact` | 함수, 엔드포인트, 요청·응답 모델, 스키마, SQL 을 고치기 전 |
| `search` | 대상의 정확한 이름을 모를 때. 결과의 target 을 그대로 `impact` 에 넘긴다 |
| `note` | 코드에 없는 규칙이나 함정을 알게 됐을 때 |
| `forget` | 기록이 틀렸거나 낡았을 때 |

함께 들어 있는 스킬(`skills/real-graph/SKILL.md`)이 언제 무엇을 부를지, 결과의 어느 부분을 직접 확인해야 하는지 알려 준다.

## 대상 표기

| 대상 | 예 |
|---|---|
| 파일 | `be/services/auth_service.py` |
| 심볼(함수·메서드·클래스·컴포넌트) | `be/services/auth_service.py::AuthService.get_me` |
| Rust 파일 안 모듈의 심볼 | `src/lib.rs::tests.it_works` |
| 엔드포인트 | `"GET /api/v2/auth/me"` |
| 테이블, 컬럼 | `user`, `user.nickname` |
| 레포, 앱 | `repo:be`, `app` |

심볼로 물으면 파일로 물을 때보다 좁게 나온다.

## 출력 읽는 법

| 표시 | 뜻 |
|---|---|
| `따라 확인할 곳 (이 대상에 의존)` | 대상에 의존하는 곳. 대상을 고치면 함께 확인한다 |
| `이 대상이 의존하는 곳` | 대상이 의존하는 곳 |
| `uses` / `used by N곳` | 심볼에서 나가는, 심볼로 들어오는 확정 연결 |
| `reads` / `writes` | 심볼이 읽고 쓰는 테이블·컬럼 |
| `수신자 미상 호출` | 수신자 타입을 몰라 이름으로 남긴 메서드 호출 |
| `(이름만 일치)` | 타입을 모르는 수신자에서 이 이름의 메서드를 부른 곳. 그 줄을 읽어 확인한다 |
| `(심볼 미상)` | 대상의 모듈을 통째로 가져와 어느 심볼을 쓰는지 모르는 파일 |
| `(확신 낮음)`, `(컬럼 미상)` | 실행 때 조립되는 SQL. 테이블은 알고 컬럼은 모른다 |
| `⚠ 낡음` | 레포가 바뀌었는데 다시 인덱싱하지 못했다(다른 프로세스가 쓰는 중) |
| `범위` | 어느 커밋을 인덱싱했고 해석하지 못한 것이 몇 개인지. 0 이 아니면 그만큼 빠진 연결이 있을 수 있다 |

## 무엇을 추출하나

| 스택 | 추출하는 것 |
|---|---|
| Python (`*.py`) | 함수, 클래스, 메서드, 모듈 수준 대문자 상수(`if`·`try`·`with` 아래에서 정의한 것 포함), 시그니처·줄 범위·docstring 첫 줄, 사용·상속·재정의 |
| FastAPI | `APIRouter`·`include_router` 접두를 이어 붙인 엔드포인트와 핸들러 |
| TypeScript·JavaScript·React (`*.ts`, `*.tsx`, `*.js`, `*.jsx`, `*.mjs`, `*.cjs`) | 함수, 클래스, 메서드, 인터페이스, 타입, enum, 내보낸 상수, 컴포넌트, 훅. JSX 와 타입 표기도 사용으로 본다 |
| Node.js CommonJS | `require('./a')`(모듈·구조 분해·`.이름`), `module.exports = { … }`, `module.exports = X`, `exports.f = …`, `module.exports = require(…)` |
| axios·fetch | `baseURL` 을 붙인 API 호출, 백엔드 엔드포인트와 짝지음 |
| Rust (`*.rs`) | 함수, struct, enum, trait, `impl` 메서드, 타입 별칭, `const`·`static`. `use`·`mod` 경로, 같은 레포의 다른 크레이트, `impl Trait for`(상속), 매크로 인자 안의 호출 |
| MySQL (`*.sql`, Python·Rust 안의 SQL 문자열) | 테이블·컬럼, 어느 심볼이 읽고 쓰는지. `db.select("table", …)` 같은 헬퍼 호출 |

그 밖의 스택으로 된 레포는 등록과 기록만 된다.

## 참조를 어떻게 푸나

확정으로 잇는 것:

- 같은 파일에서 정의했거나 import 한 이름(별칭, 재내보내기, barrel, `export *` 포함)
- `self.m()`, `this.m()`, `Self::m()`. 부모 클래스에서 물려받은 메서드와 trait 의 기본 메서드까지 찾는다
- import 한 모듈의 `module.f()`, Rust 의 `Type::f()` 와 `crate::a::f()` 경로
- 코드에 타입이 적힌 수신자: 타입 표기가 있는 매개변수·변수, `x = Repo()`, `let x = Repo::new()`, 구조체·클래스 필드. Rust 의 `&`, `Box`, `Arc`, `Rc` 는 벗기되 그 위의 `clone()` 은 포장 타입의 것으로 둔다
- 타입을 아는 수신자의 메서드를 값으로 넘긴 것(`register(svc.get_me)`)

나머지는 추측하지 않고 남긴다. 모르는 수신자는 이름만 일치로, 통째 import 는 파일 단위 연결로, 읽지 못한 것은 `status` 의 개수로 나온다.

## 한계

- **타입 추론은 하지 않는다.** 모듈 수준 이름을 가리는 지역 변수는 틀린 연결을 만들 수 있다. 수신자 타입은 감싸는 함수·클래스 안에서 이름으로만 모은다.
- **흔한 메서드 이름은 결과가 길다.** `repo` 의 타입을 모르는 `repo.save()` 는 이름이 `save` 인 모든 메서드에 이름만 일치로 나온다.
- **실행 때 조립되는 SQL 은 테이블까지만 안다.** f-string 이나 이어 붙인 SQL 은 확신 낮음·컬럼 미상으로 이어진다. 스키마 파일에 `CREATE TABLE` 이 없는 테이블은 `status` 에 나온다.
- **Rust.** 엔드포인트(axum·actix)와 HTTP 호출(reqwest)은 읽지 않는다. `#[path]` 모듈과 `macro_rules!` 본문도 읽지 않는다. 타입과 다른 파일에 적은 `impl` 의 메서드는 그 타입에 붙지 않는다. 한 타입의 고유 메서드와 trait 메서드가 이름이 같으면 심볼 하나로 합쳐진다. `Cargo.toml` 의 의존성 별칭은 따라가지 않는다.
- **Node.js.** Express 라우트는 읽지 않는다. `module.exports = { f() {…} }` 처럼 객체 안에서 바로 정의한 함수는 심볼이 아니다. 조건문·함수 안의 `module.exports` 는 무시한다. 한 파일의 두 함수가 같은 지역 이름으로 `require` 하면 하나로 본다. `package.json` 의 `main` 은 읽지 않는다. `*.min.js` 는 건너뛴다.
- **한 레포는 한 앱에만 속한다.** 이미 다른 앱에 속한 폴더를 등록하면 오류가 난다.
- **쓰기는 한 번에 한 프로세스만 한다.** 다른 프로세스가 쓰는 동안의 조회는 낡음 경고와 함께 답한다.
- 프로젝트 간 유사도(벡터), 파일 수정 시 자동 경고는 없다.

## 앱, 레포, 체크아웃

앱은 함께 바뀌는 레포 하나 이상이다. `real-graph add <폴더>` 는 그 폴더의 `repos.txt`(한 줄에 레포 폴더 하나, 뒤에 원격 URL 을 적을 수 있고 `#` 은 주석)를 읽거나, 폴더 자체를 레포 하나로 본다. 한 폴더 아래에 있지 않은 레포는 `real-graph add --app <이름> <경로>...` 로 묶는다.

워크트리나 두 번째 클론은 따로 인덱싱된다(브랜치가 다르면 코드가 다르므로). 기록은 원격 URL 로 식별한 프로젝트에 붙으므로, 한 체크아웃에서 남긴 기록이 다른 체크아웃에서도 보인다.

## 개발

```bash
cargo test
cargo fmt
cargo clippy --all-targets -- -D warnings
claude plugin validate .
```

| 경로 | 내용 |
|---|---|
| `src/extract/` | 언어별 추출기, 공통 해석기(`resolve.rs`), SQL 분석(`sql.rs`) |
| `src/index.rs`, `src/graph.rs`, `src/store.rs` | 인덱싱과 Relate 저장소 |
| `src/impact.rs`, `src/outline.rs`, `src/notes.rs` | 조회 |
| `src/mcp.rs` | MCP 서버 |
| `.claude-plugin/`, `.codex-plugin/`, `.agents/plugins/`, `.mcp.json`, `skills/` | 플러그인·마켓플레이스 매니페스트 |
| `docs/superpowers/specs/` | 설계 문서 |
| `docs/acceptance/` | 실제 레포에서 잰 결과 |

심볼 추출 규칙은 [codegraph](https://github.com/colbymchenry/codegraph)(MIT)를 참조했다(`NOTICE`). 코드는 옮기지 않았다.
