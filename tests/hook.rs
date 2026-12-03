mod common;

use real_graph::hook::{self, ReadRequest, READ_GATE_LINES};
use real_graph::ops;
use std::path::Path;

const FUNCTIONS: usize = 40;

/// 함수가 많은 큰 파일을 픽스처에 더하고 인덱싱한다. (홈, 앱 루트, 큰 파일 경로)
fn indexed_with_a_big_file(
    dir: &tempfile::TempDir,
) -> (std::path::PathBuf, std::path::PathBuf, String) {
    let (home, root) = (dir.path().join("home"), common::app_root(dir));
    let body: String = (0..FUNCTIONS)
        .map(|n| {
            [
                format!("def handler_{n}(request):"),
                format!("    value = request.get({n})"),
                "    if value is None:".to_string(),
                format!("        raise ValueError(\"missing value for handler {n}\")"),
                format!("    total = value * {n} + len(str(value))"),
                format!("    return {{\"handler\": {n}, \"total\": total}}\n\n"),
            ]
            .join("\n")
        })
        .collect();
    assert!(body.lines().count() >= READ_GATE_LINES);
    let big = root.join("be/services/big_service.py");
    std::fs::write(&big, body).unwrap();
    ops::add(&home, &root).unwrap();
    (home, root, big.to_string_lossy().to_string())
}

fn request(root: &Path, file: &str, session: &str) -> ReadRequest {
    ReadRequest {
        session_id: session.to_string(),
        cwd: root.to_string_lossy().to_string(),
        file_path: file.to_string(),
        offset: None,
        limit: None,
    }
}

#[test]
fn whole_read_of_a_big_indexed_file_gets_its_outline_once() {
    let dir = common::fixture();
    let (home, root, big) = indexed_with_a_big_file(&dir);
    let first = hook::pre_read(&home, &request(&root, &big, "s1")).expect("구조를 돌려줘야 한다");
    assert!(first.contains("def handler_7(request)"), "{first}");
    assert!(first.contains("offset"), "{first}");
    // 같은 세션에서 같은 파일을 다시 통째로 읽으면 막지 않는다.
    assert_eq!(hook::pre_read(&home, &request(&root, &big, "s1")), None);
    // 다른 세션은 다시 구조부터 받는다.
    assert!(hook::pre_read(&home, &request(&root, &big, "s2")).is_some());
}

#[test]
fn ranged_small_or_unindexed_reads_pass_through() {
    let dir = common::fixture();
    let (home, root, big) = indexed_with_a_big_file(&dir);
    let ranged = ReadRequest {
        offset: Some(40),
        limit: Some(30),
        ..request(&root, &big, "s1")
    };
    assert_eq!(hook::pre_read(&home, &ranged), None);
    // 범위를 줬어도 파일의 큰 부분이면 통째 읽기와 같다.
    let wide = ReadRequest {
        limit: Some(READ_GATE_LINES + 20),
        ..request(&root, &big, "s3")
    };
    assert!(hook::pre_read(&home, &wide).is_some());
    let small = root.join("be/services/auth_service.py");
    let small = request(&root, &small.to_string_lossy(), "s1");
    assert_eq!(hook::pre_read(&home, &small), None);
    let outside = dir.path().join("notes.txt");
    std::fs::write(&outside, "x\n".repeat(READ_GATE_LINES * 2)).unwrap();
    let outside = request(dir.path(), &outside.to_string_lossy(), "s1");
    assert_eq!(hook::pre_read(&home, &outside), None);
}

#[test]
fn session_start_speaks_only_inside_a_registered_app() {
    let dir = common::fixture();
    let (home, root, _) = indexed_with_a_big_file(&dir);
    let inside = hook::session_start(&home, &root).expect("안내가 있어야 한다");
    assert!(
        inside.contains("outline") && inside.contains("impact"),
        "{inside}"
    );
    assert_eq!(hook::session_start(&home, dir.path()), None);
}

#[test]
fn read_request_is_parsed_from_the_hook_payload() {
    let parsed = ReadRequest::parse(
        r#"{"session_id":"abc","cwd":"/w","tool_name":"Read","tool_input":{"file_path":"/w/a.py","limit":50}}"#,
    )
    .unwrap();
    assert_eq!(
        (parsed.session_id.as_str(), parsed.file_path.as_str()),
        ("abc", "/w/a.py")
    );
    assert_eq!((parsed.offset, parsed.limit), (None, Some(50)));
}

#[test]
fn respond_wraps_the_outline_in_a_deny_decision_and_stays_quiet_otherwise() {
    let dir = common::fixture();
    let (home, root, big) = indexed_with_a_big_file(&dir);
    let payload = serde_json::json!({
        "session_id": "s9",
        "cwd": root,
        "tool_name": "Read",
        "tool_input": { "file_path": big },
    })
    .to_string();
    let reply: serde_json::Value =
        serde_json::from_str(&hook::respond(&home, "pre-read", &payload)).unwrap();
    let output = &reply["hookSpecificOutput"];
    assert_eq!(output["hookEventName"], "PreToolUse");
    assert_eq!(output["permissionDecision"], "deny");
    let reason = output["permissionDecisionReason"].as_str().unwrap();
    assert!(reason.contains("def handler_7(request)"), "{reason}");
    assert!(
        reason.chars().count() <= hook::REPLY_MAX_CHARS,
        "{}",
        reason.len()
    );
    // 두 번째는 통과시키므로 아무것도 내지 않는다. 깨진 입력·모르는 이벤트도 조용히 넘긴다.
    assert_eq!(hook::respond(&home, "pre-read", &payload), "");
    assert_eq!(hook::respond(&home, "pre-read", "not json"), "");
    assert_eq!(hook::respond(&home, "nosuch", &payload), "");
    let started = hook::respond(&home, "session-start", &payload);
    assert!(started.contains("real-graph"), "{started}");
}

#[cfg(unix)]
#[test]
fn a_device_or_pipe_is_never_read() {
    let dir = common::fixture();
    let (home, root, _) = indexed_with_a_big_file(&dir);
    // 끝이 없는 장치 파일: 읽기 시작하면 돌아오지 않는다.
    assert_eq!(
        hook::pre_read(&home, &request(&root, "/dev/zero", "s1")),
        None
    );
}

fn prompt_payload(root: &Path, prompt: &str) -> String {
    serde_json::json!({ "session_id": "p1", "cwd": root, "prompt": prompt }).to_string()
}

#[test]
fn prompt_naming_a_big_indexed_file_gets_its_outline_up_front() {
    let dir = common::fixture();
    let (home, root, _) = indexed_with_a_big_file(&dir);
    let payload = prompt_payload(&root, "be/services/big_service.py의 구조를 파악해줘.");
    let reply = hook::respond(&home, "prompt", &payload);
    assert!(reply.contains("def handler_7(request)"), "{reply}");
    assert!(
        reply.chars().count() <= hook::PROMPT_REPLY_CHARS,
        "{}",
        reply.len()
    );
    // 작은 파일은 그냥 읽는 편이 싸다. 인덱싱되지 않은 경로나 경로 없는 요청에도 말하지 않는다.
    for quiet in [
        "be/services/auth_service.py 를 설명해줘",
        "no/such/file.py 를 고쳐줘",
        "안녕, 오늘 뭐 할까?",
    ] {
        assert_eq!(
            hook::respond(&home, "prompt", &prompt_payload(&root, quiet)),
            "",
            "{quiet}"
        );
    }
    assert_eq!(
        hook::respond(
            &home,
            "prompt",
            &prompt_payload(dir.path(), "be/services/big_service.py")
        ),
        ""
    );
}

#[test]
fn prompt_naming_a_symbol_of_the_file_gets_its_callers_instead() {
    let dir = common::fixture();
    let (home, root, _) = indexed_with_a_big_file(&dir);
    let payload = prompt_payload(
        &root,
        "be/services/auth_service.py 의 get_me 시그니처를 바꾸려 한다. 호출하는 곳을 모두 알려줘.",
    );
    let reply = hook::respond(&home, "prompt", &payload);
    assert!(reply.contains("AuthService.get_me"), "{reply}");
    assert!(reply.contains("me = self.auth.get_me(user_id)"), "{reply}");
}

#[test]
fn prompt_without_a_file_gets_the_notes_that_match_its_words() {
    let dir = common::fixture();
    let (home, root, _) = indexed_with_a_big_file(&dir);
    let target = ["be/services/auth_service.py".to_string()];
    ops::note(
        &home,
        &root,
        None,
        &target,
        "로그인 흐름: 화면이 토큰을 받아 AuthService 가 세션을 만든다. 토큰 만료는 여기서만 검사한다.",
        "summary",
    )
    .unwrap();
    let asked = prompt_payload(
        &root,
        "로그인할 때 토큰이 어떻게 검사되는지 흐름을 설명해줘",
    );
    let reply = hook::respond(&home, "prompt", &asked);
    assert!(reply.contains("토큰 만료는 여기서만 검사한다"), "{reply}");
    assert!(reply.contains("services/auth_service.py"), "{reply}");
    // 겹치는 낱말이 없거나 하나뿐이면 넣지 않는다.
    for quiet in ["결제 화면의 색을 바꿔줘", "흐름을 알려줘"] {
        assert_eq!(
            hook::respond(&home, "prompt", &prompt_payload(&root, quiet)),
            "",
            "{quiet}"
        );
    }
}

#[test]
fn injected_notes_carry_the_current_line_range_of_their_symbols() {
    let dir = common::fixture();
    let (home, root, _) = indexed_with_a_big_file(&dir);
    let target = ["be/services/auth_service.py::AuthService.get_me".to_string()];
    ops::note(
        &home,
        &root,
        None,
        &target,
        "세션 사용자 조회: 닉네임 컬럼을 읽어 돌려준다. 캐시는 쓰지 않는다.",
        "summary",
    )
    .unwrap();
    let asked = prompt_payload(&root, "세션 사용자의 닉네임을 어디서 조회하는지 알려줘");
    let reply = hook::respond(&home, "prompt", &asked);
    let range = regex_lite(&reply, "AuthService.get_me :");
    assert!(range, "{reply}");
}

/// `needle` 바로 뒤에 숫자가 오나.
fn regex_lite(text: &str, needle: &str) -> bool {
    text.match_indices(needle).any(|(at, _)| {
        text[at + needle.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit())
    })
}

#[test]
fn prompt_naming_a_symbol_without_a_file_gets_its_source_up_front() {
    let dir = common::fixture();
    let (home, root, _) = indexed_with_a_big_file(&dir);
    let asked = prompt_payload(
        &root,
        "AuthService 가 사용자 정보를 어떻게 가져오는지 설명해줘",
    );
    let reply = hook::respond(&home, "prompt", &asked);
    assert!(reply.contains("def get_me(self, user_id):"), "{reply}");
    assert!(
        reply.chars().count() <= hook::PROMPT_REPLY_CHARS,
        "{}",
        reply.len()
    );
}

#[test]
fn edit_requests_are_told_apart_from_questions() {
    for edit in [
        "map_sdk_err 에 두 번째 매개변수를 추가해줘",
        "이 함수의 이름을 바꿔줘",
        "에피소드 편집 화면에 메모 입력란을 넣고 저장되게 해줘",
        "Refactor the session store",
    ] {
        assert!(hook::is_edit_request(edit), "{edit}");
    }
    for question in [
        "이 함수를 호출하는 곳을 모두 알려줘. 코드는 고치지 마.",
        "시그니처를 바꾸려 한다. 영향받는 곳을 정리해줘. 수정하지 마.",
        "회의 녹음 흐름을 설명해줘",
        "How does the session store work? Do not modify anything.",
    ] {
        assert!(!hook::is_edit_request(question), "{question}");
    }
}

#[test]
fn an_edit_request_gets_a_smaller_injection_than_a_question() {
    let dir = common::fixture();
    let (home, root, _) = indexed_with_a_big_file(&dir);
    // 구조만으로도 수정 요청의 한도를 넘는 큰 파일.
    let huge: String = (0..150)
        .map(|n| {
            format!(
                "def huge_handler_number_{n}(request, response, context):\n    return {n}\n\n\n"
            )
        })
        .collect();
    std::fs::write(root.join("be/services/huge_service.py"), huge).unwrap();
    let edit = prompt_payload(
        &root,
        "be/services/huge_service.py 의 모든 핸들러에 로깅을 추가해줘",
    );
    let reply = hook::respond(&home, "prompt", &edit);
    assert!(!reply.is_empty());
    assert!(
        reply.chars().count() <= hook::PROMPT_EDIT_REPLY_CHARS,
        "{}",
        reply.chars().count()
    );
    // 잘린 글은 전부라고 말하지 않는다. 빠진 것을 찾으라고 한다.
    assert!(reply.contains("일부만"), "{reply}");
    assert!(!reply.contains("다시 찾지 않는다"), "{reply}");
    let question = prompt_payload(&root, "be/services/huge_service.py 의 구조를 설명해줘");
    let asked = hook::respond(&home, "prompt", &question);
    assert!(
        asked.chars().count() > reply.chars().count(),
        "{}",
        asked.chars().count()
    );
}

#[test]
fn a_schema_question_does_not_get_every_table_injected_up_front() {
    let dir = common::fixture();
    let (home, root, _) = indexed_with_a_big_file(&dir);
    // 테이블 전체 목록은 explore 를 부르면 준다. 미리 넣는 것은 이름을 말한 테이블뿐이다.
    let general = prompt_payload(&root, "DB 테이블 스키마가 어떻게 되어 있는지 정리해줘");
    assert_eq!(hook::respond(&home, "prompt", &general), "");
    let named = prompt_payload(&root, "user 테이블에 컬럼을 하나 더하려 한다. 무엇이 있나");
    let reply = hook::respond(&home, "prompt", &named);
    assert!(reply.contains("nickname"), "{reply}");
}
