# english-note 수용 확인 — 심볼 단위 그래프 (2026-12-02)

실제 프로젝트 `../english-note`(fe @ 9e5bf14, be @ 1c2daa5, 둘 다 작업 트리 깨끗함)에 돌린 결과다.
대상 레포는 읽기만 했고 그래프는 임시 `REAL_GRAPH_HOME` 에 썼다. 바이너리는 `target/release/real-graph`.
파일 단위 결과는 `2026-12-english-note.md` 에 있다.

## 숫자

| 항목 | 값 | 전(파일 단위) |
|------|----|----|
| 파일 | 367 | 367 |
| 심볼 | 2,357 | 없음 |
| 엔드포인트 / 테이블 / 짝지은 호출 | 167 / 30 / 135 of 164 | 같음 |
| 문제 | 137 | 137 |
| `USES` | 3,807 | 없음 |
| `EXTENDS` / `OVERRIDES` | 30 / 0 | 없음 |
| 핸들러 심볼을 찾은 엔드포인트(`HANDLED_BY`) | 162 / 167 (나머지 5개는 `HANDLED_IN`) | 전부 `HANDLED_IN` |
| 심볼에서 나가는 `READS`·`WRITES`·`MAKES` | 1,007 (파일에서 나가는 것 0) | 전부 파일에서 |
| 수신자 미상 호출(이름 수) | 2,829 | 없음 |
| 통째 import(심볼 미상) | 25 | 없음 |

심볼 종류: method 810, function 641, class 321, interface 268, component 139, constant 137, type_alias 30, hook 11.

## 시간

| 명령 | 시간 | 한도 |
|---|---|---|
| 전체 재인덱싱 (`index`) | 약 1.0초 (전: 0.35초) | 2초 |
| `outline` 파일·폴더 | 약 0.05초 | 0.2초 |
| `impact user` | 약 0.10초 (탐색만 0.06초) | 0.2초 |
| `impact <메서드>` | 약 0.04초 | 0.2초 |

## 조회

- `outline be/services/auth_service.py` — 77줄. 클래스·메서드마다 시그니처, 줄 범위, docstring 첫 줄,
  `reads`/`writes` 테이블(컬럼), `uses`, `used by` 가 나온다. 예: `register_user` 는
  `reads user(email, username)`, `writes email_verification_token, user, user_chat_setting, user_profile, user_security`,
  `used by 1곳: apis/routes/v2/auth.py::register`.
- `outline be/services`, `outline fe/src/api/v2` — 파일마다 최상위 심볼 이름 한 줄.
- `impact be/services/auth_service.py::AuthService.login` — 15건, 파일 6개(확정 9, 이름만 일치 6).
  파일 대상이었다면 `auth_service.py` 를 import 하는 모든 파일이 따라왔다.
- `impact fe/src/api/v2/vocabulary.ts` — 의존하는 쪽 12건(파일 8개), 의존 쪽 177건.
- `impact user` — **813건, 파일 119개**(전: 427건). 건수는 늘었다. 한 건이 파일이 아니라 심볼이기 때문이다
  (확정 795, 확신 낮음 6, 이름만 일치 11, 심볼 미상 파일 1). 전의 427건이 몇 개 파일이었는지는 재지 않았으므로
  "파일 수가 줄었다" 고 말할 근거는 없다. 테이블처럼 모두가 쓰는 대상은 심볼 단위로도 넓다.
  좁아지는 것은 함수·메서드를 대상으로 줄 때다.

## 표본 대조

`grep -rnE "\b이름\("` 로 찾은 호출 위치(정의 줄 제외)와 `impact <심볼>` 의 "따라 확인할 곳" 을 파일 단위로 맞춰 봤다.

| 심볼 | grep 파일(호출 수) | 확정 | 이름만 일치 | 빠짐 |
|---|---|---|---|---|
| `be/services/ai_usage_service.py::record_ai_usage` | 1 (1) | 1 | 0 | 0 |
| `…/vocabulary_service.py::VocabularyService.get_today_review_words` | 2 (2) | 2 | 0 | 0 |
| `…/user_profile_service.py::UserProfileService.get_profile` | 3 (4) | 3 | 0 | 0 |
| `be/utils/mysql_connector.py::MySQLConnector.begin_transaction` | 13 (33) | 12 | 0 | 0 * |
| `fe/src/api/v2/auth.ts::resendVerification` | 2 (2) | 2 | 0 | 0 |
| `fe/src/api/v2/chat.ts::updateConversationTitle` | 2 (2) | 2 | 0 | 0 |

\* 13번째 파일 `be/tests/test_review_regressions.py` 의 3곳은 `assert "begin_transaction()" in body` 처럼
문자열 안에 있는 글자다. 호출이 아니므로 빠진 것이 아니다.

빠진 호출처는 없었다. 덧붙여 `record_ai_usage` 는 그래프가 grep 보다 많이 찾았다(7곳):
`await asyncio.to_thread(record_ai_usage, …)` 처럼 괄호 없이 값으로 넘기는 곳과 함수 안 `from … import` 를 따라간 것이다.

## 이번 확인에서 찾아 고친 것

- `outline` 에서 시그니처가 칸보다 길면 줄 범위가 붙어 나왔다(`-> Dict:29-144`) → 사이에 항상 공백 둘
  (`long_signatures_keep_a_gap_before_the_range`).

## 눈으로 본 한계

- `patch("services.ai_usage_service.record_ai_usage")` 처럼 **문자열로 가리키는 mock 대상**은 잇지 않는다(테스트 파일 3곳).
- 수신자 미상 호출 2,829개의 대부분은 `logger.info`, `datetime.now`, `secrets.token_urlsafe` 같은 표준·외부 호출이다.
  `info`, `error`, `now`, `get` 처럼 흔한 이름의 메서드를 대상으로 하면 이름만 일치가 길게 붙는다.
- `OVERRIDES` 0: 이 코드베이스는 부모 메서드를 다시 정의하는 상속을 쓰지 않는다(상속 30건은 Pydantic 모델·예외 클래스).
- 엔드포인트 5개는 핸들러가 모듈 수준 함수가 아니라(중첩·조건부 정의) 파일 단위(`HANDLED_IN`)로 남았다.

## 다음 단계로 넘길 것

- 2단계 Rust 추출기, 3단계 JS/Node.js 추출기. 모델과 해석기(`extract/resolve.rs`)는 언어를 가정하지 않으므로
  추출기만 더하면 된다. 그때 `python_symbols.rs` 의 공용 도우미(`shorten`, `receiver_map` 등)를 공용 모듈로 옮긴다.
- 표준 라이브러리·로거 호출을 수신자 미상 목록에서 빼는 것(잡음 줄이기).
- 수신자 타입을 파일 전체가 아니라 함수 범위로 모으는 것.
