//! FastAPI 라우터 접두를 파일을 넘어 이어 붙여 엔드포인트 경로를 만든다.

use super::python::{route_problem, PyFile};
use super::resolve::Binding;
use crate::model::{normalize_path, EndpointFact, Problem, ProblemKind};
use std::collections::HashMap;

/// 이름·접두 사슬을 따라가는 한도. 순환 import 에서 멈추기 위한 값이다.
const MAX_RESOLVE_DEPTH: usize = 8;

/// `P.include_router(C, prefix="…")` 한 번.
#[derive(Debug, Clone)]
pub(super) struct Include {
    pub parent: String,
    pub child: String,
    pub prefix: String,
    pub line: u32,
}

/// 데코레이터 하나.
#[derive(Debug, Clone)]
pub(super) struct Route {
    pub router: String,
    pub method: String,
    /// `None` 이면 경로 인자가 문자열 리터럴이 아니다.
    pub path: Option<String>,
    pub handler: String,
    pub line: u32,
}

/// (파일, 변수 이름)
type RouterKey = (String, String);

struct Routers<'a> {
    files: HashMap<&'a str, &'a PyFile>,
    /// (부모, 자식, 포함 접두). 부모가 `None` 이면 라우터가 아니다(예: `FastAPI()`).
    links: Vec<(Option<RouterKey>, RouterKey, String)>,
}

pub(super) fn endpoints(parsed: &[PyFile]) -> (Vec<EndpointFact>, Vec<Problem>) {
    let (routers, mut problems) = Routers::new(parsed);
    let mut found = Vec::new();
    for file in parsed {
        for route in &file.routes {
            let Some(path) = &route.path else {
                problems.push(route_problem(&file.path, route));
                continue;
            };
            let prefixes = routers
                .resolve(&file.path, &route.router, 0)
                .map(|key| routers.full_prefixes(&key, 0))
                .unwrap_or_else(|| vec![String::new()]);
            // 여러 부모에 포함된 라우터는 마운트마다 엔드포인트가 하나씩 생긴다.
            found.extend(prefixes.iter().map(|prefix| EndpointFact {
                method: route.method.clone(),
                path: normalize_path(&format!("{prefix}{path}")),
                handler: route.handler.clone(),
                file: file.path.clone(),
                line: route.line,
            }));
        }
    }
    (found, problems)
}

impl<'a> Routers<'a> {
    /// 포함 관계를 잇는다. 대상 라우터를 풀지 못한 `include_router` 는 `Problem` 으로 돌려준다.
    fn new(parsed: &'a [PyFile]) -> (Routers<'a>, Vec<Problem>) {
        let files: HashMap<&str, &PyFile> = parsed.iter().map(|f| (f.path.as_str(), f)).collect();
        let unlinked = Routers {
            files,
            links: Vec::new(),
        };
        let mut links = Vec::new();
        let mut problems = Vec::new();
        for file in parsed {
            for include in &file.includes {
                match unlinked.resolve(&file.path, &include.child, 0) {
                    Some(child) => {
                        let parent = unlinked.resolve(&file.path, &include.parent, 0);
                        links.push((parent, child, include.prefix.clone()));
                    }
                    None => problems.push(Problem {
                        kind: ProblemKind::ParseFailure,
                        file: file.path.clone(),
                        line: include.line,
                        what: format!("include_router 대상을 풀지 못함: {}", include.child),
                    }),
                }
            }
        }
        (Routers { links, ..unlinked }, problems)
    }

    /// 식(`router`, `mod.router`)이 가리키는 라우터 변수.
    fn resolve(&self, file: &str, expression: &str, depth: usize) -> Option<RouterKey> {
        if depth > MAX_RESOLVE_DEPTH {
            return None;
        }
        let current = self.files.get(file)?;
        if let Some((module, name)) = expression.split_once('.') {
            return match current.bindings.get(module)? {
                Binding::Module { file } => self.resolve(file, name, depth + 1),
                Binding::Symbol { .. } | Binding::Default { .. } => None,
            };
        }
        if current.routers.iter().any(|(name, _)| name == expression) {
            return Some((file.to_string(), expression.to_string()));
        }
        match current.bindings.get(expression)? {
            Binding::Symbol { file, name } => self.resolve(file, name, depth + 1),
            Binding::Module { .. } | Binding::Default { .. } => None,
        }
    }

    /// 마운트마다의 (부모들의 접두 + 포함 접두 + 자기 접두).
    fn full_prefixes(&self, key: &RouterKey, depth: usize) -> Vec<String> {
        let own = self
            .files
            .get(key.0.as_str())
            .and_then(|file| file.routers.iter().find(|(name, _)| *name == key.1))
            .map(|(_, prefix)| prefix.clone())
            .unwrap_or_default();
        let links: Vec<_> = self
            .links
            .iter()
            .filter(|(_, child, _)| child == key)
            .collect();
        if depth > MAX_RESOLVE_DEPTH || links.is_empty() {
            return vec![own];
        }
        let mut prefixes: Vec<String> = links
            .into_iter()
            .flat_map(|(parent, _, include_prefix)| {
                let parents = match parent {
                    Some(parent) => self.full_prefixes(parent, depth + 1),
                    None => vec![String::new()],
                };
                let own = &own;
                parents
                    .into_iter()
                    .map(move |parent| format!("{parent}{include_prefix}{own}"))
            })
            .collect();
        prefixes.sort();
        prefixes.dedup();
        prefixes
    }
}
