mod common;

use real_graph::store::{int, text, Params, Store, LOCK_TIMEOUT};
use real_graph::{index, registry};

#[test]
fn discover_reads_repos_txt() {
    let dir = common::fixture();
    let spec = registry::discover(&common::app_root(&dir)).unwrap();
    assert_eq!(spec.name, "app");
    assert_eq!(
        spec.repos
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        ["fe", "be"]
    );
    assert_eq!(
        registry::project_of(&spec.repos[1]),
        "https://example.invalid/demo/demo-be"
    );
}

#[test]
fn discover_rejects_a_plain_folder() {
    let dir = tempfile::tempdir().unwrap();
    assert!(registry::discover(dir.path())
        .unwrap_err()
        .to_string()
        .contains("repos.txt"));
}

#[test]
fn index_counts_and_matches_calls() {
    let dir = common::fixture();
    let (_s, _app, sum) = common::indexed(&dir);
    assert_eq!(
        (sum.endpoints, sum.api_calls, sum.matched_calls, sum.tables),
        (5, 6, 5, 2)
    );
}

#[test]
fn cross_repo_calls_edges_exist() {
    let dir = common::fixture();
    let (mut s, _, _) = common::indexed(&dir);
    let rows = s
        .run(
            "MATCH (f:Symbol)-[:MAKES]->(:ApiCall)-[c:CALLS]->(e:Endpoint) \
             RETURN f.file, e.method, e.path, c.confidence ORDER BY e.path, e.method",
            Params::new(),
        )
        .unwrap();
    let got: Vec<String> = rows
        .iter()
        .map(|r| r.iter().map(text).collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(
        got,
        [
            "src/api/auth.ts GET /api/v2/auth/me high",
            "src/api/word.ts GET /api/v2/words high",
            "src/api/word.ts GET /api/v2/words high",
            "src/api/word.ts DELETE /api/v2/words/{} high",
            "src/api/word.ts POST /api/v2/words/{}/stream low",
        ]
    );
}

#[test]
fn problems_list_what_could_not_be_linked() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let st = index::status(&mut s, &app).unwrap();
    let has = |kind: &str, needle: &str| {
        st.problems
            .iter()
            .any(|p| p.kind == kind && format!("{} {}", p.file, p.what).contains(needle))
    };
    assert!(has("UnresolvedCall", "src/api/word.ts"));
    assert!(has("UnmatchedEndpoint", "/api/v2/words/export"));
    assert!(has("UnresolvedImport", "@/missing/alias"));
    assert!(st.repos.iter().all(|r| !r.stale));
    assert!(index::render_status(&st).contains("/api/v2/words/export"));
}

#[test]
fn group_binds_sibling_folders_into_one_app() {
    let dir = common::fixture();
    let root = common::app_root(&dir);
    let mut s = Store::open_write(&dir.path().join("home"), LOCK_TIMEOUT).unwrap();
    let spec = registry::group("demo", &[root.join("be"), root.join("fe")]).unwrap();
    assert_eq!(
        (spec.uid.as_str(), spec.root.is_none()),
        ("group:demo", true)
    );
    let app = registry::save(&mut s, &spec).unwrap();
    assert_eq!(index::index_app(&mut s, &app).unwrap().matched_calls, 5);
    assert_eq!(
        registry::app_for(&mut s, &root.join("be/services"))
            .unwrap()
            .unwrap()
            .name,
        "demo"
    );
}

#[test]
fn editing_a_file_makes_the_repo_stale_and_reindex_replaces() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    assert!(index::stale_repos(&app).is_empty());
    let svc = common::app_root(&dir).join("be/services/auth_service.py");
    std::fs::write(
        &svc,
        std::fs::read_to_string(&svc)
            .unwrap()
            .replace("user_id, nickname", "user_id, email"),
    )
    .unwrap();
    assert_eq!(index::stale_repos(&app), ["be"]);
    index::index_app(&mut s, &app).unwrap();
    let rows = s
        .run(
            "MATCH (:Symbol {file: 'services/auth_service.py'})-[:READS]->(c:Column) \
             RETURN c.column ORDER BY c.column",
            Params::new(),
        )
        .unwrap();
    assert_eq!(
        rows.iter().map(|r| text(&r[0])).collect::<Vec<_>>(),
        ["email", "user_id"]
    );
    let files = s
        .run("MATCH (f:File) RETURN count(f)", Params::new())
        .unwrap();
    assert_eq!(int(&files[0][0]), 19);
}

#[test]
fn a_deleted_repo_folder_is_reported_not_fatal() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    std::fs::remove_dir_all(common::app_root(&dir).join("fe")).unwrap();
    index::index_app(&mut s, &app).unwrap();
    let st = index::status(&mut s, &app).unwrap();
    assert!(st
        .problems
        .iter()
        .any(|p| p.repo == "fe" && p.what.contains("레포 폴더가 없음")));
}

#[test]
fn app_for_finds_the_app_from_inside_a_repo() {
    let dir = common::fixture();
    let (mut s, _, _) = common::indexed(&dir);
    let app = registry::app_for(&mut s, &common::app_root(&dir).join("be/services"))
        .unwrap()
        .unwrap();
    assert_eq!(app.name, "app");
    assert!(registry::app_for(&mut s, dir.path()).unwrap().is_none());
}

// ---- 심볼 ----

const REPORT: &str = "services/report_service.py";

/// 질의 결과의 각 행을 공백으로 이은 글자.
fn lines(s: &mut Store, cypher: &str) -> Vec<String> {
    s.run(cypher, Params::new())
        .unwrap()
        .iter()
        .map(|r| r.iter().map(text).collect::<Vec<_>>().join(" "))
        .collect()
}

fn count(s: &mut Store, cypher: &str) -> usize {
    s.run(cypher, Params::new()).unwrap().len()
}

#[test]
fn symbols_and_their_links_are_stored() {
    let dir = common::fixture();
    let (mut s, _, sum) = common::indexed(&dir);
    assert_eq!(
        lines(
            &mut s,
            &format!("MATCH (s:Symbol {{file: '{REPORT}'}}) RETURN s.name, s.symbol_kind, s.parent ORDER BY s.line")
        ),
        [
            format!("{REPORT}::summarize function "),
            format!("{REPORT}::ReportService class "),
            format!("{REPORT}::ReportService.__init__ method ReportService"),
            format!("{REPORT}::ReportService.build method ReportService"),
            format!("{REPORT}::ReportService.audit method ReportService"),
            format!("{REPORT}::export_all function "),
        ]
    );
    let from = |rel: &str, name: &str| {
        format!("MATCH (:Symbol {{name: '{REPORT}::{name}'}})-[:{rel}]->(t) RETURN t.name ORDER BY t.name")
    };
    assert_eq!(
        lines(&mut s, &from("USES", "ReportService.build")),
        [
            "services/auth_service.py::AuthService.get_me".to_string(),
            format!("{REPORT}::ReportService.audit"),
            format!("{REPORT}::summarize"),
        ]
    );
    assert_eq!(
        lines(&mut s, &from("EXTENDS", "ReportService")),
        ["services/base_service.py::BaseService"]
    );
    assert_eq!(
        lines(&mut s, &from("OVERRIDES", "ReportService.audit")),
        ["services/base_service.py::BaseService.audit"]
    );
    let defined =
        format!("MATCH (:File {{name: '{REPORT}'}})-[:DEFINES]->(s:Symbol) RETURN s.name");
    assert_eq!(count(&mut s, &defined), 6);
    assert_eq!(
        lines(
            &mut s,
            &format!("MATCH (s:Symbol {{name: '{REPORT}::ReportService.build'}}) WHERE s.exported = true RETURN s.unresolved_calls, s.signature, s.end_line")
        ),
        ["|write| def build(self, user_id, sink) 18"]
    );
    assert!(sum.symbols > 6, "{}", sum.symbols);
}

#[test]
fn facts_attach_to_the_enclosing_symbol_exactly_once() {
    let dir = common::fixture();
    let (mut s, _, _) = common::indexed(&dir);
    assert_eq!(
        count(
            &mut s,
            "MATCH (:Symbol {name: 'services/auth_service.py::AuthService.get_me'})-[:READS]->(:Column {name: 'user.nickname'}) RETURN 1"
        ),
        1
    );
    assert_eq!(
        count(
            &mut s,
            "MATCH (:File {name: 'services/auth_service.py'})-[:READS]->(t) RETURN t.name"
        ),
        0
    );
    assert_eq!(
        lines(&mut s, "MATCH (:Endpoint {name: 'GET /api/v2/auth/me'})-[:HANDLED_BY]->(h:Symbol) RETURN h.name"),
        ["apis/routes/v2/auth.py::get_me"]
    );
    assert_eq!(
        count(
            &mut s,
            "MATCH (:Endpoint {name: 'GET /api/v2/auth/me'})-[:HANDLED_IN]->(f) RETURN f.name"
        ),
        0
    );
    assert_eq!(
        lines(&mut s, "MATCH (h:Symbol)-[:MAKES]->(:ApiCall)-[:CALLS]->(:Endpoint {name: 'GET /api/v2/auth/me'}) RETURN h.name"),
        ["src/api/auth.ts::getMe"]
    );
    assert_eq!(
        lines(
            &mut s,
            "MATCH (h:Symbol)-[:USES]->(:Symbol {name: 'src/api/auth.ts::getMe'}) RETURN h.name ORDER BY h.name"
        ),
        ["src/pages/Badge.tsx::useBadge", "src/pages/ProfilePage.tsx::ProfilePage"]
    );
}

#[test]
fn opaque_and_star_imports_are_flagged() {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    let flagged = |to: &str| {
        format!("MATCH (:File {{name: '{REPORT}'}})-[r:IMPORTS]->(:File {{name: '{to}'}}) WHERE r.opaque = true RETURN r.line")
    };
    assert_eq!(count(&mut s, &flagged("services/word_service.py")), 1);
    assert_eq!(count(&mut s, &flagged("services/auth_service.py")), 0);
    let st = index::status(&mut s, &app).unwrap();
    assert_eq!(st.opaque_imports, 1);
    assert!(st.symbols > 6 && st.unresolved_method_calls > 0);
    let shown = index::render_status(&st);
    assert!(
        shown.contains("심볼") && shown.contains("수신자 미상 호출"),
        "{shown}"
    );
}

#[test]
fn duplicate_symbol_names_keep_the_first() {
    let dir = common::fixture();
    std::fs::write(
        common::app_root(&dir).join("be/dup.py"),
        "def f():\n    pass\n\ndef f():\n    return 1\n",
    )
    .unwrap();
    let (mut s, _, _) = common::indexed(&dir);
    assert_eq!(
        lines(
            &mut s,
            "MATCH (s:Symbol {file: 'dup.py'}) RETURN s.name, s.line"
        ),
        ["dup.py::f 1"]
    );
}
