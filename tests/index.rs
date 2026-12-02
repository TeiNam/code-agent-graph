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
            "MATCH (f:File)-[:MAKES]->(:ApiCall)-[c:CALLS]->(e:Endpoint) \
             RETURN f.path, e.method, e.path, c.confidence ORDER BY e.path, e.method",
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
            "MATCH (:File {path: 'services/auth_service.py'})-[:READS]->(c:Column) \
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
    assert_eq!(int(&files[0][0]), 16);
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
