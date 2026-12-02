# english-note 수용 확인 (2026-12-02)

실제 프로젝트 `../english-note`(fe @ 9e5bf14, be @ 1c2daa5)에 돌린 결과다. 대상 레포는 읽기만 했고
그래프는 임시 `REAL_GRAPH_HOME` 에 썼다. 바이너리는 `target/release/real-graph`.

## 숫자

| 항목 | 값 |
|------|----|
| 파일 | 367 |
| 엔드포인트 | 167 |
| 테이블 | 30 (schema.sql 의 `CREATE TABLE` 30개 전부) |
| API 호출 | 164 |
| 짝지은 호출 | 135 / 164 (82%) |
| 전체 인덱싱 | 약 0.4초 |
| `impact` 1회 | 약 0.03초 |

문제 137개: 짝 없는 엔드포인트 49, 짝 없는 호출 29, 파싱 실패 59, 미해석 호출 0, 미해석 import 0.
파싱 실패 59개 중 54개는 "SQL 문자열에서 알려진 테이블을 찾지 못함"(아래), 5개는 TS 부분 문법 오류다.

## 조회 세 가지

- `impact "GET /api/v2/auth/me"` — "따라 확인할 곳" 에 `fe/src/api/v2/auth.ts:167` 과 그 파일을 import 하는
  화면들이 나온다. 의존 쪽에는 `be/apis/routes/v2/auth.py` → `services/auth_service.py` → `user` 등 테이블.
- `impact user` — `be/services/user_profile_service.py:64`(`READS → user.update_at (get_profile)`)가 나온다. 전체 427건 중
  가까운 200건을 보여 주고 "… 외 227개" 로 끊는다.
- `impact fe/src/api/v2/vocabulary.ts` — 의존 쪽에 BE 엔드포인트 14개와 `vocabulary`,
  `vocabulary_meaning`, `vocabulary_review_log` 테이블이 나온다.

## 이번 확인에서 찾아 고친 것

처음 돌렸을 때는 테이블 20, 짝지은 호출 31/36 이었다. 전부 **조용한 누락**이라 이 작업에서 고치고
재현 테스트를 남겼다.

1. MySQL 버전 주석(`/*!50100 PARTITION BY … */`, `/*!50100 WITH PARSER ngram */`)이 든 `CREATE TABLE`
   10개를 파싱하지 못했다 → 파싱 전에 버전 주석을 지운다 (`mysql_versioned_comments_do_not_hide_tables`).
2. `await client.get<T>(…)` 형태의 호출 128개가 통째로 빠졌다. 문법이 `(await client.get)<T>(…)` 로 묶기
   때문이다 → 호출 대상에서 `await` 를 벗긴다 (`generic_client_calls_are_not_dropped`).
3. `axios.post(`${getApiUrl()}/api/v2/auth/refresh`)` 가 `{}/api/v2/…` 로 남았다 → baseURL 없는 호출은
   인자에서 호스트를 버린다 (`bare_axios_with_host_expression_keeps_only_the_path`).
4. `impact` 의 200줄 제한이 레포 순서로 잘려 테이블을 직접 읽는 BE 파일이 숨었다 → 가까운 것부터 남긴다
   (`truncation_keeps_the_nearest_hits`).

## 전체 검토 뒤 다시 돌린 결과

최종 검토에서 나온 조용한 누락들을 고친 뒤 다시 인덱싱했다. 짝지은 호출·테이블 수는 그대로이고,
전에는 보이지 않던 것이 `Problem` 으로 드러났다.

- **SQL 은 있는데 테이블을 잇지 못한 곳 54개.** 눈으로 확인한 원인은 둘이다.
  - `small_talk`, `community_post`, `community_comment` 는 코드가 쓰지만 `be/sql/schema.sql` 에
    `CREATE TABLE` 이 없다(`community_service.py` 18곳, `english_bot.py` 10곳 등).
  - `f"… FROM {DB_TABLES['conversation']}"` 는 키(`conversation`)와 실제 테이블 이름
    (`conversation_session`)이 달라 정적으로 풀 수 없다(`chat_manager.py` 15곳). 키와 이름이 같은
    `chat_history`, `prompt_template` 은 확신 낮음으로 이어진다.
- `'update_at'` 같은 식별자 문자열을 SQL 로 오인하던 것을 고쳤다(가짜 `WRITES` 연결이 사라짐).

## 눈으로 확인한 표본

짝 없는 호출 (29개는 6개 파일에 몰려 있다):

| 호출 | 판정 |
|------|------|
| `fe/src/api/smallTalk.ts:16` GET /api/v2/small-talk | 정말 없음 — BE 에 small-talk 라우터가 없다 |
| `fe/src/api/answer.ts:15` GET /api/v2/answers/{} | 정말 없음 — BE 는 `/api/v2/exam/answers/{}` |
| `fe/src/api/v2/promptTemplate.ts:25` GET /api/v2/chat/prompts/templates | 정말 없음 — BE 접두는 `/api/v2/prompts` |
| `fe/src/api/v2/notification.ts:62` GET /api/v2/notifications/settings | 정말 없음 — BE 는 `/subscriptions/{}/settings` 뿐 |
| `fe/src/api/profile.ts:100` DELETE /api/v2/profile/avatar | 정말 없음 — BE profile 라우터에 avatar 삭제 없음 |

짝 없는 엔드포인트:

| 엔드포인트 | 판정 |
|------------|------|
| `be/apis/routes/v2/admin.py:60` GET /api/v2/admin/users (admin 10개) | 정말 없음 — FE 에 admin 호출이 없다 |
| `be/main.py:144` GET /health | 정말 없음 — 인프라용 |
| `be/apis/routes/v2/prompt_template.py:69` GET /api/v2/prompts/{} | 정말 없음 — 위 FE 경로 불일치의 반대편 |
| `be/apis/routes/v2/ai_settings.py:18` GET /api/v2/ai-settings | 정말 없음 — FE 는 `/ai-settings/chat-settings`, `/models` 만 부른다 |
| `be/tests/test_review_regressions.py:39` GET /models/default | **추출기 잡음** — 테스트 안의 임시 앱 라우트 (5개) |

## 테이블 연결이 없는 `be/services/*.py` (30개 중 9개)

`__init__.py`, `link_analyzer_service.py`, `notification_scheduler.py`, `speech_service.py`,
`study_conversation_service.py`, `study_curriculum.py`, `vocabulary_ai_service.py`, `web_push_sender.py`,
`youtube_service.py` — 직접 확인하니 SQL 문자열도 DB 헬퍼 호출도 없다(추출 누락 아님).

## 남은 것 (다음 작업 후보, 여기서 고치지 않음)

- 테스트 파일의 라우트가 엔드포인트로 잡힌다(짝 없는 엔드포인트 5개). 테스트 폴더 제외 규칙 후보.
- 파싱 실패 5개(`fe/src/api/vocabulary.ts`, `Layout.tsx`, `ProfileEditForm.tsx`, `ProfileView.tsx`,
  `Usage.tsx`)는 tree-sitter 가 JSX 텍스트의 `&` 등에서 부분 오류를 낸 것이다. 나머지 부분은 추출되지만
  줄 번호가 1로만 나와 어디가 깨졌는지 알기 어렵다.
- 넓게 쓰이는 테이블은 결과가 수백 건이다(`user` 427건). 거리 제한 옵션 후보.
- `DB_TABLES` 같은 "키 → 테이블 이름" 상수 사전을 따라가면 위 15곳이 이어진다.
- schema.sql 에 없는 테이블은 english-note 쪽에서 DDL 을 채워야 이어진다.
