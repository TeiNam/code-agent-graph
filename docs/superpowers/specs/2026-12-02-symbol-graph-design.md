# 심볼 단위 그래프 설계 (1단계: Python · TypeScript · React)

- 날짜: 2026-12-02
- 바탕: `2026-12-02-real-graph-design.md` (이 문서는 그 스펙의 비목표 "심볼 단위 호출 그래프" 를 푼다. 나머지는 그대로 따른다)
- 참조 구현: [colbymchenry/codegraph](https://github.com/colbymchenry/codegraph) (MIT, 확인한 커밋 `0ae1ecd`)

## 의도

지금 real-graph 는 레포 안을 파일 단위로만 안다. 그래서 두 가지가 안 된다.

1. **AI 가 파일을 열지 않고 구조를 파악하기** (1순위). "이 파일·폴더에 어떤 함수·클래스·컴포넌트가 있고, 시그니처가
   무엇이고, 무엇을 부르고 누가 부르는가" 를 그래프에서 바로 읽는다.
2. **"이 함수를 고치면 누가 부르나" 로 영향 범위 좁히기** (2순위). 지금은 `user` 테이블 하나에 427건이 나온다.
   파일이 아니라 함수 사슬로 이으면 실제로 닿는 곳만 남는다.

## 목표

- Python, TypeScript(`.ts`), React(`.tsx`) 의 심볼을 추출한다: 이름, 종류, 시그니처, 줄 범위, 설명 첫 줄, 내보내기 여부.
- 심볼 사이의 사용 관계를 **확실히 풀리는 것만 확정으로** 잇는다. 이름만 같은 후보는 "확신 낮음" 으로 표시한다.
- 기존 연결(테이블 읽기·쓰기, API 호출, 엔드포인트 핸들러)을 파일이 아니라 그것을 담은 심볼에 붙인다.
- `outline` 으로 파일·폴더의 구조를 보여 주고, `impact`·`note`·`search` 가 심볼을 대상으로 받는다.

## 비목표

- Rust, JavaScript/Node.js 추출기 — 2·3단계로 따로 설계한다. 이 단계의 모델은 언어를 가정하지 않는다.
- 변수 타입 추론으로 수신자를 푸는 것(codegraph 의 name-matcher 수준). 아래 "수신자 규칙" 까지만 한다.
- 매개변수·지역 변수·필드 노드, 타입 관계(`type_of`, `returns`) 간선.
- 심볼 본문을 그래프에 저장하는 것. 본문은 파일에서 읽는다(줄 범위를 준다).

## 반목표

- **좁히다가 놓치는 것.** 심볼 단위로 이은 결과가 파일 단위 결과보다 좁아질 때, 빠진 곳이 "안 쓴다" 가 아니라
  "모른다" 인 경우가 섞이면 실패다. 어떤 파일이 대상 심볼의 파일을 import 하는데 무엇을 쓰는지 풀지 못했으면,
  그 파일은 "파일 단위(심볼 미상)" 로 결과에 남아야 한다.
- 이름이 같다는 이유만으로 이은 연결이 확정처럼 보이는 것.

## 방식

세 가지를 놓고 B 를 골랐다(사용자 결정).

| 방식 | 내용 | 버린/고른 이유 |
|---|---|---|
| A | 심볼과 시그니처만, 사용 관계 없음 | 1순위 목적은 되지만 영향 범위를 못 좁힌다 |
| **B** | A + 확실히 풀리는 사용만 연결, 나머지는 확신 낮음 | 두 목적에 답하고, 틀린 연결이 확정처럼 안 보인다 |
| C | codegraph 의 해석기(약 5만 줄)까지 이식 | 가장 정확하지만 작업량이 몇 배. B 를 써 보고 필요한 언어만 더한다 |

codegraph 에서 가져오는 것은 **추출 규칙**이다: 무엇을 심볼로 보는지, 시그니처와 docstring 을 어떻게 자르는지,
React 컴포넌트를 어떻게 알아보는지(`codegraph-kernel/src/python.rs`, `tsjs/`, `src/resolution/frameworks/react.ts`).
코드를 그대로 옮긴 부분에는 출처 주석을 달고 `NOTICE` 에 MIT 고지를 둔다. 해석기는 옮기지 않는다.

## 그래프 모델

### 노드

`:Extracted:Symbol` 을 더한다. 공통 속성(`uid, akey, repo, app, kind, name, file, line`)에 더해:

| 속성 | 뜻 |
|---|---|
| `name` | 파일 안에서의 이름. 중첩은 점으로 잇는다: `AuthService.get_me` |
| `symbol_kind` | `function`, `method`, `class`, `interface`, `type_alias`, `enum`, `constant`, `component`, `hook` |
| `signature` | 선언 첫 부분(본문 직전까지)을 한 줄로 줄인 것. 최대 200자 |
| `line`, `end_line` | 줄 범위 |
| `doc` | docstring·JSDoc 의 첫 문장. 없으면 빈 문자열 |
| `exported` | Python 은 밑줄로 시작하지 않는 모듈 수준 이름, TS 는 `export` |

- `uid = {레포경로}|Symbol|{파일}::{name}`, 안정 키 `akey = {프로젝트}|Symbol|{파일}::{name}`.
- 대상 표기는 `파일::이름` (`be/services/auth_service.py::AuthService.get_me`).
- `constant` 는 모듈 수준의 대문자 이름 또는 `export const` 값만. 지역 변수는 심볼이 아니다.
- `component` 는 `.tsx` 의 PascalCase 함수(선언 또는 화살표 `const`), `hook` 은 이름이 `use` + 대문자로 시작하는 함수.

### 관계

| 관계 | 방향 | 뜻 |
|---|---|---|
| `DEFINES` | File → Symbol | 구조 관계(`HAS_COLUMN` 과 같은 부류). 영향 탐색에서 따라가지 않는다 |
| `USES` | Symbol → Symbol, File → Symbol | 호출·참조·JSX 사용·인스턴스 생성. 속성 `confidence`, `line` |
| `EXTENDS` | Symbol → Symbol | 클래스 상속·인터페이스 확장·구현 |
| `OVERRIDES` | Symbol → Symbol | 자식 클래스의 메서드 → 같은 이름의 부모 메서드(부모를 풀 수 있을 때) |
| `READS`/`WRITES` | Symbol → Table/Column | 기존 관계. 사용처가 심볼 안이면 심볼에서 나간다 |
| `MAKES` | Symbol → ApiCall | 위와 같음 |
| `HANDLED_BY` | Endpoint → Symbol | 핸들러 함수 |
| `IMPORTS` | File → File | 기존 관계. 속성 `opaque` 를 더한다(아래 "모르는 importer") |

**한 사실은 한 곳에서만 나간다.** 사용처가 심볼 안이면 심볼에서, 어떤 심볼에도 들어 있지 않으면(모듈 수준 코드)
지금처럼 File 에서 나간다. 엔드포인트도 핸들러 심볼을 찾으면 `HANDLED_BY` 만, 못 찾으면 기존 `HANDLED_IN`
(Endpoint → File)만 만든다. 그래서 탐색은 관계 종류를 노드별로 가리지 않아도 된다: 심볼에 닿으면 심볼의 관계만,
파일에 닿으면 파일의 관계(`IMPORTS` 포함)만 있다.

Symbol 노드에는 속성 두 개를 더 둔다.

- `parent`: 메서드면 그 클래스의 `name`. 클래스와 메서드를 잇는 관계는 따로 두지 않는다.
- `unresolved_calls`: 이 심볼 안에서 수신자를 몰라 풀지 못한 메서드 호출의 이름 목록(중복 제거). 아래 규칙 7.

## 사용 관계를 푸는 규칙

심볼 본문 안의 이름 참조마다 아래 순서로 푼다. **호출뿐 아니라 모든 참조**가 대상이다(값으로 넘기는 콜백, 타입 표기,
JSX `<Foo />` 포함).

**확정(`high`)**

1. 같은 파일의 모듈 수준 심볼 이름.
2. import 로 묶인 이름: `from a import f`, `import { f } from './a'`, 기본 내보내기, 배럴 재내보내기를 따라간 끝.
3. 모듈·네임스페이스를 거친 이름: `import a` 뒤 `a.f`, `import * as api` 뒤 `api.f`.
4. 자기 클래스의 메서드: `self.m()`, `this.m()`. 자기 클래스에 없으면 풀 수 있는 부모 클래스에서 찾는다.
5. 클래스 이름을 거친 것: `Cls.m()`, `Cls()`(→ 클래스), `new Cls()`.
6. **수신자 규칙**: 수신자 이름의 타입을 같은 파일에서 알 수 있을 때만 그 클래스의 메서드로 잇는다.
   - 생성자 대입: `svc = AuthService()`, `self.svc = AuthService()`, `const svc = new AuthService()`
   - 타입 표기: 매개변수·속성의 `svc: AuthService`

부모 클래스 찾기(규칙 4·6): 클래스에 메서드가 없으면 `EXTENDS` 로 풀린 부모를 차례로 본다.
`from a import *` 와 `export * from './a'` 로 들어온 이름도 규칙 2 로 푼다(`a` 가 내보내는 이름에서 찾는다).

**이름만 일치(`low`)**

7. 수신자를 모르는 메서드 호출 `x.m()` 은 간선으로 잇지 않고, 호출한 심볼의 `unresolved_calls` 에 이름 `m` 을
   적어 둔다. 조회할 때 쓴다(아래). 팩토리나 의존성 주입으로 받은 객체처럼 import 로는 닿지 않는 호출을
   놓치지 않기 위해 **앱 전체**에서 이름으로 찾는다.

**세기만 하는 것**

8. `status` 는 `unresolved_calls` 의 총 개수를 보여 준다. 내장·외부 라이브러리 호출이 대부분이라 하나하나를
   `Problem` 으로 남기지 않는다.

## 영향 범위 탐색

탐색 방식(단계별, 양방향, 확신 전파)은 지금과 같다. 달라지는 것은 출발 집합과 두 가지 보충이다.

**출발 집합**

| 대상 | 출발 |
|---|---|
| 함수·메서드 등 심볼 | 그 심볼 |
| 클래스 | 클래스와 그 메서드 전부(테이블 대상이 컬럼을 포함하는 것과 같다) |
| 파일 | 파일 자신과 그 파일이 정의한 모든 심볼 |
| 테이블·컬럼·엔드포인트·레포·앱 | 지금과 같다 |

**보충 1 — 이름만 일치하는 호출.** 탐색 중 메서드 `C.m` 에 닿으면(출발 포함), 앱 전체에서 `unresolved_calls` 에
`m` 이 든 심볼을 "이름만 일치, 확신 낮음" 으로 결과에 넣고 거기서 계속 간다. `get`, `save` 처럼 흔한 이름은
결과가 길어지지만, 가까운 것부터 보여 주므로 확정된 사용처가 먼저 나온다.

**보충 2 — 모르는 importer(반목표 대응).** 파일 `G` 가 다른 파일을 **통째로** 가져오고
(`import a`, `import * as ns`, 동적 import), 그 묶인 이름을 `ns.이름` 으로 푼 것 말고 다르게도 쓰면
(값으로 넘김, 다른 이름에 대입, `getattr`, `ns[식]`) 그 `IMPORTS` 간선에 `opaque: true` 를 적는다. 동적 import 는
항상 `opaque` 다. 탐색 중 심볼 `S`(파일 `F`)에 닿으면, `F` 와 `F` 를 통째로 재내보내는 파일들(`export * from`,
`from F import *` 을 따라간 닫힘)로 들어오는 `opaque` 간선의 출발 파일 `G` 를 "파일 단위(심볼 미상), 확신 낮음" 으로
결과에 넣는다. `G` 는 File 노드이므로 거기서부터는 `IMPORTS` 를 따라 파일 사슬로 간다.

- 재내보내기만 하는 배럴 파일은 `opaque` 가 아니다(이름은 규칙 2 가 배럴을 지나 푼다).
- 이름을 지정해 가져온 경우(`import { A }`)도 `opaque` 가 아니다. `A` 만 묶인다.
- `ns.f()` 만 쓰는 파일은 전부 풀리므로 `opaque` 가 아니다.

결과 줄은 `파일::심볼:줄` 로 나온다. 200줄 제한과 "가까운 것부터" 는 그대로다. 범위 구역에 "이름만 일치로 넣은 곳 N,
심볼 미상 파일 N" 을 적는다.

## 명령과 MCP 도구

| 명령 | 변화 |
|---|---|
| `outline <파일\|폴더\|repo:이름>` | **새로 추가.** 파일이면 심볼 트리(시그니처·줄·설명·읽고 쓰는 테이블·직접 호출하는 곳·부르는 곳 수). 폴더면 파일별 최상위 심볼 이름만. 200줄에서 자르고 "… 외 N개" |
| `impact <대상>` | `파일::심볼` 을 대상으로 받는다 |
| `note … --on <대상>` | `파일::심볼` 에 붙일 수 있다. 심볼에 붙인 기록은 그 파일을 볼 때도 나온다 |
| `search <말>` | 심볼 이름도 찾는다. 결과의 target 은 `파일::심볼` |
| `status` | 심볼 수, 수신자를 몰라 풀지 못한 호출 수, `opaque` import 수 |

MCP 도구는 `outline` 하나를 더해 다섯 개가 된다. 스킬 문서(`skills/real-graph/SKILL.md`)에 "파일을 열기 전에
`outline` 을 먼저" 를 적는다.

`outline` 파일 출력 예:

```
be/services/auth_service.py
  class AuthService                                   :4-40
    def __init__(self)                                :5
    def get_me(self, user_id)                         :8-16   현재 사용자 프로필을 돌려준다
        reads  user(user_id, nickname)
        uses   utils/db.py::Db.execute_raw_query
        수신자 미상 호출  cache.get, logger.info
        used by 1곳: apis/routes/v2/auth.py::get_me
```

## 신선도·크기

- 재인덱싱 방식은 그대로다(지문이 바뀌면 앱 전체 재추출, 한 트랜잭션 교체).
- english-note 규모(파일 367)에서 심볼은 수천, 간선은 수만 개로 본다. 전체 인덱싱 2초, `impact`·`outline` 0.2초를
  넘으면 설계를 다시 본다(지금은 0.35초 / 0.03초).

## 검증

- 픽스처 앱에 클래스·메서드·상속·컴포넌트·훅·배럴을 더하고, 규칙 1~8, 출발 집합, 보충 1·2 를 각각 테스트로 고정한다.
- english-note 수용 확인을 다시 한다. 적을 것: 심볼 수, `USES` 수, 수신자 미상 호출 수, `opaque` import 수,
  `impact user` 건수의 변화(427건 기준), 그리고 **표본 대조** — 메서드 5개를 골라 `grep` 으로 찾은 실제 호출처와
  `impact` 결과를 비교해 빠진 호출처가 없는지 본다(빠졌으면 반목표 위반이므로 고친다).

## 만드는 사람에게 맡기는 것

- 추출 모듈의 파일 분할, 시그니처를 줄이는 세부 규칙, `outline` 출력의 정렬·들여쓰기.
- 수신자 규칙의 세부(예: `Optional[AuthService]` 같은 표기에서 클래스 이름을 꺼내는 정도).
- 기존 `TableUse.function`·`ApiCallFact.function`·`EndpointFact.handler` 를 심볼에 맞추는 방법.
