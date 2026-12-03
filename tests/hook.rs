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
