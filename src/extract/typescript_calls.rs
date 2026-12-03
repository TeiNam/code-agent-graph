//! 파일들에서 모은 호출을 클라이언트의 baseURL 과 이어 `ApiCallFact` 로 만든다.

use super::typescript::{Imported, TsFile};
use crate::model::{normalize_path, ApiCallFact, Problem, ProblemKind};
use std::collections::HashMap;

/// import 사슬을 따라가는 한도. 순환 import 에서 멈추기 위한 값이다.
const MAX_RESOLVE_DEPTH: usize = 8;

#[derive(Debug, Clone)]
pub(super) enum Callee {
    /// `X.get(...)` 의 X. 클라이언트인지는 나중에 푼다.
    Client(String),
    Fetch,
    /// Tauri 의 `invoke("명령")`.
    Invoke,
}

#[derive(Debug, Clone)]
pub(super) enum Argument {
    /// 문자열·템플릿 리터럴의 내용.
    Literal(String),
    Other,
}

#[derive(Debug, Clone)]
pub(super) struct RawCall {
    pub callee: Callee,
    pub method: String,
    pub argument: Argument,
    pub function: String,
    pub line: u32,
}

/// 해석한 경로. `None` 이면 미해석.
struct Resolved {
    path: Option<String>,
    suffix_only: bool,
}

pub(super) fn api_calls(parsed: &[TsFile]) -> (Vec<ApiCallFact>, Vec<Problem>) {
    let files: HashMap<&str, &TsFile> = parsed.iter().map(|f| (f.path.as_str(), f)).collect();
    let mut calls = Vec::new();
    let mut problems = Vec::new();
    for file in parsed {
        for raw in &file.calls {
            let Some(resolved) = resolve_call(&files, file, raw) else {
                continue;
            };
            if resolved.path.is_none() {
                problems.push(Problem {
                    kind: ProblemKind::UnresolvedCall,
                    file: file.path.clone(),
                    line: raw.line,
                    what: format!(
                        "{} 호출의 경로를 해석하지 못함 ({})",
                        raw.method, raw.function
                    ),
                });
            }
            calls.push(ApiCallFact {
                method: raw.method.clone(),
                path: resolved.path.map(|path| normalize_path(&path)),
                suffix_only: resolved.suffix_only,
                function: raw.function.clone(),
                file: file.path.clone(),
                line: raw.line,
            });
        }
    }
    (calls, problems)
}

/// API 호출이 아니면 `None`.
fn resolve_call(files: &HashMap<&str, &TsFile>, file: &TsFile, raw: &RawCall) -> Option<Resolved> {
    let unresolved = Resolved {
        path: None,
        suffix_only: false,
    };
    match (&raw.callee, &raw.argument) {
        (Callee::Client(object), argument) => {
            let full = |path: String| Resolved {
                path: Some(path),
                suffix_only: false,
            };
            match (client_prefix(files, &file.path, object, 0), argument) {
                // 클라이언트인지 알 수 없어도 경로처럼 생긴 인자면 놓친 호출일 수 있다.
                (None, Argument::Literal(path)) if looks_like_path(path) => Some(unresolved),
                (None, _) => None,
                (Some(_), Argument::Other) => Some(unresolved),
                // baseURL 을 모르면 경로의 끝부분만 안다.
                (Some(None), Argument::Literal(path)) => Some(Resolved {
                    path: Some(path.clone()),
                    suffix_only: true,
                }),
                // baseURL 없는 호출(`axios.post(`${host}/api/…`)`)은 인자가 호스트까지 담는다.
                (Some(Some(prefix)), Argument::Literal(url)) if prefix.is_empty() => {
                    (!is_external(url)).then(|| full(base_path(url)))
                }
                (Some(Some(prefix)), Argument::Literal(path)) => {
                    Some(full(format!("{prefix}{path}")))
                }
            }
        }
        // 명령 이름이 리터럴이 아닌 `invoke(name)` 은 어느 명령인지 알 수 없다. 호출로 세지 않는다.
        (Callee::Invoke, Argument::Other) => None,
        (Callee::Invoke, Argument::Literal(command)) => Some(Resolved {
            path: Some(command.clone()),
            suffix_only: false,
        }),
        (Callee::Fetch, Argument::Other) => Some(unresolved),
        (Callee::Fetch, Argument::Literal(url)) => fetch_url(files, file, url),
    }
}

fn looks_like_path(argument: &str) -> bool {
    argument.starts_with('/') || argument.starts_with("${")
}

/// 리터럴 호스트로 가는 호출. 자기 백엔드가 아니라고 본다.
fn is_external(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

fn fetch_url(files: &HashMap<&str, &TsFile>, file: &TsFile, url: &str) -> Option<Resolved> {
    if is_external(url) {
        return None;
    }
    if url.starts_with('/') {
        return Some(Resolved {
            path: Some(url.to_string()),
            suffix_only: false,
        });
    }
    let Some((variable, rest)) = leading_substitution(url) else {
        return Some(Resolved {
            path: None,
            suffix_only: false,
        });
    };
    let prefix = file
        .uri_vars
        .get(variable)
        .and_then(|client| client_prefix(files, &file.path, client, 0))
        .flatten();
    Some(match prefix {
        Some(prefix) => Resolved {
            path: Some(format!("{prefix}{rest}")),
            suffix_only: false,
        },
        None if rest.starts_with('/') => Resolved {
            path: Some(rest.to_string()),
            suffix_only: true,
        },
        None => Resolved {
            path: None,
            suffix_only: false,
        },
    })
}

/// 맨 앞의 `${…}` 안쪽과 그 뒤 나머지.
fn leading_substitution(text: &str) -> Option<(&str, &str)> {
    let inner = text.strip_prefix("${")?;
    let mut depth = 1usize;
    for (index, ch) in inner.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((inner[..index].trim(), &inner[index + 1..]));
                }
            }
            _ => {}
        }
    }
    None
}

/// baseURL 에서 호스트 부분(맨 앞 `${…}` 또는 `scheme://host`)을 버린 경로 접두.
fn base_path(base: &str) -> String {
    let without_host = match leading_substitution(base) {
        Some((_, rest)) => rest,
        None => match base.split_once("://") {
            Some((_, after)) => after.find('/').map(|i| &after[i..]).unwrap_or(""),
            None => base,
        },
    };
    without_host.trim_end_matches('/').to_string()
}

/// 식별자가 axios 클라이언트면 그 경로 접두. baseURL 이 리터럴이 아니면 안쪽이 `None`.
fn client_prefix(
    files: &HashMap<&str, &TsFile>,
    file: &str,
    name: &str,
    depth: usize,
) -> Option<Option<String>> {
    if name == "axios" {
        return Some(Some(String::new()));
    }
    if depth > MAX_RESOLVE_DEPTH {
        return None;
    }
    let current = files.get(file)?;
    if let Some((_, base)) = current.clients.iter().find(|(local, _)| local == name) {
        return Some(base.as_deref().map(base_path));
    }
    let (source, imported) = current.bindings.get(name)?;
    let original = match imported {
        Imported::Named(original) => original.clone(),
        Imported::Default => files.get(source.as_str())?.default_export.clone()?,
    };
    client_prefix(files, source, &original, depth + 1)
}
