# real-graph

![Rust](https://img.shields.io/badge/Rust-1.99-orange.svg)
![License](https://img.shields.io/badge/License-MIT-green.svg)

[![Buy Me A Coffee](https://img.shields.io/badge/Buy%20Me%20A%20Coffee-FFDD00?style=for-the-badge&logo=buy-me-a-coffee&logoColor=black)](https://buymeacoffee.com/teinam)

[English](README.md) | 한국어

AI 코딩 에이전트를 위한 코드 그래프다. 레포를 임베디드 그래프 DB 에 인덱싱해 두고, 에이전트가 코드를 다시 훑지 않아도 두 가지 질문에 답한다.

1. **이 파일에 무엇이 있나?** `outline` 이 심볼마다 시그니처, 줄 범위, 읽고 쓰는 테이블, 부르는 곳을 준다.
2. **이것을 고치면 무엇을 따라 확인해야 하나?** `impact` 가 함수를 부르는 곳, 엔드포인트를 부르는 프론트엔드 호출, 컬럼을 읽는 코드를 레포를 넘어 찾아 준다.

CLI 이면서 MCP 서버이고, Claude Code 와 Codex 양쪽의 플러그인이다. 그래프는 임베디드 그래프 DB [Relate](https://github.com/relatedb/relate) 에 저장하므로 따로 띄울 서버가 없다.

## 목차

- [동작 원리](#동작-원리)
- [측정한 효과](#측정한-효과)
- [설치](#설치)
- [빠른 시작](#빠른-시작)
- [명령](#명령)
- [MCP 도구](#mcp-도구)
- [훅](#훅)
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
 *.jsx *.mjs *.cjs      호출, SQL        Endpoint, ApiCall,  source, search,
 *.rs *.sql                              Table, Column       note
```

- **파싱.** 파일마다 tree-sitter 로 읽는다. 컴파일하거나 실행하지 않고 언어 서버도 필요 없다. 이 레포(58 파일, 심볼 약 800개)를 인덱싱하는 데 1초쯤 걸린다.
- **해석.** 확실히 풀리는 참조만 확정으로 잇는다: 같은 파일, import, `self`/`this`, 코드에 타입이 적힌 수신자. 타입을 모르는 수신자의 메서드 호출은 이름으로 남겨 "이름만 일치" 로 보여 준다. 조용히 버리는 것은 없다.
- **레포를 넘는 연결.** 프론트엔드의 `axios`/`fetch` 호출을 메서드와 경로가 같은 백엔드 엔드포인트와 짝짓는다. SQL 문자열은 스키마 파일의 테이블·컬럼에 잇는다.
- **최신 유지.** 조회할 때 마지막 인덱싱 뒤로 파일이 바뀌었으면 먼저 다시 인덱싱한다.
- **기억.** 기록(규칙, 함정, 리뷰 지적)을 파일·심볼·엔드포인트·테이블·컬럼에 붙여 두면 그 대상의 `impact` 와 그 파일의 `outline` 에 계속 함께 나온다. 기록 뒤에 파일이 바뀌었으면 표시해서, 믿기 전에 확인하게 한다.

## 측정한 효과

작성자의 프로젝트 3개(Rust, Python + TypeScript, Tauri)에서 Claude Code(Sonnet)로 같은 과제를 real-graph 있이·없이 돌려 쟀다. 토큰은 전체 입력 토큰(새 입력 + 캐시 읽기)이다.

| 작업 | 없이 대비 토큰 | 실행 수 |
|---|---|---|
| 코드가 어떻게 동작하는지 묻는 질문 (새 인덱스, 기록 없음) | −29.7%, 턴 −37%, 시간 −17% | 질문 9개 × 4회 |
| 초기 분석 뒤 질문 (쌓인 기록을 읽음) | −12.5% | 질문 9개 × 2회 |
| 수정: 호출처가 많은 함수 하나 (호출처 33곳) | −24.3% | 4회 대 4회 |
| 수정: 여러 파일에 필드 추가 (백엔드·프론트, TS·Rust) | 거의 같음 (−1%) | 과제 2개, 4회 대 4회 |

- 어떻게 동작하는지, 어디에 있는지 물을 때 효과가 가장 큰 듯하다. 질문 9개 중 8개가 토큰을 덜 썼다.
- 수정 작업에서는 이득이 작거나 없지만 나빠진 것도 없다. 수정 24회를 `cargo check`·`tsc` 로 컴파일해 보니 두 조건의 통과율이 같았고, 테스트 픽스처 하나를 빠뜨린 것도 양쪽 1회씩이었다.
- 기록을 채우는 초기 분석에 약 410만 토큰이 들어서, 쌓인 기록은 프로젝트당 질문 30개쯤부터 본전이다. 작업 중에 기록이 저절로 쌓이는 일은 드물다.
- 같은 조건 안에서도 실행마다 30~50% 흔들린다. 수정 작업 수치는 정확한 이득보다 "손해는 없다"로 읽는다. 답 내용은 채점하지 않았고(인용한 `파일:줄` 이 실제로 있는지만 확인), 큰 레포(파일 수천 개)와 Codex 는 재지 않았다.

## 설치

Rust 1.99 이상이 필요하다. 바이너리를 먼저 설치한다. 플러그인의 MCP 서버가 `real-graph serve` 를 실행하므로 `real-graph` 가 `PATH` 에 있어야 한다.

```bash
cargo install --git https://github.com/TeiNam/code-agent-real-graph   # GitHub 에서 바로
cargo install --path .                                            # 받아 둔 폴더에서
real-graph --version
```

`cargo install` 은 바이너리를 `~/.cargo/bin` 에 둔다. 이 폴더가 `PATH` 에 없으면 추가하거나, `PATH` 에 있는 폴더로 링크를 건다.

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

두 플러그인 모두 스킬 `real-graph`(언제 어떤 도구를 부를지)와 MCP 도구 일곱 개를 붙인다. Claude Code 플러그인은 [훅](#훅) 세 개도 함께 설치한다(Codex 플러그인에는 없다). 도구가 뜨지 않으면 같은 셸에서 `real-graph --version` 이 되는지 본다.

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
real-graph explore "hook 이 Read 를 어떻게 막나"  # 관련 심볼의 본문을 한 번에
real-graph source src/hook.rs::cwd_of         # 심볼 하나의 본문
real-graph search receiver_key   # 이름 일부로 대상 찾기
```

파일의 `outline`:

```
real-graph/src/source.rs
  pub const MAX_LINES: usize = 300  :11  한 심볼에서 돌려주는 최대 줄 수.
      used by 1곳: body
  fn body(store: &mut Store, app: &AppRef, cwd: &Path, raw: &str) -> Result<String>  :13-45
      uses    MAX_LINES, src/graph.rs::symbol_name, src/graph.rs::uid, src/impact.rs::Target, …
      수신자 미상 호출  context, first, max, join, …
      used by 1곳: source
  pub fn source(store: &mut Store, app: &AppRef, cwd: &Path, targets: &[String]) -> Result<String>  :48-57  심볼들의 본문. 하나라도 찾지 못하면 오류다.
      uses    body, src/registry.rs::AppRef, src/store.rs::Store
      used by 1곳: src/ops.rs::source
```

함수의 `impact`. 부르는 줄의 코드까지 나오므로 다시 grep 하지 않아도 된다:

```
대상: real-graph/src/extract/tree.rs::line

직접 의존 17곳 (고치면 함께 확인)
  real-graph
    src/extract/python.rs
      :176 report_unresolved  | line: line(node),
      :513 routes  | line: line(decorator),
      …
    src/extract/rust_symbols.rs
      :133 Builder.add  | line: line(node),
    …

간접 의존 202곳
  real-graph 202곳: src/extract/mod.rs, src/extract/python.rs, … 외 파일 18개
```

심볼의 `source`. 파일 전체가 아니라 그 본문만 준다:

```
real-graph/src/hook.rs::cwd_of  :65-68
65  pub fn cwd_of(payload: &str) -> Option<String> {
66      let parsed: Payload = serde_json::from_str(payload).ok()?;
67      (!parsed.cwd.is_empty()).then_some(parsed.cwd)
68  }
```

## 명령

| 명령 | 하는 일 |
|---|---|
| `real-graph add <경로>` | git 레포나 `repos.txt` 가 있는 폴더를 앱으로 등록하고 인덱싱한다 |
| `real-graph add --app <이름> <경로>...` | 떨어져 있는 레포 폴더들을 한 앱으로 묶는다 |
| `real-graph index` | 다시 인덱싱한다. 조회할 때 파일이 바뀌었으면 알아서 한다 |
| `real-graph impact <대상>...` | 직접 의존하는 곳을 부르는 줄의 코드와 함께, 간접 의존은 파일별 개수로, 그리고 대상이 쓰는 것을 보여 준다 |
| `real-graph impact --full <대상>` | 같은 형식에서 줄이지 않는다: 이름만 일치 전부, 간접으로 닿는 파일 전부와 개수, 대상이 쓰는 것 전부 |
| `real-graph explore <질문 또는 이름들>` | 관련 심볼을 골라 본문을 줄 번호와 함께 파일별로 묶어 준다(16,000자까지). 그것이 부르는 것, 누가 쓰는지, 관련 기록, 경로를 말하면 그 엔드포인트의 핸들러와 호출하는 프론트엔드 코드도 함께 온다. 폴더를 말하면 그 안의 파일마다 고르게 싣고, 스키마를 묻거나 테이블 이름을 말하면 테이블과 컬럼을 적는다 |
| `real-graph source <파일::심볼>...` | 심볼마다 본문을 줄 번호와 함께 준다(심볼당 최대 300줄) |
| `real-graph outline <파일\|폴더\|repo:이름>...` | 파일이면 심볼의 시그니처·줄 범위·테이블·부르는 곳과 불리는 곳을, 폴더나 레포면 파일별로 내보낸 심볼의 시그니처를(폴더가 크면 이름만) 보여 준다 |
| `real-graph search <검색어>` | 이름·경로 일부로 파일, 심볼, 엔드포인트, 테이블·컬럼을 찾고, 본문에 검색어의 낱말이 모두 나오는 기록도 찾는다 |
| `real-graph note <내용> --on <대상> --kind <종류>` | 기록을 붙인다. `--on` 은 여러 번 줄 수 있고, 종류는 `rule`·`pitfall`·`review`·`summary` |
| `real-graph forget <id>` | 기록을 지운다 |
| `real-graph status` | 레포 상태, 심볼 수, 해석하지 못한 것 전부, 대상이 사라진 기록을 보여 준다 |
| `real-graph serve` | stdio MCP 서버로 실행한다 |
| `real-graph hook <session-start\|prompt\|pre-read>` | 플러그인 훅이 부른다. 훅 입력을 stdin 으로 받는다 |

앱은 명령을 실행한 폴더로 정해진다. 다른 앱을 보려면 `--app <이름>` 을 준다. 그래프는 `~/.real-graph/` 에 있고 `REAL_GRAPH_HOME` 으로 옮길 수 있다.

## MCP 도구

| 도구 | 에이전트가 부르는 때 |
|---|---|
| `outline` | 파일을 열기 전. 그 뒤에는 필요한 줄 범위만 읽는다 |
| `explore` | 가장 먼저. 어떻게 동작하는지, 흐름, 고치기 전 파악. 질문이나 이름 묶음을 주면 관련 본문을 한 번에 준다 |
| `source` | 파일 대신 함수·클래스 하나만 읽을 때. 여러 대상을 한 번에 받는다 |
| `impact` | 누가 쓰는지 찾을 때, 그리고 함수, 엔드포인트, 요청·응답 모델, 스키마, SQL 을 고치기 전. `full: true` 는 간접으로 닿는 파일 전체와 이름만 일치 전부가 필요할 때만 쓴다. 직접 호출처는 없어도 전부 나온다 |
| `search` | 대상의 정확한 이름을 모를 때. 결과의 target 을 그대로 `impact` 에 넘긴다 |
| `note` | 코드를 읽은 뒤: 파일·함수가 하는 일(`summary`), 코드에 없는 규칙·함정·리뷰 지적 |
| `forget` | 기록이 틀렸거나 낡았을 때 |

함께 들어 있는 스킬(`skills/real-graph/SKILL.md`)이 언제 무엇을 부를지, 결과의 어느 부분을 직접 확인해야 하는지 알려 준다.

## 훅

도구를 설치하는 것만으로는 부족하다. 측정해 보니 MCP 도구만 있을 때 에이전트는 한 번도 부르지 않았다. 그래서 Claude Code 플러그인은 훅 세 개(`hooks/hooks.json`)를 함께 설치한다. 등록된 앱 밖이거나 `real-graph` 가 `PATH` 에 없으면 아무것도 하지 않는다.

| 훅 | 하는 일 |
|---|---|
| `SessionStart` | 이 폴더가 인덱싱돼 있다는 것, 어떤 질문에 어떤 도구를 쓰는지, 코드를 읽은 뒤 기록을 남기라는 것을 알려 준다 |
| `UserPromptSubmit` | 요청에 인덱싱된 파일이 나오면 에이전트가 시작하기 전에 답을 미리 조회해 넣는다. 요청이 그 파일의 심볼을 말하면 그 심볼의 호출처를, 아니면 큰 파일의 구조를 넣는다. 요청에 파일이 없어도, 요청의 낱말이 둘 이상 나오는 이전 작업의 기록을 5건까지 함께 넣는다. 요청이 파일 없이 심볼 이름만 말하면 그 심볼과 그것이 부르는 것의 본문을 넣는다. 요청당 파일 2개, 12,000자까지다(수정 요청이면 4,000자. 미리 넣은 글은 이후 턴마다 다시 읽히기 때문이다). 잘리면 목록이 일부라고 알리고 나머지를 `impact`·`explore` 로 확인하게 한다. 도구를 찾고 부르는 턴이 없어진다 |
| `Read` 의 `PreToolUse` | 인덱싱된 파일을 200줄 이상 읽으려 하면 첫 번째는 그 파일의 구조(기록 포함)를 대신 돌려준다. 범위를 좁힌 읽기, 작은 파일, 같은 세션에서 같은 읽기를 다시 부른 경우는 통과한다 |

## 대상 표기

| 대상 | 예 |
|---|---|
| 파일 | `be/services/auth_service.py` |
| 심볼(함수·메서드·클래스·컴포넌트) | `be/services/auth_service.py::AuthService.get_me` |
| Rust 파일 안 모듈의 심볼 | `src/lib.rs::tests.it_works` |
| 엔드포인트 | `"GET /api/v2/auth/me"` |
| Tauri 명령 | `"TAURI settings_get"` |
| 테이블, 컬럼 | `user`, `user.nickname` |
| 레포, 앱 | `repo:be`, `app` |

심볼로 물으면 파일로 물을 때보다 좁게 나온다.

## 출력 읽는 법

| 표시 | 뜻 |
|---|---|
| `직접 의존 N곳 (고치면 함께 확인)` | 대상을 직접 쓰는 곳. `:15 이름 \| 코드` 는 줄, 그 줄이 속한 심볼, 그 줄의 코드다 |
| `간접 의존 N곳` | 다른 것을 거쳐 대상에 닿는 곳. 레포·파일별 개수로 나온다 |
| `텍스트 확인` | 대상 이름을 텍스트로 찾은 결과. 목록에 이미 있는 줄은 개수만 세고, 나머지(정의, import, 주석, 같은 호출자의 다른 호출)를 보여 준다. 다시 grep 할 필요가 없다 |
| `이 대상이 쓰는 것` | 대상이 쓰는 것 |
| `기록` | 대상에, 또는 그 파일과 파일 안 심볼에 붙은 기록 |
| `기록 뒤 파일이 바뀜` | 기록을 남긴 뒤 파일이 바뀌었다. 맞는지 확인하고 틀렸으면 `forget` 한다 |
| `uses` / `used by N곳` | 심볼에서 나가는, 심볼로 들어오는 확정 연결. 파일 구조가 80줄을 넘으면 빼므로 심볼 하나를 `impact` 로 묻는다 |
| `reads` / `writes` | 심볼이 읽고 쓰는 테이블·컬럼 |
| `수신자 미상 호출` | 수신자 타입을 몰라 이름으로 남긴 메서드 호출 |
| `(이름만 일치)` | 타입을 모르는 수신자에서 이 이름의 메서드를 부른 곳. 그 줄을 읽어 확인한다 |
| `(심볼 미상)` | 대상의 모듈을 통째로 가져와 어느 심볼을 쓰는지 모르는 파일 |
| `(확신 낮음)`, `(컬럼 미상)` | 실행 때 조립되는 SQL. 테이블은 알고 컬럼은 모른다 |
| `⚠ 낡음` | 레포가 바뀌었는데 다시 인덱싱하지 못했다(다른 프로세스가 쓰는 중) |
| `범위` | 어느 커밋을 인덱싱했는지. 해석하지 못한 것의 개수는 `--full` 과 `status` 에 나온다 |

## 무엇을 추출하나

| 스택 | 추출하는 것 |
|---|---|
| Python (`*.py`) | 함수, 클래스, 메서드, 모듈 수준 대문자 상수(`if`·`try`·`with` 아래에서 정의한 것 포함), 시그니처·줄 범위·docstring 첫 줄, 사용·상속·재정의 |
| FastAPI | `APIRouter`·`include_router` 접두를 이어 붙인 엔드포인트와 핸들러 |
| TypeScript·JavaScript·React (`*.ts`, `*.tsx`, `*.js`, `*.jsx`, `*.mjs`, `*.cjs`) | 함수, 클래스, 메서드, 인터페이스, 타입, enum, 내보낸 상수, 컴포넌트, 훅. JSX 와 타입 표기도 사용으로 본다 |
| Node.js CommonJS | `require('./a')`(모듈·구조 분해·`.이름`), `module.exports = { … }`, `module.exports = X`, `exports.f = …`, `module.exports = require(…)` |
| axios·fetch | `baseURL` 을 붙인 API 호출, 백엔드 엔드포인트와 짝지음. 같은 파일의 fetch 래퍼 위에 HTTP 메서드를 모은 객체(`const api = { get: (path) => request(path) }`)도 클라이언트로 본다 |
| Tauri | Rust 의 `#[tauri::command]` 함수와 프론트엔드의 `invoke("이름")` 호출을 짝지어, 명령에서 그것을 부르는 화면까지 잇는다 |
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
- **Rust.** HTTP 엔드포인트(axum·actix)와 HTTP 호출(reqwest)은 읽지 않는다. Tauri 명령만 예외다. `#[path]` 모듈과 `macro_rules!` 본문도 읽지 않는다. 타입과 다른 파일에 적은 `impl` 의 메서드는 그 타입에 붙지 않는다. 한 타입의 고유 메서드와 trait 메서드가 이름이 같으면 심볼 하나로 합쳐진다. `Cargo.toml` 의 의존성 별칭은 따라가지 않는다.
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
| `src/impact.rs`, `src/impact_brief.rs`, `src/outline.rs`, `src/source.rs`, `src/notes.rs` | 조회 |
| `src/hook.rs`, `hooks/` | Claude Code 훅 |
| `src/mcp.rs` | MCP 서버 |
| `.claude-plugin/`, `.codex-plugin/`, `.agents/plugins/`, `.mcp.json`, `skills/` | 플러그인·마켓플레이스 매니페스트 |
| `docs/superpowers/specs/` | 설계 문서 |
| `docs/acceptance/` | 실제 레포에서 잰 결과 |

심볼 추출 규칙은 [codegraph](https://github.com/colbymchenry/codegraph)(MIT)를 참조했다(`NOTICE`). 코드는 옮기지 않았다.

## 라이선스

[MIT](LICENSE)
