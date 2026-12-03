mod common;

use real_graph::ops;
use real_graph::store::{Store, LOCK_TIMEOUT};

#[test]
fn add_then_impact_end_to_end() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    let out = ops::add(&home, &root).unwrap();
    assert!(out.contains("짝지은 호출 5/6"), "{out}");
    let out = ops::impact(&home, &root.join("be"), None, "user.nickname").unwrap();
    assert!(out.contains("src/pages/ProfilePage.tsx"), "{out}");
}

#[test]
fn unregistered_folder_gets_guidance() {
    let dir = common::fixture();
    let home = dir.path().join("home");
    let before = ops::impact(&home, dir.path(), None, "user")
        .unwrap_err()
        .to_string();
    assert!(before.contains("real-graph add"));
    ops::add(&home, &common::app_root(&dir)).unwrap();
    let after = ops::impact(&home, dir.path(), None, "user")
        .unwrap_err()
        .to_string();
    assert!(after.contains("real-graph add"));
}

#[test]
fn impact_reindexes_after_an_edit() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    ops::add(&home, &root).unwrap();
    let svc = root.join("be/services/auth_service.py");
    std::fs::write(
        &svc,
        std::fs::read_to_string(&svc)
            .unwrap()
            .replace("user_id, nickname", "user_id, email"),
    )
    .unwrap();
    let out = ops::impact(&home, &root, None, "user.nickname").unwrap();
    assert!(!out.contains("ProfilePage.tsx"), "{out}");
    assert!(!out.contains("낡음"), "{out}");
}

#[test]
fn impact_answers_with_a_stale_warning_while_another_writer_holds_the_lock() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    ops::add(&home, &root).unwrap();
    let svc = root.join("be/services/auth_service.py");
    std::fs::write(&svc, std::fs::read_to_string(&svc).unwrap() + "\n# 변경\n").unwrap();
    let _held = Store::open_write(&home, LOCK_TIMEOUT).unwrap();
    let out = ops::impact(&home, &root, None, "user.nickname").unwrap();
    assert!(out.contains("낡음: be"), "{out}");
    assert!(out.contains("ProfilePage.tsx"), "{out}");
}

#[test]
fn note_forget_search_through_ops() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    ops::add(&home, &root).unwrap();
    let out = ops::note(
        &home,
        &root,
        None,
        &["GET /api/v2/auth/me".into()],
        "BE → FE 순서로 배포",
        "rule",
    )
    .unwrap();
    let id = out
        .split("id: ")
        .nth(1)
        .unwrap()
        .trim_end_matches(')')
        .to_string();
    assert!(ops::impact(&home, &root, None, "user.nickname")
        .unwrap()
        .contains("BE → FE 순서로 배포"));
    assert!(ops::search(&home, &root, None, "auth")
        .unwrap()
        .contains("GET /api/v2/auth/me"));
    assert!(ops::status(&home, &root, None).unwrap().contains("앱: app"));
    assert_eq!(ops::forget(&home, &id).unwrap(), "지웠습니다");
    assert!(ops::forget(&home, &id)
        .unwrap_err()
        .to_string()
        .contains("기록이 없습니다"));
    assert!(ops::note(&home, &root, None, &["app".into()], "x", "memo").is_err());
}

#[test]
fn add_group_and_named_app_lookup() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    let out = ops::add_group(&home, "demo", &[root.join("be"), root.join("fe")]).unwrap();
    assert!(out.contains("짝지은 호출 5/6"), "{out}");
    let out = ops::impact(&home, dir.path(), Some("demo"), "word").unwrap();
    assert!(out.contains("src/pages/WordsPage.tsx"), "{out}");
    assert!(ops::index(&home, dir.path(), Some("demo"))
        .unwrap()
        .contains("짝지은 호출 5/6"));
}

#[test]
fn a_repo_cannot_join_two_apps() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    ops::add(&home, &root).unwrap();
    let error = ops::add_group(&home, "other", &[root.join("be")])
        .unwrap_err()
        .to_string();
    assert!(error.contains("이미"), "{error}");
    // 같은 앱을 다시 등록하는 것은 된다.
    ops::add(&home, &root).unwrap();
}

#[test]
fn notes_attach_to_an_app_without_source() {
    let dir = common::tree(&[("plain/README.md", "# plain\n")]);
    let (home, repo) = (dir.path().join("home"), dir.path().join("plain"));
    ops::add_group(&home, "docs", std::slice::from_ref(&repo)).unwrap();
    let on = |target: &str| {
        ops::note(
            &home,
            &repo,
            Some("docs"),
            &[target.to_string()],
            "배포 전 확인",
            "rule",
        )
    };
    on("app").unwrap();
    on("repo:plain").unwrap();
    let out = ops::impact(&home, &repo, Some("docs"), "app").unwrap();
    assert!(out.contains("배포 전 확인"), "{out}");
}

const GET_ME: &str = "be/services/auth_service.py::AuthService.get_me";

#[test]
fn impact_is_brief_by_default_and_shows_the_calling_line() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    ops::add(&home, &root).unwrap();
    let out = ops::impact(&home, &root, None, GET_ME).unwrap();
    // 파일별로 묶고, 부르는 줄의 코드를 함께 준다(다시 grep 하지 않게).
    assert!(out.contains("    services/report_service.py\n"), "{out}");
    assert!(
        out.contains(":15 ReportService.build  | me = self.auth.get_me(user_id)"),
        "{out}"
    );
    // 다른 레포로 넘어간 간접 의존은 파일 이름으로 남는다.
    assert!(out.contains("src/pages/Badge.tsx"), "{out}");
    let repeated = "USES → services/auth_service.py::AuthService.get_me";
    assert!(!out.contains(repeated), "{out}");
    // full 도 같은 묶음 형식이다: 대상 경로를 줄마다 되풀이하지 않는다.
    let full = ops::impact_full(&home, &root, None, GET_ME).unwrap();
    assert!(!full.contains(repeated), "{full}");
    assert!(
        full.contains(":15 ReportService.build  | me = self.auth.get_me(user_id)"),
        "{full}"
    );
    assert!(!full.contains("full 로 본다"), "{full}");
    // 이름을 텍스트로 찾은 결과를 함께 준다: 목록에 없는 줄만 적으므로 다시 grep 하지 않아도 된다.
    assert!(
        out.contains("텍스트 확인: `get_me` 가 나오는 줄 4개 = 위 목록 2 + 그 밖 2"),
        "{out}"
    );
    assert!(out.contains(":14  | async def get_me():"), "{out}");
    assert!(out.contains(":8  | def get_me(self, user_id):"), "{out}");
    // 앱 전체의 미해석 숫자는 이 대상과 무관하다. 기본 출력에는 싣지 않는다.
    assert!(
        !out.contains("파싱 실패") && full.contains("파싱 실패"),
        "{out}"
    );
}

#[test]
fn source_returns_only_the_symbol_body_with_line_numbers() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    ops::add(&home, &root).unwrap();
    let out = ops::source(&home, &root, None, &[GET_ME.to_string()]).unwrap();
    assert!(out.contains(":8-16"), "{out}");
    assert!(out.contains("8       def get_me(self, user_id):"), "{out}");
    assert!(out.contains("WHERE user_id = %s"), "{out}");
    assert!(!out.contains("def __init__"), "{out}");
    let error = ops::source(&home, &root, None, &["be/main.py".to_string()])
        .unwrap_err()
        .to_string();
    assert!(error.contains("파일::심볼"), "{error}");
}

#[test]
fn a_tauri_command_reaches_the_screen_that_invokes_it() {
    let dir = common::tree(&[
        ("repos.txt", "desk https://example.invalid/demo/desk.git\n"),
        (
            "desk/src-tauri/src/commands.rs",
            "#[tauri::command]\npub fn settings_get() -> u8 {\n    1\n}\n",
        ),
        (
            "desk/src/lib/api.ts",
            "import { invoke } from \"@tauri-apps/api/core\";\n\
             export const settingsGet = () => invoke<number>(\"settings_get\");\n",
        ),
        (
            "desk/src/Screen.tsx",
            "import { settingsGet } from './lib/api';\n\
             export function Screen() {\n    settingsGet();\n    return null;\n}\n",
        ),
    ]);
    let (home, root) = (dir.path().join("home"), dir.path().canonicalize().unwrap());
    ops::add(&home, &root).unwrap();
    let out = ops::impact(
        &home,
        &root,
        None,
        "desk/src-tauri/src/commands.rs::settings_get",
    )
    .unwrap();
    assert!(
        out.contains("src/lib/api.ts") && out.contains("src/Screen.tsx"),
        "{out}"
    );
    // 명령 이름으로도 물을 수 있다.
    let by_name = ops::impact(&home, &root, None, "TAURI settings_get").unwrap();
    assert!(by_name.contains("src/Screen.tsx"), "{by_name}");
}

#[test]
fn impact_and_outline_take_several_targets_at_once() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    ops::add(&home, &root).unwrap();
    let targets = [
        GET_ME.to_string(),
        "be/services/report_service.py::ReportService.build".to_string(),
    ];
    let out = ops::impact_many(&home, &root, None, &targets, false).unwrap();
    assert_eq!(out.matches("대상: ").count(), 2, "{out}");
    let files = [
        "be/services/auth_service.py".to_string(),
        "be/services/report_service.py".to_string(),
    ];
    let both = ops::outline_many(&home, &root, None, &files).unwrap();
    assert!(
        both.contains("class AuthService") && both.contains("class ReportService"),
        "{both}"
    );
}

#[test]
fn search_finds_notes_by_the_words_in_their_text() {
    let dir = common::fixture();
    let (home, root) = (dir.path().join("home"), common::app_root(&dir));
    ops::add(&home, &root).unwrap();
    let target = ["be/services/auth_service.py".to_string()];
    ops::note(
        &home,
        &root,
        None,
        &target,
        "집필 요청은 화면에서 서비스로 가고 LLM 호출은 여기서만 한다",
        "summary",
    )
    .unwrap();
    let found = ops::search(&home, &root, None, "집필 LLM").unwrap();
    assert!(found.contains("LLM 호출은 여기서만 한다"), "{found}");
    let missed = ops::search(&home, &root, None, "nosuchthing").unwrap();
    assert!(missed.contains("일치하는 대상이 없습니다"), "{missed}");
}
