mod common;

#[test]
fn cli_add_and_impact() {
    let dir = common::fixture();
    let home = dir.path().join("home");
    let add = common::run_cli(&home, &common::app_root(&dir), &["add", "."]);
    assert!(add.status.success(), "{add:?}");
    let out = common::run_cli(
        &home,
        &common::app_root(&dir).join("fe"),
        &["impact", "user.nickname"],
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("src/pages/ProfilePage.tsx"));
}

#[test]
fn cli_errors_go_to_stderr_with_exit_code_1() {
    let dir = common::fixture();
    let out = common::run_cli(&dir.path().join("home"), dir.path(), &["impact", "user"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("오류: "));
}

#[test]
fn cli_note_takes_several_targets() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    common::run_cli(&home, &root, &["add", "."]);
    let note = common::run_cli(
        &home,
        &root,
        &[
            "note",
            "응답 필드를 바꾸면 FE 타입도",
            "--on",
            "GET /api/v2/auth/me",
            "--on",
            "user",
            "--kind",
            "rule",
        ],
    );
    assert!(note.status.success(), "{note:?}");
    let out = common::run_cli(&home, &root, &["impact", "user.email"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("응답 필드를 바꾸면 FE 타입도"));
}

#[test]
fn mcp_server_lists_its_tools_and_answers_impact() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    common::run_cli(&home, &root, &["add", "."]);
    let replies = common::mcp_session(
        &home,
        &root,
        &[
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"impact","arguments":{"target":"user.nickname"}}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"impact","arguments":{"target":"nosuch"}}}"#,
        ],
    );
    let names: Vec<&str> = replies[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    // 도구가 지연 로드돼도 에이전트가 언제 부를지 알도록 서버 지시문을 싣는다.
    let instructions = replies[0]["result"]["instructions"].as_str().unwrap_or("");
    assert!(
        instructions.contains("outline") && instructions.contains("impact"),
        "{instructions}"
    );
    assert_eq!(names.len(), 7);
    for n in ["impact", "note", "forget", "search", "outline", "source"] {
        assert!(names.contains(&n));
    }
    assert!(replies[2]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("src/pages/ProfilePage.tsx"));
    assert_eq!(replies[3]["result"]["isError"], true);
    assert!(replies[3]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("찾지 못했습니다"));
}

#[test]
fn cli_and_mcp_expose_outline() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    common::run_cli(&home, &root, &["add", "."]);
    let out = common::run_cli(&home, &root, &["outline", "be/services/auth_service.py"]);
    let shown = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        out.status.success() && shown.contains("class AuthService"),
        "{out:?}"
    );
    let replies = common::mcp_session(
        &home,
        &root,
        &[
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"outline","arguments":{"target":"be/services/auth_service.py"}}}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"impact","arguments":{"target":"be/services/auth_service.py::AuthService.get_me"}}}"#,
        ],
    );
    assert_eq!(
        replies[1]["result"]["content"][0]["text"].as_str().unwrap(),
        shown
    );
    assert!(replies[2]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("ReportService.build"));
    let status = common::run_cli(&home, &root, &["status"]);
    assert!(String::from_utf8_lossy(&status.stdout).contains("심볼 "));
}
