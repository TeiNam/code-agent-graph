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
