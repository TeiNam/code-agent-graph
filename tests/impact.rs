mod common;

use real_graph::impact::{self, Hit, ImpactReport};
use real_graph::model::Confidence;

fn report(dir: &tempfile::TempDir, raw: &str) -> ImpactReport {
    let (mut s, app, _) = common::indexed(dir);
    let t = impact::parse_target(&mut s, &app, &common::app_root(dir), raw).unwrap();
    impact::impact(&mut s, &app, &t, vec![]).unwrap()
}

fn files(hits: &[Hit]) -> Vec<String> {
    let mut v: Vec<_> = hits
        .iter()
        .map(|h| format!("{}/{}", h.repo, h.file))
        .collect();
    v.sort();
    v.dedup();
    v
}

#[test]
fn column_change_reaches_the_frontend_page() {
    let dir = common::fixture();
    let r = report(&dir, "user.nickname");
    let f = files(&r.dependents);
    for must in [
        "be/services/auth_service.py",
        "be/apis/routes/v2/auth.py",
        "fe/src/api/auth.ts",
        "fe/src/pages/ProfilePage.tsx",
    ] {
        assert!(f.contains(&must.to_string()), "{must} 가 빠짐: {f:?}");
    }
    assert!(!f.contains(&"fe/src/pages/WordsPage.tsx".to_string()));
    assert!(r
        .dependents
        .iter()
        .any(|h| h.label == "Endpoint" && h.name == "GET /api/v2/auth/me"));
}

#[test]
fn column_query_includes_table_level_uses_marked_unknown() {
    let dir = common::fixture();
    let r = report(&dir, "word.created_at");
    let unknown: Vec<_> = r
        .dependents
        .iter()
        .filter(|h| h.column_unknown)
        .map(|h| h.file.as_str())
        .collect();
    assert!(unknown.contains(&"services/word_service.py"));
    assert!(report(&dir, "word.text")
        .dependents
        .iter()
        .any(|h| h.file == "services/word_service.py" && !h.column_unknown));
}

#[test]
fn table_only_used_through_helpers_is_found() {
    let dir = common::fixture();
    let f = files(&report(&dir, "word").dependents);
    assert!(f.contains(&"be/services/word_service.py".to_string()));
    assert!(f.contains(&"fe/src/pages/WordsPage.tsx".to_string()));
}

#[test]
fn frontend_file_lists_what_it_depends_on() {
    let dir = common::fixture();
    let r = report(&dir, "fe/src/api/auth.ts");
    assert!(r
        .dependencies
        .iter()
        .any(|h| h.label == "Endpoint" && h.name == "GET /api/v2/auth/me"));
    assert!(r
        .dependencies
        .iter()
        .any(|h| h.label == "Column" && h.name == "user.nickname"));
}

#[test]
fn suffix_matched_link_is_low_confidence() {
    let dir = common::fixture();
    let r = report(&dir, "POST /api/v2/words/{word_id}/stream");
    let hit = r.dependents.iter().find(|h| h.label == "ApiCall").unwrap();
    assert_eq!(hit.confidence, Confidence::Low);
}

#[test]
fn import_cycle_terminates() {
    let dir = common::fixture();
    let f = files(&report(&dir, "fe/src/pages/cycle.ts").dependents);
    assert!(f.contains(&"fe/src/pages/shared.ts".to_string()));
    assert!(f.contains(&"fe/src/pages/ProfilePage.tsx".to_string()));
}

#[test]
fn unknown_target_is_an_error_not_an_empty_report() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let root = common::app_root(&dir);
    let err = impact::parse_target(&mut s, &app, &root, "nosuch_table").unwrap_err();
    assert!(err.to_string().contains("찾지 못했습니다"));
    let err = impact::parse_target(&mut s, &app, &root, "GET /api/v2/nope").unwrap_err();
    assert!(err.to_string().contains("찾지 못했습니다"));
}

#[test]
fn coverage_and_render_state_the_limits() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let t = impact::parse_target(&mut s, &app, &common::app_root(&dir), "user.nickname").unwrap();
    let r = impact::impact(&mut s, &app, &t, vec!["be".into()]).unwrap();
    assert_eq!(
        (r.coverage.unresolved_calls, r.coverage.unmatched_endpoints),
        (1, 1)
    );
    let text = impact::render(&r);
    assert!(text.contains("낡음: be"));
    assert!(text.contains("src/pages/ProfilePage.tsx"));
    assert!(text.contains("미해석 호출 1"));
}
