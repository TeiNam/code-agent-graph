//! 지문, 낡음 판정, 그래프 쓰기, 상태 조회.

use crate::extract;
use crate::extract::sql::known_tables;
use crate::graph::{build, EdgeRow, GraphRows, NodeRow, RepoInput, RepoProblem};
use crate::model::{Problem, ProblemKind, RepoFacts, Schema, DEPENDENCY_TYPES};
use crate::notes::NoteView;
use crate::registry::{git, AppRef, RepoRef};
use crate::store::{b, i, int, list, params, row, s, text, Store, Value};
use anyhow::Result;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 폴더가 없어진 레포의 지문.
const MISSING: &str = "missing";
const NODE_KINDS: [&str; 6] = ["File", "Endpoint", "ApiCall", "Table", "Column", "Symbol"];
const STRUCTURE_TYPES: [&str; 2] = ["HAS_COLUMN", "DEFINES"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexSummary {
    pub files: usize,
    pub endpoints: usize,
    pub api_calls: usize,
    pub matched_calls: usize,
    pub tables: usize,
    pub problems: usize,
    pub symbols: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoStatus {
    pub name: String,
    pub path: PathBuf,
    pub head_commit: String,
    pub indexed_at: i64,
    pub stale: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredProblem {
    pub repo: String,
    pub kind: String,
    pub file: String,
    pub line: u32,
    pub what: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub app: String,
    pub repos: Vec<RepoStatus>,
    pub problems: Vec<StoredProblem>,
    pub orphan_notes: Vec<NoteView>,
    pub symbols: usize,
    /// 수신자를 몰라 풀지 못한 메서드 호출의 이름 수(심볼마다 센 합).
    pub unresolved_method_calls: usize,
    /// 통째로 가져와 무엇을 쓰는지 풀 수 없는 import 수.
    pub opaque_imports: usize,
}

/// 소스 파일들의 (경로, 크기, 수정 시각)을 합친 지문.
pub fn fingerprint(root: &Path) -> String {
    if !root.is_dir() {
        return MISSING.to_string();
    }
    let Ok(files) = extract::walk(root) else {
        return MISSING.to_string();
    };
    let mut hasher = DefaultHasher::new();
    for file in files {
        file.hash(&mut hasher);
        if let Ok(metadata) = std::fs::metadata(root.join(&file)) {
            metadata.len().hash(&mut hasher);
            let modified = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok());
            modified.map(|d| d.as_nanos()).hash(&mut hasher);
        }
    }
    format!("{:016x}", hasher.finish())
}

/// 저장된 지문과 지금 파일이 다른 레포의 이름.
pub fn stale_repos(app: &AppRef) -> Vec<String> {
    app.repos
        .iter()
        .filter(|repo| repo.fingerprint != fingerprint(&repo.path))
        .map(|repo| repo.name.clone())
        .collect()
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn missing_repo() -> RepoFacts {
    RepoFacts {
        problems: vec![Problem {
            kind: ProblemKind::ParseFailure,
            file: String::new(),
            line: 0,
            what: "레포 폴더가 없음".to_string(),
        }],
        ..RepoFacts::default()
    }
}

/// 앱의 모든 레포를 다시 추출한다. 지문은 추출 전에 찍어, 추출 중 바뀐 파일은 다음에 낡음으로 잡힌다.
fn extract_app(app: &AppRef) -> Result<(Vec<RepoFacts>, Vec<String>)> {
    let present: Vec<&RepoRef> = app.repos.iter().filter(|r| r.path.is_dir()).collect();
    let fingerprints = app.repos.iter().map(|r| fingerprint(&r.path)).collect();
    let schemas = present
        .iter()
        .map(|repo| extract::schema_of(&repo.path))
        .collect::<Result<Vec<Schema>>>()?;
    let known = known_tables(&schemas.iter().collect::<Vec<_>>());
    let facts = app
        .repos
        .iter()
        .map(|repo| {
            if repo.path.is_dir() {
                extract::repo(&repo.path, &known)
            } else {
                Ok(missing_repo())
            }
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((facts, fingerprints))
}

/// 앱 전체를 다시 추출해 한 트랜잭션으로 교체한다.
// shortcut: 파일 하나만 바뀌어도 앱 전체를 다시 쓴다. 추출 시간이 문제가 되면 레포 단위로 좁힌다.
pub fn index_app(store: &mut Store, app: &AppRef) -> Result<IndexSummary> {
    let (facts, fingerprints) = extract_app(app)?;
    let paths: Vec<String> = app
        .repos
        .iter()
        .map(|repo| repo.path.to_string_lossy().to_string())
        .collect();
    let inputs: Vec<RepoInput> = app
        .repos
        .iter()
        .zip(&facts)
        .zip(&paths)
        .map(|((repo, facts), path)| RepoInput {
            name: &repo.name,
            path,
            project: &repo.project,
            facts,
        })
        .collect();
    let rows = build(&inputs);
    store.run(
        "CREATE INDEX extracted_uid IF NOT EXISTS FOR (n:Extracted) ON (n.uid)",
        Default::default(),
    )?;
    store.transaction(|store| {
        clear(store, &app.uid)?;
        write_nodes(store, &app.uid, &rows.nodes)?;
        write_edges(store, &rows.edges)?;
        write_problems(store, &app.uid, &rows.problems)?;
        for (repo, fingerprint) in app.repos.iter().zip(&fingerprints) {
            stamp_repo(store, repo, fingerprint)?;
        }
        Ok(())
    })?;
    Ok(summarize(&facts, &rows))
}

fn summarize(facts: &[RepoFacts], rows: &GraphRows) -> IndexSummary {
    let count = |kind: &str| rows.nodes.iter().filter(|node| node.kind == kind).count();
    IndexSummary {
        files: count("File"),
        endpoints: count("Endpoint"),
        api_calls: facts.iter().map(|f| f.api_calls.len()).sum(),
        matched_calls: rows.matched_calls,
        tables: count("Table"),
        problems: rows.problems.len(),
        symbols: count("Symbol"),
    }
}

fn clear(store: &mut Store, app: &str) -> Result<()> {
    let app_param = || params([("app", s(app))]);
    store.run(
        "MATCH (n:Extracted {app: $app}) DETACH DELETE n",
        app_param(),
    )?;
    store.run("MATCH (p:Problem {app: $app}) DELETE p", app_param())?;
    Ok(())
}

fn node_value(app: &str, node: &NodeRow) -> Value {
    let base = [
        ("uid", s(&node.uid)),
        ("akey", s(&node.akey)),
        ("repo", s(&node.repo)),
        ("app", s(app)),
        ("kind", s(node.kind)),
        ("name", s(&node.name)),
        ("file", s(&node.file)),
        ("line", i(node.line as i64)),
        ("end_line", i(node.end_line as i64)),
        ("exported", b(node.exported)),
    ];
    let extra = node.extra.iter().map(|(key, value)| (*key, s(value)));
    let pairs: std::collections::BTreeMap<String, Value> = base
        .into_iter()
        .chain(extra)
        .map(|(key, value)| (key.to_string(), value))
        .collect();
    Value::Map(std::sync::Arc::new(pairs))
}

fn write_nodes(store: &mut Store, app: &str, nodes: &[NodeRow]) -> Result<()> {
    for kind in NODE_KINDS {
        let rows: Vec<Value> = nodes
            .iter()
            .filter(|node| node.kind == kind)
            .map(|node| node_value(app, node))
            .collect();
        if rows.is_empty() {
            continue;
        }
        // 라벨은 고정 상수(NODE_KINDS)에서만 온다. 값은 모두 매개변수다.
        let cypher = format!("UNWIND $rows AS r CREATE (n:Extracted:{kind}) SET n = r");
        store.run(&cypher, params([("rows", list(rows))]))?;
    }
    Ok(())
}

fn write_edges(store: &mut Store, edges: &[EdgeRow]) -> Result<()> {
    for rel in DEPENDENCY_TYPES.iter().chain(&STRUCTURE_TYPES) {
        let rows: Vec<Value> = edges
            .iter()
            .filter(|edge| edge.rel == *rel)
            .map(|edge| {
                row([
                    ("from", s(&edge.from)),
                    ("to", s(&edge.to)),
                    ("confidence", s(edge.confidence.as_str())),
                    ("column_unknown", b(edge.column_unknown)),
                    ("function", s(&edge.function)),
                    ("line", i(edge.line as i64)),
                    ("opaque", b(edge.opaque)),
                    ("reexport_all", b(edge.reexport_all)),
                ])
            })
            .collect();
        if rows.is_empty() {
            continue;
        }
        // 관계 타입은 고정 상수에서만 온다. 값은 모두 매개변수다.
        let cypher = format!(
            "UNWIND $rows AS r \
             MATCH (a:Extracted {{uid: r.from}}) MATCH (b:Extracted {{uid: r.to}}) \
             CREATE (a)-[e:{rel}]->(b) \
             SET e.confidence = r.confidence, e.column_unknown = r.column_unknown, \
                 e.function = r.function, e.line = r.line, \
                 e.opaque = r.opaque, e.reexport_all = r.reexport_all"
        );
        store.run(&cypher, params([("rows", list(rows))]))?;
    }
    Ok(())
}

fn write_problems(store: &mut Store, app: &str, problems: &[RepoProblem]) -> Result<()> {
    if problems.is_empty() {
        return Ok(());
    }
    let rows = problems
        .iter()
        .map(|item| {
            row([
                ("app", s(app)),
                ("repo", s(&item.repo)),
                ("kind", s(item.problem.kind.as_str())),
                ("file", s(&item.problem.file)),
                ("line", i(item.problem.line as i64)),
                ("what", s(&item.problem.what)),
            ])
        })
        .collect();
    store.run(
        "UNWIND $rows AS r CREATE (p:Problem) SET p = r",
        params([("rows", list(rows))]),
    )?;
    Ok(())
}

fn stamp_repo(store: &mut Store, repo: &RepoRef, fingerprint: &str) -> Result<()> {
    let head = git(&repo.path, &["rev-parse", "HEAD"]).unwrap_or_default();
    store.run(
        "MATCH (r:Repo {uid: $uid}) \
         SET r.fingerprint = $fingerprint, r.head_commit = $head, r.indexed_at = $at",
        params([
            ("uid", s(&repo.path.to_string_lossy())),
            ("fingerprint", s(fingerprint)),
            ("head", s(&head)),
            ("at", i(now())),
        ]),
    )?;
    Ok(())
}

pub fn status(store: &mut Store, app: &AppRef) -> Result<Status> {
    let repo_rows = store.run(
        "MATCH (:App {uid: $app})-[:HAS_REPO]->(r:Repo) \
         RETURN r.name, r.uid, r.head_commit, r.indexed_at, r.fingerprint ORDER BY r.position",
        params([("app", s(&app.uid))]),
    )?;
    let problem_rows = store.run(
        "MATCH (p:Problem {app: $app}) \
         RETURN p.repo, p.kind, p.file, p.line, p.what ORDER BY p.kind, p.repo, p.file, p.line",
        params([("app", s(&app.uid))]),
    )?;
    let unresolved = store.run(
        "MATCH (n:Symbol {app: $app}) RETURN n.unresolved_calls",
        params([("app", s(&app.uid))]),
    )?;
    let opaque = store.run(
        "MATCH (:File {app: $app})-[e:IMPORTS]->(:File) WHERE e.opaque = true RETURN count(e)",
        params([("app", s(&app.uid))]),
    )?;
    Ok(Status {
        symbols: unresolved.len(),
        unresolved_method_calls: unresolved
            .iter()
            .map(|r| {
                text(&r[0])
                    .split('|')
                    .filter(|name| !name.is_empty())
                    .count()
            })
            .sum(),
        opaque_imports: opaque.first().map(|r| int(&r[0]) as usize).unwrap_or(0),
        app: app.name.clone(),
        repos: repo_rows
            .iter()
            .map(|r| {
                let path = PathBuf::from(text(&r[1]));
                RepoStatus {
                    name: text(&r[0]),
                    head_commit: text(&r[2]),
                    indexed_at: int(&r[3]),
                    stale: text(&r[4]) != fingerprint(&path),
                    path,
                }
            })
            .collect(),
        problems: problem_rows
            .iter()
            .map(|r| StoredProblem {
                repo: text(&r[0]),
                kind: text(&r[1]),
                file: text(&r[2]),
                line: int(&r[3]) as u32,
                what: text(&r[4]),
            })
            .collect(),
        orphan_notes: crate::notes::orphans(store, app)?,
    })
}

/// 문제 종류의 한국어 이름.
pub fn problem_label(kind: &str) -> &'static str {
    match kind {
        "UnresolvedCall" => "미해석 호출",
        "UnmatchedCall" => "짝 없는 호출",
        "UnmatchedEndpoint" => "짝 없는 엔드포인트",
        "UnresolvedImport" => "미해석 import",
        _ => "파싱 실패",
    }
}

pub fn commit_label(head_commit: &str) -> &str {
    if head_commit.is_empty() {
        "git 아님"
    } else {
        &head_commit[..head_commit.len().min(7)]
    }
}

pub fn render_status(status: &Status) -> String {
    let mut out = format!("앱: {}\n\n레포\n", status.app);
    for repo in &status.repos {
        let stale = if repo.stale { "  ⚠ 낡음" } else { "" };
        out.push_str(&format!(
            "  {} @ {}  {}{stale}\n",
            repo.name,
            commit_label(&repo.head_commit),
            repo.path.display()
        ));
    }
    out.push_str(&format!(
        "\n심볼 {}개 · 수신자 미상 호출 {}개 · 통째 import(심볼 미상) {}개\n",
        status.symbols, status.unresolved_method_calls, status.opaque_imports
    ));
    out.push_str(&format!("\n문제 {}개\n", status.problems.len()));
    for problem in &status.problems {
        out.push_str(&format!(
            "  [{}] {}/{}:{}  {}\n",
            problem_label(&problem.kind),
            problem.repo,
            problem.file,
            problem.line,
            problem.what
        ));
    }
    out.push_str(&format!(
        "\n대상 없는 기록 {}개\n",
        status.orphan_notes.len()
    ));
    for note in &status.orphan_notes {
        out.push_str(&format!(
            "  [{}] {} ({}, {})\n",
            note.kind,
            note.text,
            note.id,
            note.targets.join(", ")
        ));
    }
    out
}
