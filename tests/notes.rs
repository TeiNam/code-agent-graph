mod common;

use real_graph::impact::{self, Target};
use real_graph::notes::{self, NoteKind};
use real_graph::store::{Store, LOCK_TIMEOUT};
use real_graph::{index, registry};

const TRICKY: &str = "BE 먼저 머지한 뒤 FE.\n'Y'/'N' 은 \"불리언\" 이 아니다";

#[test]
fn note_shows_up_in_impact_of_anything_on_the_chain() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let root = common::app_root(&dir);
    let ep = impact::parse_target(&mut s, &app, &root, "GET /api/v2/auth/me").unwrap();
    let id = notes::add_note(&mut s, &app, &[ep], TRICKY, NoteKind::Rule).unwrap();
    let col = impact::parse_target(&mut s, &app, &root, "user.nickname").unwrap();
    let r = impact::impact(&mut s, &app, &col, vec![]).unwrap();
    assert_eq!(r.notes.len(), 1);
    assert_eq!(
        (
            r.notes[0].id.as_str(),
            r.notes[0].text.as_str(),
            r.notes[0].kind.as_str()
        ),
        (id.as_str(), TRICKY, "rule")
    );
    assert!(impact::render(&r).contains("'Y'/'N'"));
}

#[test]
fn note_survives_reindex() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let t = impact::parse_target(&mut s, &app, &common::app_root(&dir), "user").unwrap();
    notes::add_note(
        &mut s,
        &app,
        std::slice::from_ref(&t),
        "스키마 변경은 마이그레이션 SQL 과 함께",
        NoteKind::Pitfall,
    )
    .unwrap();
    index::index_app(&mut s, &app).unwrap();
    assert_eq!(
        impact::impact(&mut s, &app, &t, vec![])
            .unwrap()
            .notes
            .len(),
        1
    );
}

#[test]
fn note_is_shared_across_checkouts_of_the_same_project() {
    let a = common::fixture();
    let b = common::fixture();
    let home = a.path().join("home");
    let mut s = Store::open_write(&home, LOCK_TIMEOUT).unwrap();
    let mut apps = vec![];
    for dir in [&a, &b] {
        let spec = registry::discover(&common::app_root(dir)).unwrap();
        let app = registry::save(&mut s, &spec).unwrap();
        index::index_app(&mut s, &app).unwrap();
        apps.push(
            registry::app_for(&mut s, &common::app_root(dir))
                .unwrap()
                .unwrap(),
        );
    }
    let ta = impact::parse_target(
        &mut s,
        &apps[0],
        &common::app_root(&a),
        "GET /api/v2/auth/me",
    )
    .unwrap();
    notes::add_note(
        &mut s,
        &apps[0],
        &[ta],
        "인증 응답을 바꾸면 스토어도",
        NoteKind::Rule,
    )
    .unwrap();
    let tb = impact::parse_target(
        &mut s,
        &apps[1],
        &common::app_root(&b),
        "GET /api/v2/auth/me",
    )
    .unwrap();
    assert_eq!(
        impact::impact(&mut s, &apps[1], &tb, vec![])
            .unwrap()
            .notes
            .len(),
        1
    );
}

#[test]
fn orphaned_note_is_listed_and_reattaches() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let root = common::app_root(&dir);
    let file = root.join("be/apis/routes/v2/auth.py");
    let original = std::fs::read_to_string(&file).unwrap();
    let t = impact::parse_target(&mut s, &app, &root, "GET /api/v2/auth/me").unwrap();
    notes::add_note(
        &mut s,
        &app,
        std::slice::from_ref(&t),
        "기록",
        NoteKind::Review,
    )
    .unwrap();
    std::fs::write(&file, original.replace("\"/me\"", "\"/whoami\"")).unwrap();
    index::index_app(&mut s, &app).unwrap();
    assert_eq!(notes::orphans(&mut s, &app).unwrap().len(), 1);
    assert_eq!(index::status(&mut s, &app).unwrap().orphan_notes.len(), 1);
    std::fs::write(&file, original).unwrap();
    index::index_app(&mut s, &app).unwrap();
    assert!(notes::orphans(&mut s, &app).unwrap().is_empty());
    assert_eq!(
        impact::impact(&mut s, &app, &t, vec![])
            .unwrap()
            .notes
            .len(),
        1
    );
}

#[test]
fn forget_removes_and_reports_unknown_ids() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let id = notes::add_note(&mut s, &app, &[Target::App], "앱 요약", NoteKind::Summary).unwrap();
    assert!(notes::forget(&mut s, &id).unwrap());
    assert!(!notes::forget(&mut s, &id).unwrap());
    assert!(impact::impact(&mut s, &app, &Target::App, vec![])
        .unwrap()
        .notes
        .is_empty());
}

#[test]
fn search_returns_targets_usable_by_impact() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let hits = notes::search(&mut s, &app, "AUTH").unwrap();
    let targets: Vec<_> = hits.iter().map(|h| h.target.as_str()).collect();
    assert!(targets.contains(&"GET /api/v2/auth/me"));
    assert!(targets.contains(&"be/services/auth_service.py"));
    for h in &hits {
        impact::parse_target(&mut s, &app, &common::app_root(&dir), &h.target).unwrap();
    }
}

#[test]
fn blank_note_and_bad_kind_are_rejected() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    assert!(notes::add_note(&mut s, &app, &[Target::App], "  \n", NoteKind::Rule).is_err());
    assert!("memo".parse::<NoteKind>().is_err());
}
