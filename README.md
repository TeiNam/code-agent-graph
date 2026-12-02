# real-graph

![Rust](https://img.shields.io/badge/Rust-1.99-orange.svg)

여러 git 레포에 걸친 앱의 연결(FE 호출 ↔ BE 엔드포인트 ↔ 테이블·컬럼)을 그래프 DB 에 기억해 둔다.
AI 가 한 곳을 고칠 때 따라 고쳐야 할 곳을, 코드 전체를 다시 훑지 않고 질의 한 번으로 찾게 한다.
CLI 이면서 Claude Code·Codex 가 쓰는 MCP 서버다. 그래프는 임베디드 그래프 DB [Relate](https://github.com/relatedb/relate) 에 저장한다.

## 설치

Rust 1.99 이상이 필요하다. 바이너리 `real-graph` 를 먼저 설치한다(플러그인의 MCP 서버가 이 바이너리를 실행한다).

```bash
cargo install --path .                                   # 받아 둔 폴더에서
cargo install --git https://github.com/TeiNam/code-agent-graph # GitHub 에서 바로
```

### Claude Code 플러그인으로 등록

이 레포는 플러그인이면서 마켓플레이스다(`.claude-plugin/marketplace.json`). Claude Code 안에서:

```
/plugin install real-graph --marketplace TeiNam/code-agent-graph
```

위 한 줄은 Claude Code 2.1.275 이상에서 된다. 그 전 버전이거나 받아 둔 폴더에서 등록하려면 두 단계로 한다.

```
/plugin marketplace add TeiNam/code-agent-graph      # 또는 /plugin marketplace add /path/to/code-agent-graph
/plugin install real-graph@real-graph
```

설치하면 스킬(`real-graph`)과 MCP 도구 다섯 개(`impact`, `outline`, `search`, `note`, `forget`)가 붙는다.
도구가 뜨지 않으면 `real-graph` 가 `PATH` 에 있는지 본다(`real-graph --version`).

## 빠른 시작

```bash
cd ~/projects/english-note      # repos.txt 가 있는 홈 폴더, 또는 git 레포 하나
real-graph add .                # 등록하고 인덱싱한다
real-graph impact user.nickname # 이 컬럼을 고치면 따라 확인할 곳
real-graph outline be/services/auth_service.py  # 파일을 열지 않고 구조 보기
```

`impact` 의 대상은 다음 중 하나다.

| 대상 | 예 |
|---|---|
| 파일 | `be/services/auth_service.py` |
| 심볼(함수·메서드·클래스·컴포넌트) | `be/services/auth_service.py::AuthService.get_me` |
| 엔드포인트 | `"GET /api/v2/auth/me"` |
| 테이블, 컬럼 | `user`, `user.nickname` |
| 레포, 앱 | `repo:be`, `app` |

결과는 "따라 확인할 곳"(이 대상에 의존하는 쪽), "이 대상이 의존하는 곳", 붙어 있는 기록, 그리고 범위(어느 커밋에서 인덱싱했고 해석하지 못한 것이 몇 개인지)다.

## 명령

| 명령 | 하는 일 |
|---|---|
| `real-graph add <경로>` | `repos.txt` 가 있는 폴더나 git 레포를 앱으로 등록하고 인덱싱한다 |
| `real-graph add --app <이름> <경로>...` | 떨어져 있는 레포 폴더들을 한 앱으로 묶는다 |
| `real-graph index` | 다시 인덱싱한다 (조회할 때 파일이 바뀌었으면 자동으로 한다) |
| `real-graph impact <대상>` | 영향 범위를 보여 준다 |
| `real-graph outline <파일\|폴더\|repo:이름>` | 파일이면 심볼의 시그니처·줄 범위·읽고 쓰는 테이블·부르는 곳과 불리는 곳을, 폴더면 파일별 최상위 심볼 이름을 보여 준다 |
| `real-graph search <검색어>` | 이름·경로 일부로 대상(파일, 심볼, 엔드포인트, 테이블·컬럼)을 찾는다 |
| `real-graph note <내용> --on <대상> --kind <종류>` | 대상에 기록을 붙인다. `--on` 은 여러 번 줄 수 있고, 종류는 `rule`·`pitfall`·`review`·`summary` |
| `real-graph forget <id>` | 기록을 지운다 |
| `real-graph status` | 레포 상태, 심볼 수, 해석하지 못한 것, 대상 없는 기록을 보여 준다 |
| `real-graph serve` | stdio MCP 서버로 실행한다 |

앱은 실행한 폴더로 정해진다. 다른 앱을 보려면 `--app <이름>` 을 준다.
그래프는 `~/.real-graph/` 에 저장된다. `REAL_GRAPH_HOME` 으로 바꿀 수 있다.

## 무엇을 추출하나

| 스택 | 추출하는 것 |
|---|---|
| Python (`*.py`) | 심볼(함수, 클래스, 메서드, 모듈 수준 대문자 상수)과 시그니처·줄 범위·docstring 첫 줄, 심볼 사이의 사용·상속·재정의 |
| FastAPI (`*.py`) | `APIRouter`·`include_router` 접두를 이어 붙인 엔드포인트와 그 핸들러, import |
| TypeScript·JavaScript·React (`*.ts`, `*.tsx`, `*.js`, `*.jsx`, `*.mjs`, `*.cjs`) | 심볼(함수, 클래스, 메서드, 인터페이스, 타입, enum, 내보낸 상수, 컴포넌트, 훅)과 사용·상속·재정의. JSX 와 타입 표기도 사용으로 본다 |
| Rust (`*.rs`) | 심볼(함수, struct, enum, trait, `impl` 메서드, 타입 별칭, `const`·`static`)과 사용·`impl Trait for`(상속)·재정의. `use`·`mod` 경로와 같은 레포의 다른 크레이트를 풀고, 매크로 인자 안의 호출도 읽는다 |
| Node.js CommonJS | `require('./a')`(모듈·구조 분해·`.이름`), `module.exports = { … }`·`module.exports = X`·`exports.f = …` |
| axios·fetch (TypeScript·JavaScript) | API 호출과 baseURL, import (재내보내기와 동적 import 포함) |
| MySQL (`*.sql`, Python·Rust 안의 SQL 문자열) | 테이블·컬럼, 어느 파일이 무엇을 읽고 쓰는지. `db.select("table", …)` 같은 헬퍼 호출도 잡는다 |

그 밖의 스택으로 된 레포는 등록과 기록만 된다.

## 한계

- **Python·TypeScript·JavaScript·React·Rust 는 심볼 단위다.** 함수·메서드를 고치면 그것을 부르는 심볼만 따라온다. 확실히 풀리는 사용(같은 파일, import, `self`/`this`, 타입을 아는 수신자)만 확정으로 잇는다.
- **수신자를 모르는 호출은 이름만 일치로 나온다.** `repo.save()` 처럼 `repo` 의 타입을 모르면 이름이 `save` 인 메서드의 영향 범위에 `(이름만 일치)` 로 들어간다. `get`·`save` 같은 흔한 이름은 결과가 길어진다.
- **무엇을 쓰는지 모르는 import 는 파일 단위로 남는다.** 모듈을 통째로 가져와 값으로 넘기거나 동적 import 하는 파일은 `(심볼 미상)` 으로 나온다. 좁히다가 놓치지 않기 위해서다.
- **변수 타입 추론은 하지 않는다.** 같은 이름의 지역 변수가 모듈 수준 심볼을 가리면 틀린 연결이 생길 수 있고, 수신자 타입은 감싸는 함수·클래스 안에서 이름으로만 모은다(같은 이름의 지역 변수가 모듈 수준 객체를 가려도 구분하지 못한다).
- **해석하지 못한 것은 버리지 않고 센다.** 경로가 변수인 호출, 풀리지 않는 별칭 import, 파싱하지 못한 파일은 `status` 에 나오고 `impact` 의 범위에 개수로 나온다. 0 이 아니면 그만큼 빠진 연결이 있을 수 있다.
- **실행 때 조립되는 SQL 은 테이블까지만 안다.** f-string 이나 `+` 로 이은 SQL 은 "확신 낮음·컬럼 미상" 으로 이어지고, 테이블 이름조차 찾지 못하면 `status` 에 문제로 나온다. 스키마 파일에 `CREATE TABLE` 이 없는 테이블도 같다.
- **한 레포는 한 앱에만 등록한다.** 이미 다른 앱에 속한 폴더를 등록하면 오류가 난다.
- **쓰기는 한 번에 한 프로세스만 한다.** 다른 프로세스가 쓰는 동안의 조회는 낡음 경고와 함께 답한다.
- **Node.js 는 엔드포인트(Express 라우트)를 읽지 않는다.** `module.exports = { f() {…} }` 처럼 객체 안에서 바로 정의한 함수는 심볼이 아니고, `*.min.js` 는 읽지 않는다.
- **Rust 는 엔드포인트(axum·actix)와 HTTP 호출(reqwest)을 읽지 않는다.** 타입과 다른 파일에 적은 `impl` 의 메서드는 그 타입으로 이어지지 않고, `iter`·`map` 같은 표준 메서드 호출도 수신자 미상으로 센다.
- 프로젝트 간 유사도(벡터), 파일 수정 시 자동 경고는 없다.

## 같은 프로젝트를 여러 곳에 받아 둔 경우

워크트리나 두 번째 클론은 각자 따로 인덱싱된다(브랜치가 다르면 코드가 다르므로).
기록은 원격 URL 로 식별한 프로젝트에 붙으므로, 한 체크아웃에서 남긴 기록이 다른 체크아웃에서도 보인다.

## Claude Code 플러그인

이 레포가 플러그인이다. `real-graph` 가 `PATH` 에 있어야 한다.

```bash
claude --plugin-dir /path/to/code-agent-graph
```

MCP 도구 `impact`, `outline`, `note`, `forget`, `search` 와, 언제 그것을 부를지 알려 주는 스킬이 들어 있다.

## Codex

`~/.codex/config.toml` 에 추가한다.

```toml
[mcp_servers.real-graph]
command = "real-graph"
args = ["serve"]
```

## 개발

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

설계는 `docs/superpowers/specs/2026-12-02-real-graph-design.md` 에 있다.
