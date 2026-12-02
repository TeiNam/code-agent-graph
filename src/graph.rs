//! 추출한 사실을 그래프에 쓸 노드·관계 행으로 바꾼다. 스토어를 모르는 순수 변환이다.

use crate::model::{
    ApiCallFact, Confidence, EndpointFact, Problem, ProblemKind, RepoFacts, SymbolFact,
};
use std::collections::{BTreeMap, BTreeSet};

/// 레포 하나와 그 추출 결과.
pub struct RepoInput<'a> {
    pub name: &'a str,
    pub path: &'a str,
    pub project: &'a str,
    pub facts: &'a RepoFacts,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeRow {
    pub kind: &'static str,
    pub uid: String,
    pub akey: String,
    pub repo: String,
    /// 사람이 읽는 이름. `uid` 의 마지막 조각과 같다.
    pub name: String,
    pub file: String,
    pub line: u32,
    /// 종류별 추가 속성.
    pub extra: Vec<(&'static str, String)>,
    /// 심볼의 끝 줄. 심볼이 아니면 0.
    pub end_line: u32,
    /// 심볼을 내보내는가. 심볼이 아니면 `false`.
    pub exported: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdgeRow {
    pub rel: &'static str,
    pub from: String,
    pub to: String,
    pub confidence: Confidence,
    pub column_unknown: bool,
    pub function: String,
    pub line: u32,
    /// `IMPORTS`: 통째로 가져와 무엇을 쓰는지 풀 수 없다.
    pub opaque: bool,
    /// `IMPORTS`: 통째로 재내보낸다(`export * from`, `from x import *`).
    pub reexport_all: bool,
}

/// 레포 이름이 붙은 문제.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoProblem {
    pub repo: String,
    pub problem: Problem,
}

#[derive(Debug, Default)]
pub struct GraphRows {
    pub nodes: Vec<NodeRow>,
    pub edges: Vec<EdgeRow>,
    pub problems: Vec<RepoProblem>,
    pub matched_calls: usize,
}

pub fn uid(repo_path: &str, kind: &str, name: &str) -> String {
    format!("{repo_path}|{kind}|{name}")
}

fn endpoint_name(endpoint: &EndpointFact) -> String {
    format!("{} {}", endpoint.method, endpoint.path)
}

fn call_name(call: &ApiCallFact) -> String {
    format!("{}:{}", call.file, call.line)
}

/// 심볼 노드의 이름: `파일::심볼`.
pub fn symbol_name(file: &str, name: &str) -> String {
    format!("{file}::{name}")
}

/// 이름마다 앞뒤에 `|` 를 붙인 한 줄(`|save|get|`). `CONTAINS '|save|'` 로 찾는다.
pub fn name_list(names: &[String]) -> String {
    if names.is_empty() {
        return String::new();
    }
    format!("|{}|", names.join("|"))
}

/// 사용처가 나가는 노드: 그 함수가 파일의 심볼이면 심볼, 아니면(모듈 수준) 파일.
fn origin(repo: &RepoInput, file: &str, function: &str) -> String {
    let is_symbol = !function.is_empty()
        && repo
            .facts
            .symbols
            .iter()
            .any(|symbol| symbol.file == file && symbol.name == function);
    if is_symbol {
        uid(repo.path, "Symbol", &symbol_name(file, function))
    } else {
        uid(repo.path, "File", file)
    }
}

struct Builder {
    rows: GraphRows,
    seen_nodes: BTreeSet<String>,
    seen_edges: BTreeSet<(String, String, &'static str)>,
}

impl Builder {
    fn node(&mut self, repo: &RepoInput, kind: &'static str, name: &str, at: (&str, u32)) {
        self.node_with(repo, kind, name, at, Vec::new());
    }

    fn node_with(
        &mut self,
        repo: &RepoInput,
        kind: &'static str,
        name: &str,
        at: (&str, u32),
        extra: Vec<(&'static str, String)>,
    ) {
        let node_uid = uid(repo.path, kind, name);
        if !self.seen_nodes.insert(node_uid.clone()) {
            return; // 같은 것이 두 번 선언됨: 처음 것을 쓴다
        }
        self.rows.nodes.push(NodeRow {
            kind,
            uid: node_uid,
            akey: format!("{}|{kind}|{name}", repo.project),
            repo: repo.path.to_string(),
            name: name.to_string(),
            file: at.0.to_string(),
            line: at.1,
            extra,
            end_line: 0,
            exported: false,
        });
    }

    fn symbol(&mut self, repo: &RepoInput, symbol: &SymbolFact) {
        let name = symbol_name(&symbol.file, &symbol.name);
        let extra = vec![
            ("symbol_kind", symbol.kind.as_str().to_string()),
            ("signature", symbol.signature.clone()),
            ("doc", symbol.doc.clone()),
            ("parent", symbol.parent.clone()),
            ("unresolved_calls", name_list(&symbol.unresolved_calls)),
        ];
        let before = self.rows.nodes.len();
        self.node_with(repo, "Symbol", &name, (&symbol.file, symbol.line), extra);
        // 같은 이름이 두 번 선언되면 처음 것만 남는다.
        if self.rows.nodes.len() == before {
            return;
        }
        if let Some(node) = self.rows.nodes.last_mut() {
            node.end_line = symbol.end_line;
            node.exported = symbol.exported;
        }
        self.edge(
            "DEFINES",
            uid(repo.path, "File", &symbol.file),
            uid(repo.path, "Symbol", &name),
        );
    }

    fn edge(&mut self, rel: &'static str, from: String, to: String) {
        self.edge_with(rel, from, to, Confidence::High, false, "", 0);
    }

    #[allow(clippy::too_many_arguments)]
    fn edge_with(
        &mut self,
        rel: &'static str,
        from: String,
        to: String,
        confidence: Confidence,
        column_unknown: bool,
        function: &str,
        line: u32,
    ) {
        if !self.seen_edges.insert((from.clone(), to.clone(), rel)) {
            return;
        }
        self.rows.edges.push(EdgeRow {
            rel,
            from,
            to,
            confidence,
            column_unknown,
            function: function.to_string(),
            line,
            opaque: false,
            reexport_all: false,
        });
    }

    fn problem(&mut self, repo: &RepoInput, problem: Problem) {
        self.rows.problems.push(RepoProblem {
            repo: repo.name.to_string(),
            problem,
        });
    }
}

/// 앱 하나의 모든 레포를 그래프 행으로 바꾼다.
pub fn build(repos: &[RepoInput]) -> GraphRows {
    let mut builder = Builder {
        rows: GraphRows::default(),
        seen_nodes: BTreeSet::new(),
        seen_edges: BTreeSet::new(),
    };
    for repo in repos {
        files_and_imports(&mut builder, repo);
        tables(&mut builder, repo);
        symbols(&mut builder, repo);
        endpoints_and_calls(&mut builder, repo);
        for problem in &repo.facts.problems {
            builder.problem(repo, problem.clone());
        }
    }
    let table_uids = table_uids(repos);
    for repo in repos {
        table_uses(&mut builder, repo, &table_uids);
    }
    match_calls(&mut builder, repos);
    builder.rows
}

fn files_and_imports(builder: &mut Builder, repo: &RepoInput) {
    for file in &repo.facts.files {
        builder.node_with(repo, "File", file, (file, 0), vec![("path", file.clone())]);
    }
    for pair in &repo.facts.imports {
        let (from, to) = pair;
        let before = builder.rows.edges.len();
        builder.edge(
            "IMPORTS",
            uid(repo.path, "File", from),
            uid(repo.path, "File", to),
        );
        if builder.rows.edges.len() == before {
            continue;
        }
        if let Some(edge) = builder.rows.edges.last_mut() {
            edge.opaque = repo.facts.opaque_imports.contains(pair);
            edge.reexport_all = repo.facts.star_reexports.contains(pair);
        }
    }
}

fn symbols(builder: &mut Builder, repo: &RepoInput) {
    for symbol in &repo.facts.symbols {
        builder.symbol(repo, symbol);
    }
    for link in &repo.facts.links {
        builder.edge_with(
            link.kind.as_str(),
            origin(repo, &link.file, &link.from),
            uid(repo.path, "Symbol", &symbol_name(&link.to_file, &link.to)),
            Confidence::High,
            false,
            "",
            link.line,
        );
    }
}

fn tables(builder: &mut Builder, repo: &RepoInput) {
    for decl in &repo.facts.schema.tables {
        let at = (decl.file.as_str(), decl.line);
        let table_uid = uid(repo.path, "Table", &decl.table);
        builder.node(repo, "Table", &decl.table, at);
        builder.edge(
            "DECLARED_IN",
            table_uid.clone(),
            uid(repo.path, "File", &decl.file),
        );
        for column in &decl.columns {
            let name = format!("{}.{}", decl.table, column.name);
            let extra = vec![
                ("table", decl.table.clone()),
                ("column", column.name.clone()),
                ("sql_type", column.sql_type.clone()),
            ];
            builder.node_with(repo, "Column", &name, at, extra);
            builder.edge(
                "HAS_COLUMN",
                table_uid.clone(),
                uid(repo.path, "Column", &name),
            );
        }
    }
}

fn endpoints_and_calls(builder: &mut Builder, repo: &RepoInput) {
    for endpoint in &repo.facts.endpoints {
        let name = endpoint_name(endpoint);
        let extra = vec![
            ("method", endpoint.method.clone()),
            ("path", endpoint.path.clone()),
            ("handler", endpoint.handler.clone()),
        ];
        builder.node_with(
            repo,
            "Endpoint",
            &name,
            (&endpoint.file, endpoint.line),
            extra,
        );
        // 핸들러 심볼을 찾으면 `HANDLED_BY` 만, 못 찾으면 `HANDLED_IN` 만(한 사실은 한 곳에서만).
        let handler = origin(repo, &endpoint.file, &endpoint.handler);
        let rel = if handler == uid(repo.path, "File", &endpoint.file) {
            "HANDLED_IN"
        } else {
            "HANDLED_BY"
        };
        builder.edge(rel, uid(repo.path, "Endpoint", &name), handler);
    }
    for call in &repo.facts.api_calls {
        let name = call_name(call);
        let extra = vec![
            ("method", call.method.clone()),
            ("path", call.path.clone().unwrap_or_default()),
            ("function", call.function.clone()),
        ];
        builder.node_with(repo, "ApiCall", &name, (&call.file, call.line), extra);
        builder.edge(
            "MAKES",
            origin(repo, &call.file, &call.function),
            uid(repo.path, "ApiCall", &name),
        );
    }
}

/// 테이블 이름 → 그 테이블을 선언한 (처음) 레포의 경로.
fn table_uids<'a>(repos: &'a [RepoInput]) -> BTreeMap<&'a str, &'a str> {
    let mut owners = BTreeMap::new();
    for repo in repos {
        for decl in &repo.facts.schema.tables {
            owners.entry(decl.table.as_str()).or_insert(repo.path);
        }
    }
    owners
}

fn table_uses(builder: &mut Builder, repo: &RepoInput, owners: &BTreeMap<&str, &str>) {
    for found in &repo.facts.table_uses {
        let Some(owner) = owners.get(found.table.as_str()) else {
            continue;
        };
        let rel = if found.write { "WRITES" } else { "READS" };
        let from = origin(repo, &found.file, &found.function);
        let targets: Vec<(String, bool)> = if found.columns.is_empty() {
            vec![(uid(owner, "Table", &found.table), true)]
        } else {
            found
                .columns
                .iter()
                .map(|column| {
                    let name = format!("{}.{column}", found.table);
                    (uid(owner, "Column", &name), false)
                })
                .collect()
        };
        for (to, column_unknown) in targets {
            builder.edge_with(
                rel,
                from.clone(),
                to,
                found.confidence,
                column_unknown,
                &found.function,
                found.line,
            );
        }
    }
}

/// FE 호출과 BE 엔드포인트를 짝짓는다. 짝이 없는 쪽은 문제로 남긴다.
fn match_calls(builder: &mut Builder, repos: &[RepoInput]) {
    let endpoints: Vec<(&RepoInput, &EndpointFact)> = repos
        .iter()
        .flat_map(|repo| repo.facts.endpoints.iter().map(move |e| (repo, e)))
        .collect();
    let mut called: BTreeSet<String> = BTreeSet::new();
    for repo in repos {
        for call in &repo.facts.api_calls {
            let Some(path) = &call.path else { continue };
            let matches: Vec<_> = endpoints
                .iter()
                .filter(|(_, endpoint)| endpoint.method == call.method)
                .filter(|(_, endpoint)| {
                    if call.suffix_only {
                        endpoint.path.ends_with(path.as_str())
                    } else {
                        endpoint.path == *path
                    }
                })
                .collect();
            if matches.is_empty() {
                builder.problem(repo, unmatched_call(call, path));
                continue;
            }
            builder.rows.matched_calls += 1;
            let confidence = if call.suffix_only {
                Confidence::Low
            } else {
                Confidence::High
            };
            for (owner, endpoint) in matches {
                let to = uid(owner.path, "Endpoint", &endpoint_name(endpoint));
                called.insert(to.clone());
                let from = uid(repo.path, "ApiCall", &call_name(call));
                builder.edge_with("CALLS", from, to, confidence, false, "", 0);
            }
        }
    }
    for (repo, endpoint) in endpoints {
        if !called.contains(&uid(repo.path, "Endpoint", &endpoint_name(endpoint))) {
            builder.problem(repo, unmatched_endpoint(endpoint));
        }
    }
}

fn unmatched_call(call: &ApiCallFact, path: &str) -> Problem {
    Problem {
        kind: ProblemKind::UnmatchedCall,
        file: call.file.clone(),
        line: call.line,
        what: format!("{} {path} 에 해당하는 엔드포인트를 찾지 못함", call.method),
    }
}

fn unmatched_endpoint(endpoint: &EndpointFact) -> Problem {
    Problem {
        kind: ProblemKind::UnmatchedEndpoint,
        file: endpoint.file.clone(),
        line: endpoint.line,
        what: format!("{} 를 부르는 호출을 찾지 못함", endpoint_name(endpoint)),
    }
}
