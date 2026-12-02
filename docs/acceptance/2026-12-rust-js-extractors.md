# Rust · JavaScript 추출기 수용 확인

- 날짜: 2026-12-03
- 설계: `docs/superpowers/specs/2026-12-03-rust-js-extractors-design.md`
- 대상 레포는 읽기만 했다. 그래프는 임시 `REAL_GRAPH_HOME` 에 만들었다.

## Rust — 이 레포 자신(real-graph)

| 항목 | 값 |
|---|---|
| 파일(픽스처 포함) | 58 |
| 심볼 | 745 |
| 수신자 미상 호출(이름 수) | 2,450 |
| 등록 + 인덱싱 | 1.04초 |

표본 8개를 `grep` 과 파일 단위로 대조했다: `tree.rs::load`, `python_symbols.rs::shorten`, `resolve.rs::resolve`,
`store.rs::Store.run`, `graph.rs::origin`, `registry.rs::app_for`, `impact.rs::impact`, `sql.rs::analyze_sql`.

- 빠진 호출처 없음. `grep` 에만 나온 4곳은 이름만 같은 다른 것이었다
  (`Supplements::load`, `unlinked.resolve(…)` 메서드, Python 문자열 안의 `db.run(`).
- `tests/store.rs` 의 `store.run(…)` 은 `Store::open_write(…).unwrap()` 으로 만든 값이라 타입을 몰라
  "이름만 일치" 로 나왔다(빠지지는 않았다).

## JavaScript — my_harness_for_claude_code (Node.js, CommonJS)

| 항목 | 값 |
|---|---|
| 파일 | 141 |
| 심볼 | 993 |
| 수신자 미상 호출(이름 수) | 3,397 |
| 풀지 못한 import | 0 |
| 문법 오류 파일 | 0 |
| 등록 + 인덱싱 | 1.37초 |

표본 6개를 대조했다: `utils.js::getClaudeDir`, `getSessionsDir`, `isMacOS`,
`session-manager.js::getAllSessions`, `parseSessionMetadata`, `getSessionStats`. 빠진 호출처 없음.

## 눈으로 본 한계

- 표본은 함수 위주다. Rust 의 trait 객체·제네릭을 거친 호출, JS 의 클래스 인스턴스를 넘겨받아 부르는 호출은
  "이름만 일치" 로만 나온다.
- Rust 의 수신자 미상 호출 대부분은 `iter`·`map`·`collect`·`to_string` 같은 표준 메서드다. 그런 이름의 메서드를
  대상으로 하면 이름만 일치가 길게 붙는다.
- 대조는 파일 단위다. 한 파일 안의 여러 호출 중 일부가 다른 심볼에 붙었는지는 보지 않았다.
