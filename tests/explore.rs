mod common;

use real_graph::explore::EXPLORE_MAX_CHARS;
use real_graph::ops;

fn indexed(dir: &tempfile::TempDir) -> (std::path::PathBuf, std::path::PathBuf) {
    let (home, root) = (dir.path().join("home"), common::app_root(dir));
    ops::add(&home, &root).unwrap();
    (home, root)
}

#[test]
fn explore_returns_the_numbered_source_of_the_named_symbols_and_who_uses_them() {
    let dir = common::fixture();
    let (home, root) = indexed(&dir);
    let shown = ops::explore(&home, &root, None, "AuthService get_me 는 어떻게 동작하나").unwrap();
    // 줄 번호가 붙은 본문.
    assert!(shown.contains("8   "), "{shown}");
    assert!(shown.contains("def get_me(self, user_id):"), "{shown}");
    assert!(shown.contains("services/auth_service.py"), "{shown}");
    // 누가 쓰는지.
    assert!(shown.contains("used by"), "{shown}");
    assert!(shown.contains("ReportService"), "{shown}");
    assert!(
        shown.chars().count() <= EXPLORE_MAX_CHARS,
        "{}",
        shown.len()
    );
}

#[test]
fn explore_follows_one_step_from_the_named_symbol_to_what_it_calls() {
    let dir = common::fixture();
    let (home, root) = indexed(&dir);
    // 라우트 핸들러만 말해도 그것이 부르는 서비스 메서드의 본문이 함께 온다.
    let shown = ops::explore(&home, &root, None, "routes/v2/auth.py get_me").unwrap();
    assert!(shown.contains("async def get_me():"), "{shown}");
    assert!(shown.contains("def get_me(self, user_id):"), "{shown}");
}

#[test]
fn explore_says_so_when_nothing_matches() {
    let dir = common::fixture();
    let (home, root) = indexed(&dir);
    let shown = ops::explore(&home, &root, None, "zzqqxx").unwrap();
    assert!(shown.contains("일치하는 심볼이 없습니다"), "{shown}");
}

#[test]
fn explore_of_an_endpoint_brings_its_handler_and_the_frontend_code_that_calls_it() {
    let dir = common::fixture();
    let (home, root) = indexed(&dir);
    let shown = ops::explore(
        &home,
        &root,
        None,
        "GET /api/v2/auth/me 는 어디서 호출되고 어디로 이어지나",
    )
    .unwrap();
    assert!(shown.contains("async def get_me():"), "{shown}");
    assert!(shown.contains("client.get('/auth/me')"), "{shown}");
}
