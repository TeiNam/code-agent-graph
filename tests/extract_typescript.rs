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

// ---- 심볼 ----

const PAGE: &str = "\
import { useMe, formatName } from '../api';
import * as wordApi from '../api/word';
import Badge from './Badge';
import type { User } from '../types';

/** 프로필 화면. */
export function ProfilePage({ id }: { id: number }) {
    const me: User = useMe(id);
    wordApi.listWords();
    return <Badge label={formatName(me)} />;
}

export const Small = () => <span />;
const helper = (x: number) => x + 1;
export const LIMIT = 10;
";

fn react_app() -> RepoFacts {
    mini(&[
        ("src/pages/ProfilePage.tsx", PAGE),
        (
            "src/api/index.ts",
            "export * from './me';\nexport { formatName } from './format';\n",
        ),
        (
            "src/api/me.ts",
            "export function useMe(id: number) { return id; }\n",
        ),
        (
            "src/api/format.ts",
            "import type { User } from '../types';\nexport const formatName = (u: User) => u.name;\n",
        ),
        (
            "src/api/word.ts",
            "export async function listWords() { return []; }\n",
        ),
        (
            "src/pages/Badge.tsx",
            "export default function Badge(props: { label: string }) { return <b>{props.label}</b>; }\n",
        ),
        ("src/types.ts", "export interface User { name: string }\n"),
    ])
}

/// `파일::심볼` 에서 나가는 관계의 대상, 정렬.
fn link_lines(f: &RepoFacts, kind: &str, from: &str) -> Vec<String> {
    let mut found: Vec<String> = f
        .links
        .iter()
        .filter(|l| l.kind.as_str() == kind && format!("{}::{}", l.file, l.from) == from)
        .map(|l| format!("{}::{}", l.to_file, l.to))
        .collect();
    found.sort();
    found
}

#[test]
fn react_symbols_are_classified() {
    let f = react_app();
    let got: Vec<_> = f
        .symbols
        .iter()
        .filter(|s| s.file == "src/pages/ProfilePage.tsx")
        .map(|s| (s.name.as_str(), s.kind.as_str(), s.exported))
        .collect();
    assert_eq!(
        got,
        [
            ("ProfilePage", "component", true),
            ("Small", "component", true),
            ("helper", "function", false),
            ("LIMIT", "constant", true)
        ]
    );
    let page = f.symbols.iter().find(|s| s.name == "ProfilePage").unwrap();
    assert_eq!(
        (page.signature.as_str(), page.doc.as_str()),
        (
            "function ProfilePage({ id }: { id: number })",
            "프로필 화면."
        )
    );
    let small = f.symbols.iter().find(|s| s.name == "Small").unwrap();
    assert_eq!(small.signature, "const Small = ()");
}

#[test]
fn ts_references_follow_barrels_namespaces_jsx_and_types() {
    let f = react_app();
    assert_eq!(
        link_lines(&f, "USES", "src/pages/ProfilePage.tsx::ProfilePage"),
        [
            "src/api/format.ts::formatName",
            "src/api/me.ts::useMe",
            "src/api/word.ts::listWords",
            "src/pages/Badge.tsx::Badge",
            "src/types.ts::User"
        ]
    );
    assert_eq!(
        f.star_reexports,
        [("src/api/index.ts".to_string(), "src/api/me.ts".to_string())]
    );
    let kinds: Vec<_> = ["useMe", "User", "Badge"]
        .iter()
        .map(|n| {
            f.symbols
                .iter()
                .find(|s| s.name == *n)
                .unwrap()
                .kind
                .as_str()
        })
        .collect();
    assert_eq!(kinds, ["hook", "interface", "component"]);
    assert!(f.opaque_imports.is_empty(), "{:?}", f.opaque_imports);
}

#[test]
fn ts_classes_resolve_this_typed_receivers_and_record_unknown_calls() {
    let f = mini(&[
        (
            "a.ts",
            "export class Base { ping() {} }\nexport class Repo { save(x: number) {} }\n",
        ),
        (
            "b.ts",
            "import { Repo, Base } from './a';\nexport class Svc extends Base {\n  constructor(private repo: Repo) { super(); }\n  run(other: any) {\n    this.repo.save(1);\n    this.log();\n    this.ping();\n    new Repo().save(2);\n    other.flush();\n  }\n  private log() {}\n  ping() {}\n}\n",
        ),
    ]);
    assert_eq!(
        link_lines(&f, "USES", "b.ts::Svc.run"),
        [
            "a.ts::Repo",
            "a.ts::Repo.save",
            "b.ts::Svc.log",
            "b.ts::Svc.ping"
        ]
    );
    assert_eq!(link_lines(&f, "EXTENDS", "b.ts::Svc"), ["a.ts::Base"]);
    assert_eq!(
        link_lines(&f, "OVERRIDES", "b.ts::Svc.ping"),
        ["a.ts::Base.ping"]
    );
    let symbol = |name: &str| f.symbols.iter().find(|s| s.name == name).unwrap();
    assert_eq!(symbol("Svc.run").unresolved_calls, ["flush"]);
    assert_eq!(
        (
            symbol("Svc.run").signature.as_str(),
            symbol("Svc.run").parent.as_str()
        ),
        ("run(other: any)", "Svc")
    );
    assert!(symbol("Svc.ping").exported && !symbol("Svc.log").exported);
}

#[test]
fn overload_declarations_yield_one_symbol_and_namespace_misuse_is_opaque() {
    let f = mini(&[
        (
            "a.ts",
            "export function f(x: string): string;\nexport function f(x: number): number;\nexport function f(x: any) { return x; }\n",
        ),
        (
            "b.ts",
            "import * as a from './a';\nexport const g = () => register(a);\n",
        ),
        ("c.ts", "export const load = () => import('./a');\n"),
    ]);
    assert_eq!(f.symbols.iter().filter(|s| s.name == "f").count(), 1);
    assert_eq!(
        f.opaque_imports,
        [
            ("b.ts".to_string(), "a.ts".to_string()),
            ("c.ts".to_string(), "a.ts".to_string())
        ]
    );
}

#[test]
fn api_calls_name_their_symbol() {
    let f = mini(&[(
        "a.ts",
        "import axios from 'axios';\nexport class Api {\n  me() { return axios.get('/api/me'); }\n}\nexport const api = { list: () => axios.get('/api/list') };\n",
    )]);
    let who: Vec<_> = f.api_calls.iter().map(|c| c.function.as_str()).collect();
    assert_eq!(who, ["Api.me", "api"]);
}

#[test]
fn broken_ts_file_still_yields_its_readable_symbols() {
    let f = mini(&[(
        "a.ts",
        "export function ok() { return 1; }\n\nexport function broken( { \n\nexport function alsoOk() { return 2; }\n",
    )]);
    let names: Vec<_> = f.symbols.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"ok"), "{names:?}");
    assert!(f.problems.iter().any(|p| p.what.contains("문법 오류")));
}

#[test]
fn ts_receiver_types_do_not_leak_between_functions() {
    let f = mini(&[
        ("a.ts", "export class AuthService { getMe() {} }\n"),
        (
            "leak.ts",
            "import { AuthService } from './a';\nexport function one(s: AuthService) { s.getMe(); }\nexport function two(s: any) { s.getMe(); }\n",
        ),
    ]);
    assert_eq!(
        link_lines(&f, "USES", "leak.ts::one"),
        ["a.ts::AuthService", "a.ts::AuthService.getMe"]
    );
    assert!(link_lines(&f, "USES", "leak.ts::two").is_empty());
    let two = f.symbols.iter().find(|s| s.name == "two").unwrap();
    assert_eq!(two.unresolved_calls, ["getMe"]);
}

#[test]
fn object_of_methods_over_a_fetch_wrapper_is_a_client() {
    let dir = common::tree(&[
        (
            "src/api/client.ts",
            "async function request<T>(path: string, init?: RequestInit): Promise<T> {\n\
             const res = await fetch(`/api${path}`, { credentials: 'include', ...init });\n\
             return res.json();\n}\n\n\
             export const api = {\n\
             get: <T>(path: string) => request<T>(path),\n\
             post: <T>(path: string, body: unknown) =>\n\
             request<T>(path, { method: 'POST', body: JSON.stringify(body) }),\n\
             delete: (path: string) => request<void>(path, { method: 'DELETE' }),\n};\n\
             export const other = { get: (key: string) => lookup(key) };\n",
        ),
        (
            "src/features/episodes.ts",
            "import { api } from '../api/client';\nimport { other } from '../api/client';\n\n\
             export function listEpisodes(workId: string) {\n\
             return api.get<Episode[]>(`/works/${workId}/episodes`);\n}\n\
             export function removeEpisode(id: string) {\n    return api.delete(`/episodes/${id}`);\n}\n\
             export function cached() {\n    return other.get('plain-key');\n}\n",
        ),
    ]);
    let f = typescript::extract(dir.path(), &walk(dir.path()).unwrap());
    let call = |func: &str| f.api_calls.iter().find(|c| c.function == func).cloned();
    let list = call("listEpisodes").expect("래퍼를 거친 호출");
    assert_eq!(
        (list.method.as_str(), list.path.as_deref(), list.suffix_only),
        ("GET", Some("/api/works/{}/episodes"), false)
    );
    let remove = call("removeEpisode").unwrap();
    assert_eq!(
        (remove.method.as_str(), remove.path.as_deref()),
        ("DELETE", Some("/api/episodes/{}"))
    );
    // fetch 래퍼를 부르지 않는 객체는 클라이언트가 아니다.
    assert!(call("cached").is_none());
    // 래퍼 안의 fetch 자체는 호출 한 건으로 세지 않는다.
    assert!(call("request").is_none(), "{:?}", f.api_calls);
}

#[test]
fn other_fetch_inside_a_wrapper_is_still_a_call() {
    let dir = common::tree(&[(
        "src/api/client.ts",
        "async function request(path: string) {\n\
         await fetch('/health');\n\
         return fetch(`/api${path}`);\n}\n\
         export const api = { get: (path: string) => request(path) };\n",
    )]);
    let f = typescript::extract(dir.path(), &walk(dir.path()).unwrap());
    let paths: Vec<_> = f
        .api_calls
        .iter()
        .filter_map(|c| c.path.as_deref())
        .collect();
    assert_eq!(paths, ["/health"]);
}

#[test]
fn tauri_invoke_is_a_call_to_the_command() {
    let dir = common::tree(&[(
        "src/lib/api.ts",
        "import { invoke } from \"@tauri-apps/api/core\";\n\
         export const settingsGet = () => invoke<Settings>(\"settings_get\");\n\
         export const secretSet = (account: string, value: string) =>\n\
         invoke<void>(\"secret_set\", { account, value });\n\
         export const dynamic = (name: string) => invoke(name);\n",
    )]);
    let f = typescript::extract(dir.path(), &walk(dir.path()).unwrap());
    let got: Vec<_> = f
        .api_calls
        .iter()
        .map(|c| (c.method.as_str(), c.path.as_deref(), c.function.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("TAURI", Some("settings_get"), "settingsGet"),
            ("TAURI", Some("secret_set"), "secretSet"),
        ]
    );
}
