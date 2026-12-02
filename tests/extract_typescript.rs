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
    // 리터럴 외부 호스트는 fetch 와 같이 API 호출로 보지 않는다.
    assert_eq!(paths, vec![Some("/api/v2/auth/refresh")]);
}

fn mini(files: &[(&str, &str)]) -> RepoFacts {
    let dir = common::tree(files);
    typescript::extract(dir.path(), &walk(dir.path()).unwrap())
}

#[test]
fn unresolvable_client_call_with_a_path_is_reported() {
    let f = mini(&[(
        "a.ts",
        "class S {\n  load() { return this.http.get('/auth/me'); }\n}\n\
         export const f = (id: number) => mystery.post(`/x/${id}`);\n\
         const m = new Map(); m.get('key');\n",
    )]);
    let got: Vec<_> = f
        .api_calls
        .iter()
        .map(|c| (c.line, c.path.clone()))
        .collect();
    assert_eq!(got, [(2, None), (4, None)]);
    let reported = f
        .problems
        .iter()
        .filter(|p| p.kind == ProblemKind::UnresolvedCall)
        .count();
    assert_eq!(reported, 2, "{:?}", f.problems);
}

#[test]
fn barrel_reexport_and_anonymous_default_client_resolve() {
    let f = mini(&[
        (
            "client.ts",
            "import axios from 'axios';\nexport default axios.create({ baseURL: '/api/v2' });\n",
        ),
        ("index.ts", "export { default as api } from './client';\n"),
        (
            "use.ts",
            "import { api } from './index';\nexport const me = () => api.get('/auth/me');\n",
        ),
    ]);
    let got: Vec<_> = f.api_calls.iter().map(|c| c.path.as_deref()).collect();
    assert_eq!(got, [Some("/api/v2/auth/me")], "{:?}", f.problems);
}

#[test]
fn base_url_and_js_extension_imports_resolve_or_report() {
    let f = mini(&[
        ("src/api/client.ts", "export const a = 1;\n"),
        ("src/api/word.ts", "export default 1;\n"),
        (
            "src/pages/p.ts",
            "import { a } from 'api/client';\nimport w from '../api/word.js';\nimport z from './nope';\n\
             import q from 'api/missing';\nimport r from 'react';\nimport './p.css';\n",
        ),
    ]);
    let to: Vec<_> = f.imports.iter().map(|(_, to)| to.as_str()).collect();
    assert_eq!(to, ["src/api/client.ts", "src/api/word.ts"]);
    let lines: Vec<_> = f
        .problems
        .iter()
        .filter(|p| p.kind == ProblemKind::UnresolvedImport)
        .map(|p| p.line)
        .collect();
    assert_eq!(lines, [3, 4], "{:?}", f.problems);
}

#[test]
fn unknown_base_url_matches_by_suffix() {
    let f = mini(&[(
        "a.ts",
        "import axios from 'axios';\nconst c = axios.create({ baseURL: import.meta.env.VITE_API_URL });\n\
         export const me = () => c.get('/auth/me');\n",
    )]);
    let got: Vec<_> = f
        .api_calls
        .iter()
        .map(|c| (c.path.as_deref(), c.suffix_only))
        .collect();
    assert_eq!(got, [(Some("/auth/me"), true)]);
}
