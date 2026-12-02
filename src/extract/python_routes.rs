//! FastAPI 라우터 접두를 파일을 넘어 이어 붙여 엔드포인트 경로를 만든다.

use super::python::{route_problem, Binding, PyFile};
use crate::model::{normalize_path, EndpointFact, Problem};
use std::collections::HashMap;

/// 이름·접두 사슬을 따라가는 한도. 순환 import 에서 멈추기 위한 값이다.
const MAX_RESOLVE_DEPTH: usize = 8;

/// `P.include_router(C, prefix="…")` 한 번.
#[derive(Debug, Clone)]
pub(super) struct Include {
    pub parent: String,
    pub child: String,
    pub prefix: String,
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
    let routers = Routers::new(parsed);
    let mut found = Vec::new();
    let mut problems = Vec::new();
    for file in parsed {
        for route in &file.routes {
            let Some(path) = &route.path else {
                problems.push(route_problem(&file.path, route));
                continue;
            };
            let prefix = routers
                .resolve(&file.path, &route.router, 0)
                .map(|key| routers.full_prefix(&key, 0))
                .unwrap_or_default();
            found.push(EndpointFact {
                method: route.method.clone(),
                path: normalize_path(&format!("{prefix}{path}")),
                handler: route.handler.clone(),
                file: file.path.clone(),
                line: route.line,
            });
        }
    }
    (found, problems)
}

impl<'a> Routers<'a> {
    fn new(parsed: &'a [PyFile]) -> Routers<'a> {
        let files: HashMap<&str, &PyFile> = parsed.iter().map(|f| (f.path.as_str(), f)).collect();
        let unlinked = Routers {
            files,
            links: Vec::new(),
        };
        let links = parsed
            .iter()
            .flat_map(|file| file.includes.iter().map(move |include| (file, include)))
            .filter_map(|(file, include)| {
                let child = unlinked.resolve(&file.path, &include.child, 0)?;
                let parent = unlinked.resolve(&file.path, &include.parent, 0);
                Some((parent, child, include.prefix.clone()))
            })
            .collect();
        Routers { links, ..unlinked }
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
                Binding::Symbol { .. } => None,
            };
        }
        if current.routers.iter().any(|(name, _)| name == expression) {
            return Some((file.to_string(), expression.to_string()));
        }
        match current.bindings.get(expression)? {
            Binding::Symbol { file, name } => self.resolve(file, name, depth + 1),
            Binding::Module { .. } => None,
        }
    }

    /// 부모들의 접두 + 포함 접두 + 자기 접두.
    fn full_prefix(&self, key: &RouterKey, depth: usize) -> String {
        let own = self
            .files
            .get(key.0.as_str())
            .and_then(|file| file.routers.iter().find(|(name, _)| *name == key.1))
            .map(|(_, prefix)| prefix.clone())
            .unwrap_or_default();
        if depth > MAX_RESOLVE_DEPTH {
            return own;
        }
        let Some((parent, _, include_prefix)) =
            self.links.iter().find(|(_, child, _)| child == key)
        else {
            return own;
        };
        let parent_prefix = parent
            .as_ref()
            .map(|parent| self.full_prefix(parent, depth + 1))
            .unwrap_or_default();
        format!("{parent_prefix}{include_prefix}{own}")
    }
}
