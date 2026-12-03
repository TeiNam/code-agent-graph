mod common;

use real_graph::impact::{self, Basis, Hit, ImpactReport};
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

#[test]
fn truncation_keeps_the_nearest_hits() {
    use real_graph::impact::{render, Coverage, Hit, ImpactReport, RepoCoverage, MAX_HITS_SHOWN};
    let hit = |repo: &str, name: String, distance: u32| Hit {
        repo: repo.to_string(),
        label: "File".to_string(),
        name,
        file: String::new(),
        line: None,
        distance,
        confidence: Confidence::High,
        column_unknown: false,
        via: String::new(),
        basis: Basis::Linked,
        symbol_kind: String::new(),
        hops: distance,
    };
    let repo = |name: &str| RepoCoverage {
        name: name.to_string(),
        head_commit: String::new(),
        indexed_at: 0,
    };
    let far = (0..=MAX_HITS_SHOWN).map(|n| hit("fe", format!("src/far{n}.ts"), 3));
    let report = ImpactReport {
        target: "user".to_string(),
        dependents: far
            .chain([hit("be", "services/near.py".to_string(), 1)])
            .collect(),
        dependencies: Vec::new(),
        notes: Vec::new(),
        coverage: Coverage {
            repos: vec![repo("fe"), repo("be")],
            ..Coverage::default()
        },
    };
    let out = render(&report);
    assert!(out.contains("services/near.py"), "{out}");
    assert!(out.contains("… 외 2개"), "{out}");
}

#[test]
fn file_hits_carry_the_line_and_function_of_the_use() {
    let dir = common::fixture();
    let r = report(&dir, "user.nickname");
    let hit = r
        .dependents
        .iter()
        .find(|h| h.name == "services/auth_service.py::AuthService.get_me")
        .unwrap();
    assert_eq!((hit.label.as_str(), hit.line), ("Symbol", Some(10)));
    assert!(impact::render(&r).contains("services/auth_service.py::AuthService.get_me:10"));
}

// ---- 심볼 ----

/// `{repo}/{name}`, 정렬.
fn names(hits: &[Hit]) -> Vec<String> {
    let mut v: Vec<_> = hits
        .iter()
        .map(|h| format!("{}/{}", h.repo, h.name))
        .collect();
    v.sort();
    v
}

#[test]
fn method_target_reaches_callers_not_whole_files() {
    let r = report(
        &common::fixture(),
        "be/services/auth_service.py::AuthService.get_me",
    );
    let n = names(&r.dependents);
    for must in [
        "be/services/report_service.py::ReportService.build",
        "be/apis/routes/v2/auth.py::get_me",
        "fe/src/pages/Badge.tsx::useBadge", // 엔드포인트 → ApiCall → getMe → useBadge
    ] {
        assert!(n.contains(&must.to_string()), "{must} 가 빠짐: {n:?}");
    }
    // 같은 파일이지만 부르지 않는다
    assert!(
        !n.iter()
            .any(|x| x.ends_with("report_service.py::summarize")),
        "{n:?}"
    );
    assert_eq!(r.target, "be/services/auth_service.py::AuthService.get_me");
    let shown = impact::render(&r);
    assert!(
        shown.contains("services/report_service.py::ReportService.build:15  [method]"),
        "{shown}"
    );
    assert!(
        shown.contains("이름만 일치 0 · 심볼 미상 파일 0 · 수신자 미상 호출"),
        "{shown}"
    );
}

#[test]
fn class_target_starts_from_all_its_methods() {
    let r = report(
        &common::fixture(),
        "be/services/base_service.py::BaseService",
    );
    let n = names(&r.dependents);
    // EXTENDS
    assert!(
        n.contains(&"be/services/report_service.py::ReportService".to_string()),
        "{n:?}"
    );
    // OVERRIDES: 클래스가 아니라 메서드에서 출발해야 닿는다
    let audit = r
        .dependents
        .iter()
        .find(|h| h.name == "services/report_service.py::ReportService.audit")
        .unwrap();
    assert_eq!((audit.basis, audit.distance), (Basis::Linked, 1));
}

#[test]
fn name_only_callers_are_shown_as_low_confidence() {
    let dir = common::fixture();
    std::fs::write(
        common::app_root(&dir).join("be/services/sink.py"),
        "class Sink:\n    def write(self, n):\n        return n\n",
    )
    .unwrap();
    let r = report(&dir, "be/services/sink.py::Sink.write");
    let hit = r
        .dependents
        .iter()
        .find(|h| h.name.ends_with("ReportService.build"))
        .unwrap();
    assert_eq!(
        (hit.basis, hit.confidence),
        (Basis::NameOnly, Confidence::Low)
    );
    assert_eq!(r.coverage.name_only, 1);
    assert!(impact::render(&r).contains("(이름만 일치)"));
}

#[test]
fn opaque_importer_is_kept_as_a_file_level_hit() {
    let importer = |r: &ImpactReport| {
        r.dependents
            .iter()
            .find(|h| h.label == "File" && h.name == "services/report_service.py")
            .unwrap()
            .clone()
    };
    // 파일 대상이면 IMPORTS 로 바로 닿는다
    let r = report(&common::fixture(), "be/services/word_service.py");
    assert_eq!(importer(&r).basis, Basis::Linked);
    // 심볼 대상이면 "무엇을 쓰는지 모르는 파일" 로 남는다
    let r = report(
        &common::fixture(),
        "be/services/word_service.py::WordService.add",
    );
    let hit = importer(&r);
    assert_eq!(
        (hit.basis, hit.confidence),
        (Basis::UnknownImporter, Confidence::Low)
    );
    assert_eq!(r.coverage.unknown_importers, 1);
    assert!(impact::render(&r).contains("(심볼 미상)"));
}

#[test]
fn star_reexport_carries_the_opaque_importer() {
    let dir = common::fixture();
    let be = common::app_root(&dir).join("be");
    std::fs::write(
        be.join("barrel.py"),
        "from services.base_service import *\n",
    )
    .unwrap();
    std::fs::write(
        be.join("loader.py"),
        "import barrel\n\ndef load(reg):\n    reg.add(barrel)\n",
    )
    .unwrap();
    let r = report(&dir, "be/services/base_service.py::BaseService.audit");
    let hit = r.dependents.iter().find(|h| h.name == "loader.py").unwrap();
    assert_eq!(hit.basis, Basis::UnknownImporter);
}

#[test]
fn unknown_symbol_target_is_an_error() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    for raw in ["be/services/auth_service.py::nosuch", "be/nosuch.py::f"] {
        let err = impact::parse_target(&mut s, &app, &common::app_root(&dir), raw).unwrap_err();
        assert!(err.to_string().contains("찾지 못했습니다"), "{err}");
    }
}

#[test]
fn column_impact_is_narrower_than_before_but_keeps_the_page() {
    let r = report(&common::fixture(), "user.nickname");
    let f = files(&r.dependents);
    assert!(
        f.contains(&"fe/src/pages/ProfilePage.tsx".to_string()),
        "{f:?}"
    );
    assert!(
        !f.contains(&"be/services/word_service.py".to_string()),
        "{f:?}"
    );
    let n = names(&r.dependents);
    assert!(
        !n.iter()
            .any(|x| x.ends_with("report_service.py::summarize")),
        "{n:?}"
    );
}

#[test]
fn file_level_chains_still_reach_endpoints_and_the_frontend() {
    // `WordService` 는 `self.db.select(…)` 로 `Db` 를 쓰지만 `Db.select` 선언이 없어 심볼로는 안 이어진다.
    // 파일 단위(IMPORTS)로 닿은 파일의 엔드포인트와 그 뒤 FE 는 전처럼 나와야 한다.
    let r = report(&common::fixture(), "be/utils/db.py");
    let f = files(&r.dependents);
    for must in [
        "be/apis/routes/v2/word.py",
        "fe/src/api/word.ts",
        "fe/src/pages/WordsPage.tsx",
    ] {
        assert!(f.contains(&must.to_string()), "{must} 가 빠짐: {f:?}");
    }
    assert!(r
        .dependents
        .iter()
        .any(|h| h.label == "Endpoint" && h.name == "GET /api/v2/words"));
    // 의존하는 쪽도: import 로 닿은 파일이 읽는 컬럼이 나온다.
    let r = report(&common::fixture(), "be/main.py");
    assert!(
        r.dependencies
            .iter()
            .any(|h| h.label == "Column" && h.name == "user.nickname"),
        "{:?}",
        names(&r.dependencies)
    );
}

#[test]
fn brief_caps_name_only_matches_and_counts_the_rest() {
    use real_graph::impact::{Coverage, ImpactReport};
    use real_graph::impact_brief::{render, NAME_ONLY_SHOWN};
    const EXTRA: usize = 7;
    let hit = |n: usize| Hit {
        repo: "be".to_string(),
        label: "Symbol".to_string(),
        name: format!("a{n}.py::f"),
        file: format!("a{n}.py"),
        line: Some(1),
        distance: 1,
        confidence: Confidence::Low,
        column_unknown: false,
        via: "이름만 일치 → x.py::C.save".to_string(),
        basis: Basis::NameOnly,
        symbol_kind: "function".to_string(),
        hops: 1,
    };
    let report = ImpactReport {
        target: "be/x.py::C.save".to_string(),
        dependents: (0..NAME_ONLY_SHOWN + EXTRA).map(hit).collect(),
        dependencies: Vec::new(),
        notes: Vec::new(),
        coverage: Coverage::default(),
    };
    let out = render(&report, &Default::default());
    assert_eq!(
        out.matches("(이름만 일치)").count(),
        NAME_ONLY_SHOWN,
        "{out}"
    );
    assert!(out.contains(&format!("이름만 일치 {EXTRA}곳 더")), "{out}");
}

#[test]
fn brief_marks_a_linked_hit_of_low_confidence() {
    use real_graph::impact::Coverage;
    let hit = Hit {
        repo: "fe".to_string(),
        label: "Symbol".to_string(),
        name: "src/api/word.ts::streamWord".to_string(),
        file: "src/api/word.ts".to_string(),
        line: Some(9),
        distance: 2,
        confidence: Confidence::Low,
        column_unknown: false,
        via: "MAKES → src/api/word.ts:9".to_string(),
        basis: Basis::Linked,
        symbol_kind: "function".to_string(),
        hops: 0,
    };
    let report = ImpactReport {
        target: "GET /api/v2/words/stream".to_string(),
        dependents: vec![hit],
        dependencies: Vec::new(),
        notes: Vec::new(),
        coverage: Coverage::default(),
    };
    let out = real_graph::impact_brief::render(&report, &Default::default());
    assert!(
        out.contains("streamWord") && out.contains("(확신 낮음)"),
        "{out}"
    );
}

fn code_hit(file: &str, line: u32, hops: u32, basis: Basis) -> Hit {
    Hit {
        repo: "be".to_string(),
        label: "Symbol".to_string(),
        name: format!("{file}::f{line}"),
        file: file.to_string(),
        line: Some(line),
        distance: hops,
        confidence: Confidence::High,
        column_unknown: false,
        via: "USES → x.py::C.save".to_string(),
        basis,
        symbol_kind: "function".to_string(),
        hops,
    }
}

fn brief_report(dependents: Vec<Hit>) -> ImpactReport {
    ImpactReport {
        target: "be/x.py::C.save".to_string(),
        dependents,
        dependencies: Vec::new(),
        notes: Vec::new(),
        coverage: real_graph::impact::Coverage::default(),
    }
}

#[test]
fn full_lists_every_indirect_file_with_its_count_instead_of_every_hit() {
    use real_graph::impact_brief::{render, render_full, NAME_ONLY_SHOWN};
    const FILES: u32 = 12;
    const PER_FILE: u32 = 5;
    let indirect = (0..FILES).flat_map(|f| {
        (1..=PER_FILE).map(move |l| code_hit(&format!("far{f}.py"), l, 2, Basis::Linked))
    });
    let by_name = (0..NAME_ONLY_SHOWN as u32 + 3)
        .map(|n| code_hit(&format!("named{n}.py"), 1, 1, Basis::NameOnly));
    let report = brief_report(indirect.chain(by_name).collect());
    let full = render_full(&report, &Default::default());
    for f in 0..FILES {
        assert!(
            full.contains(&format!("    far{f}.py ({PER_FILE}곳)\n")),
            "{full}"
        );
    }
    // 간접 의존은 파일당 한 줄이다(닿은 곳마다 한 줄이 아니다).
    assert!(!full.contains("far0.py::f1"), "{full}");
    assert_eq!(
        full.matches("(이름만 일치)").count(),
        NAME_ONLY_SHOWN + 3,
        "{full}"
    );
    assert!(!full.contains("full 로 본다"), "{full}");
    // 기본 출력은 파일을 줄여 적고 full 을 안내한다.
    let brief = render(&report, &Default::default());
    assert!(
        brief.contains("외 파일 4개") && brief.contains("full 로 본다"),
        "{brief}"
    );
}

#[test]
fn brief_points_to_full_when_only_name_only_matches_are_cut() {
    use real_graph::impact_brief::{render, NAME_ONLY_SHOWN};
    let by_name = (0..NAME_ONLY_SHOWN as u32 + 2)
        .map(|n| code_hit(&format!("named{n}.py"), 1, 1, Basis::NameOnly));
    let brief = render(&brief_report(by_name.collect()), &Default::default());
    assert!(brief.contains("full 로 본다"), "{brief}");
}
