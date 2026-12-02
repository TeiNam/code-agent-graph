mod common;

use real_graph::extract::{typescript, walk};
use real_graph::model::{ProblemKind, RepoFacts};

fn facts() -> RepoFacts {
    let dir = common::fixture();
    let root = common::app_root(&dir).join("fe");
    typescript::extract(&root, &walk(&root).unwrap())
}

#[test]
fn client_calls_get_the_base_url_without_host() {
    let f = facts();
    let call = |func: &str| {
        f.api_calls
            .iter()
            .find(|c| c.function == func)
            .unwrap()
            .clone()
    };
    assert_eq!(
        (call("getMe").method.as_str(), call("getMe").path.as_deref()),
        ("GET", Some("/api/v2/auth/me"))
    );
    assert_eq!(call("listWords").path.as_deref(), Some("/api/v2/words"));
    assert_eq!(
        (
            call("deleteWord").method.as_str(),
            call("deleteWord").path.as_deref()
        ),
        ("DELETE", Some("/api/v2/words/{}"))
    );
    assert_eq!(call("getMe").file, "src/api/auth.ts");
    assert_eq!(call("getMe").line, 4);
}

#[test]
fn fetch_with_unknown_base_is_suffix_only() {
    let c = facts()
        .api_calls
        .into_iter()
        .find(|c| c.function == "streamWord")
        .unwrap();
    assert_eq!(
        (c.method.as_str(), c.path.as_deref(), c.suffix_only),
        ("POST", Some("/words/{}/stream"), true)
    );
}

#[test]
fn fetch_on_client_get_uri_resolves_fully() {
    let c = facts()
        .api_calls
        .into_iter()
        .find(|c| c.function == "refresh")
        .unwrap();
    assert_eq!(
        (c.method.as_str(), c.path.as_deref(), c.suffix_only),
        ("GET", Some("/api/v2/words"), false)
    );
}

#[test]
fn non_literal_path_is_unresolved_and_reported() {
    let f = facts();
    let c = f
        .api_calls
        .iter()
        .find(|c| c.function == "wordDetail")
        .unwrap();
    assert_eq!(c.path, None);
    assert!(f
        .problems
        .iter()
        .any(|p| p.kind == ProblemKind::UnresolvedCall && p.file == "src/api/word.ts"));
}

#[test]
fn external_fetch_is_not_an_api_call() {
    assert!(!facts().api_calls.iter().any(|c| c.function == "external"));
}

#[test]
fn imports_resolve_and_alias_misses_are_reported() {
    let f = facts();
    assert!(f
        .imports
        .contains(&("src/pages/ProfilePage.tsx".into(), "src/api/auth.ts".into())));
    assert!(f
        .imports
        .contains(&("src/api/auth.ts".into(), "src/api/client.ts".into())));
    assert!(f
        .imports
        .contains(&("src/pages/shared.ts".into(), "src/pages/cycle.ts".into())));
    assert!(f
        .problems
        .iter()
        .any(|p| p.kind == ProblemKind::UnresolvedImport && p.what.contains("@/missing/alias")));
}

#[test]
fn generic_client_calls_are_not_dropped() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("api.ts"),
        "import axios from 'axios';\n\
         const client = axios.create({ baseURL: '/api/v2' });\n\
         export async function listNotes() {\n\
         \x20   const response = await client.get<NoteResponse>('/notes/', { params: {} });\n\
         \x20   return response.data;\n\
         }\n\
         export async function counts() {\n\
         \x20   const response = await client.get<Array<{ id: number; n: number }>>(\n\
         \x20       '/notes/counts'\n\
         \x20   );\n\
         \x20   return response.data;\n\
         }\n",
    )
    .unwrap();
    let f = typescript::extract(dir.path(), &["api.ts".to_string()]);
    let paths: Vec<Option<&str>> = f.api_calls.iter().map(|c| c.path.as_deref()).collect();
    assert_eq!(
        paths,
        vec![Some("/api/v2/notes"), Some("/api/v2/notes/counts")]
    );
}

#[test]
fn bare_axios_with_host_expression_keeps_only_the_path() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("api.ts"),
        "import axios from 'axios';\n\
         export const refresh = async () => axios.post(`${getApiUrl()}/api/v2/auth/refresh`, {});\n\
         export const ping = async () => axios.get('https://example.invalid/api/ping');\n",
    )
    .unwrap();
    let f = typescript::extract(dir.path(), &["api.ts".to_string()]);
    let paths: Vec<Option<&str>> = f.api_calls.iter().map(|c| c.path.as_deref()).collect();
    assert_eq!(paths, vec![Some("/api/v2/auth/refresh"), Some("/api/ping")]);
}
