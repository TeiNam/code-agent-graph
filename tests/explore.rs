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

#[test]
fn explore_of_a_folder_spreads_its_budget_over_the_files_in_it() {
    let dir = common::fixture();
    let (home, root) = indexed(&dir);
    // 좁은 한도에서도 한 파일이 다 차지하지 않고 폴더의 여러 파일이 나온다.
    let shown = ops::explore_named(&home, &root, "be/services 폴더에 무엇이 있나", 3_000)
        .unwrap()
        .expect("폴더를 말하면 돌려줘야 한다");
    let files = ["auth_service.py", "report_service.py", "word_service.py"];
    let seen = files.iter().filter(|file| shown.contains(*file)).count();
    assert!(seen >= 2, "{shown}");
    assert!(!shown.contains("routes/v2"), "{shown}");
}

#[test]
fn explore_lists_tables_and_columns_when_the_question_is_about_the_schema() {
    let dir = common::fixture();
    let (home, root) = indexed(&dir);
    let shown = ops::explore(&home, &root, None, "DB 테이블 스키마가 어떻게 되어 있나").unwrap();
    assert!(shown.contains("테이블 "), "{shown}");
    assert!(shown.contains("nickname"), "{shown}");
}

#[test]
fn a_long_function_shows_the_part_the_question_is_about_not_just_its_head() {
    let dir = common::fixture();
    let root = common::app_root(&dir);
    let filler: String = (0..300).map(|n| format!("    step_{n} = {n}\n")).collect();
    let body = format!(
        "def long_pipeline(request):\n{filler}    marker = special_marker_call(request)\n    return marker\n"
    );
    std::fs::write(root.join("be/services/pipeline_service.py"), body).unwrap();
    let home = dir.path().join("home");
    ops::add(&home, &root).unwrap();
    let shown = ops::explore(&home, &root, None, "long_pipeline special_marker_call").unwrap();
    assert!(shown.contains("def long_pipeline(request):"), "{shown}");
    assert!(shown.contains("special_marker_call(request)"), "{shown}");
    assert!(!shown.contains("step_150 = 150"), "{shown}");
}

#[test]
fn explore_follows_calls_two_steps_down() {
    let dir = common::fixture();
    let root = common::app_root(&dir);
    std::fs::write(
        root.join("be/services/chain_service.py"),
        "def entry_point():\n    return middle_step()\n\n\ndef middle_step():\n    return deep_leaf()\n\n\n\
         def deep_leaf():\n    return \"leaf-marker-value\"\n",
    )
    .unwrap();
    let home = dir.path().join("home");
    ops::add(&home, &root).unwrap();
    let shown = ops::explore(&home, &root, None, "entry_point").unwrap();
    assert!(shown.contains("leaf-marker-value"), "{shown}");
}
