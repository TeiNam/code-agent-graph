//! 대상 해석과 영향 범위 탐색.

use crate::graph::{symbol_name, uid};
pub use crate::impact_symbols::Basis;
use crate::impact_symbols::Supplements;
use crate::index::{commit_label, problem_label};
use crate::model::{normalize_path, Confidence, DEPENDENCY_TYPES};
use crate::notes::NoteView;
use crate::registry::AppRef;
use crate::store::{flag, int, list, params, s, text, Store, Value};
use anyhow::{bail, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// 한 구역에 보여 주는 최대 줄 수.
pub const MAX_HITS_SHOWN: usize = 200;
/// 엔드포인트 대상으로 읽는 메서드. `TAURI <명령>` 은 Tauri 명령이다.
const HTTP_METHODS: [&str; 6] = [
    "GET",
    "POST",
    "PUT",
    "PATCH",
    "DELETE",
    crate::model::TAURI_METHOD,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Endpoint {
        method: String,
        path: String,
    },
    /// `repo` 는 레포 이름.
    File {
        repo: String,
        path: String,
    },
    Table(String),
    Column {
        table: String,
        column: String,
    },
    Repo(String),
    App,
    /// `name` 은 파일 안 이름(`Class.method`).
    Symbol {
        repo: String,
        path: String,
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub repo: String,
    pub label: String,
    pub name: String,
    pub file: String,
    pub line: Option<u32>,
    pub distance: u32,
    pub confidence: Confidence,
    pub column_unknown: bool,
    pub via: String,
    pub basis: Basis,
    /// 심볼이면 그 종류(`method`, `component` …), 아니면 빈 문자열.
    pub symbol_kind: String,
    /// 대상에서 여기까지 건넌 "사용" 관계의 수. 엔드포인트·API 호출을 잇는 관계는 세지 않는다.
    pub hops: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoCoverage {
    pub name: String,
    pub head_commit: String,
    pub indexed_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Coverage {
    pub repos: Vec<RepoCoverage>,
    pub stale: Vec<String>,
    pub unresolved_calls: usize,
    pub unmatched_calls: usize,
    pub unmatched_endpoints: usize,
    pub unresolved_imports: usize,
    pub parse_failures: usize,
    /// 이 조회에서 이름만 일치로 넣은 곳.
    pub name_only: usize,
    /// 이 조회에서 심볼 미상으로 넣은 파일.
    pub unknown_importers: usize,
    /// 앱 전체의 수신자 미상 호출 수.
    pub unresolved_method_calls: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImpactReport {
    pub target: String,
    pub dependents: Vec<Hit>,
    pub dependencies: Vec<Hit>,
    pub notes: Vec<NoteView>,
    pub coverage: Coverage,
}

impl Target {
    /// `impact` 에 다시 넘길 수 있는 문자열.
    pub fn display(&self) -> String {
        match self {
            Target::Endpoint { method, path } => format!("{method} {path}"),
            Target::File { repo, path } => format!("{repo}/{path}"),
            Target::Table(table) => table.clone(),
            Target::Column { table, column } => format!("{table}.{column}"),
            Target::Repo(name) => format!("repo:{name}"),
            Target::App => "app".to_string(),
            Target::Symbol { repo, path, name } => format!("{repo}/{}", symbol_name(path, name)),
        }
    }
}

// ---- 대상 해석 ----

pub fn parse_target(store: &mut Store, app: &AppRef, cwd: &Path, raw: &str) -> Result<Target> {
    let raw = raw.trim();
    if let Some((file, name)) = raw.split_once("::") {
        return symbol_target(store, app, cwd, raw, file, name);
    }
    let target = match shape_of(app, raw)? {
        Some(target) => target,
        None => match file_target(store, app, cwd, raw)? {
            Some(target) => target,
            None => match raw.split_once('.') {
                Some((table, column)) => Target::Column {
                    table: table.to_string(),
                    column: column.to_string(),
                },
                None => Target::Table(raw.to_string()),
            },
        },
    };
    // 앱·레포는 소스 파일이 없어도 대상이다(기록을 붙일 수 있어야 한다).
    let is_container = matches!(target, Target::App | Target::Repo(_));
    if !is_container && target_uids(store, app, &target)?.is_empty() {
        bail!("대상 '{raw}' 을(를) 찾지 못했습니다. search 로 이름을 확인하세요.");
    }
    Ok(target)
}

/// `파일::심볼`. 파일은 파일 대상과 같은 규칙으로 읽는다.
fn symbol_target(
    store: &mut Store,
    app: &AppRef,
    cwd: &Path,
    raw: &str,
    file: &str,
    name: &str,
) -> Result<Target> {
    let target = match file_target(store, app, cwd, file)? {
        Some(Target::File { repo, path }) => Some(Target::Symbol {
            repo,
            path,
            name: name.to_string(),
        }),
        _ => None,
    };
    match target {
        Some(target) if !target_uids(store, app, &target)?.is_empty() => Ok(target),
        _ => bail!("대상 '{raw}' 을(를) 찾지 못했습니다. search 로 이름을 확인하세요."),
    }
}

/// 모양만으로 정해지는 대상: `app`, `repo:<이름>`, `<METHOD> <경로>`.
fn shape_of(app: &AppRef, raw: &str) -> Result<Option<Target>> {
    if raw == "app" {
        return Ok(Some(Target::App));
    }
    if let Some(name) = raw.strip_prefix("repo:") {
        if !app.repos.iter().any(|repo| repo.name == name) {
            bail!("앱 {} 에 레포 '{name}' 이(가) 없습니다", app.name);
        }
        return Ok(Some(Target::Repo(name.to_string())));
    }
    if let Some((method, path)) = raw.split_once(char::is_whitespace) {
        let method = method.to_ascii_uppercase();
        if HTTP_METHODS.contains(&method.as_str()) {
            return Ok(Some(Target::Endpoint {
                method,
                path: normalize_path(path.trim()),
            }));
        }
    }
    Ok(None)
}

/// `raw` 를 파일로 읽을 수 있는 (레포 이름, 레포 기준 경로) 후보.
pub(crate) fn file_candidates(app: &AppRef, cwd: &Path, raw: &str) -> BTreeSet<(String, String)> {
    let joined = cwd.join(raw);
    let absolute = joined.canonicalize().unwrap_or(joined);
    let mut candidates = BTreeSet::new();
    for repo in &app.repos {
        if let Ok(relative) = absolute.strip_prefix(&repo.path) {
            candidates.insert((repo.name.clone(), relative.to_string_lossy().to_string()));
        }
        if let Some(rest) = raw.strip_prefix(&format!("{}/", repo.name)) {
            candidates.insert((repo.name.clone(), rest.to_string()));
        }
        candidates.insert((repo.name.clone(), raw.to_string()));
    }
    candidates
}

pub(crate) fn file_target(
    store: &mut Store,
    app: &AppRef,
    cwd: &Path,
    raw: &str,
) -> Result<Option<Target>> {
    let mut found = Vec::new();
    for (repo, path) in file_candidates(app, cwd, raw) {
        let target = Target::File { repo, path };
        if !target_uids(store, app, &target)?.is_empty() {
            found.push(target);
        }
    }
    match found.len() {
        0 => Ok(None),
        1 => Ok(found.pop()),
        _ => {
            let names: Vec<String> = found.iter().map(Target::display).collect();
            bail!("{raw} 가 여러 파일과 일치합니다: {}", names.join(", "))
        }
    }
}

pub(crate) fn repo_path(app: &AppRef, name: &str) -> String {
    app.repos
        .iter()
        .find(|repo| repo.name == name)
        .map(|repo| repo.path.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// 대상이 가리키는 노드들의 `uid`. 탐색의 시작 집합이다. 파일·심볼 대상은 자신이 맨 앞에 온다.
pub fn target_uids(store: &mut Store, app: &AppRef, target: &Target) -> Result<Vec<String>> {
    let app_uid = ("app", s(&app.uid));
    let rows = match target {
        Target::Endpoint { .. } | Target::Column { .. } => store.run(
            "MATCH (n:Extracted {app: $app, name: $name}) WHERE n.kind IN ['Endpoint', 'Column'] \
             RETURN n.uid",
            params([app_uid, ("name", s(&target.display()))]),
        )?,
        // 파일 자신과 그 파일이 정의한 모든 심볼.
        Target::File { repo, path } => {
            let file = || params([("uid", s(&uid(&repo_path(app, repo), "File", path)))]);
            let own = store.run("MATCH (n:File {uid: $uid}) RETURN n.uid", file())?;
            let defined = store.run(
                "MATCH (:File {uid: $uid})-[:DEFINES]->(n:Symbol) RETURN n.uid",
                file(),
            )?;
            [own, defined].concat()
        }
        Target::Table(table) => {
            let tables = store.run(
                "MATCH (t:Table {app: $app, name: $name}) RETURN t.uid",
                params([app_uid.clone(), ("name", s(table))]),
            )?;
            let columns = store.run(
                "MATCH (:Table {app: $app, name: $name})-[:HAS_COLUMN]->(c:Column) RETURN c.uid",
                params([app_uid, ("name", s(table))]),
            )?;
            [tables, columns].concat()
        }
        Target::Repo(name) => store.run(
            "MATCH (f:Extracted {repo: $repo}) WHERE f.kind IN ['File', 'Symbol'] RETURN f.uid",
            params([("repo", s(&repo_path(app, name)))]),
        )?,
        Target::App => store.run(
            "MATCH (f:Extracted {app: $app}) WHERE f.kind IN ['File', 'Symbol'] RETURN f.uid",
            params([app_uid]),
        )?,
        // 심볼 자신과, 클래스면 그 메서드 전부.
        Target::Symbol { repo, path, name } => {
            let repo = repo_path(app, repo);
            let own = store.run(
                "MATCH (n:Symbol {uid: $uid}) RETURN n.uid",
                params([("uid", s(&uid(&repo, "Symbol", &symbol_name(path, name))))]),
            )?;
            let methods = store.run(
                "MATCH (m:Symbol {repo: $repo, file: $file, parent: $class}) RETURN m.uid",
                params([("repo", s(&repo)), ("file", s(path)), ("class", s(name))]),
            )?;
            [own, methods].concat()
        }
    };
    Ok(rows.iter().map(|row| text(&row[0])).collect())
}

// ---- 탐색 ----

#[derive(Clone, Copy, PartialEq)]
enum Direction {
    /// 이 대상에 의존하는 쪽으로(관계를 거꾸로).
    Dependents,
    /// 이 대상이 의존하는 쪽으로.
    Dependencies,
}

/// 닿은 노드 하나.
#[derive(Clone)]
pub(crate) struct Found {
    pub(crate) uid: String,
    pub(crate) akey: String,
    pub(crate) hit: Hit,
}

/// 한 단계 넓혔을 때 새로 닿은 노드와, 거기로 온 길.
pub(crate) struct Step {
    from: String,
    from_name: String,
    rel: String,
    low: bool,
    edge_column_unknown: bool,
    /// 관계가 생긴 곳(의존하는 쪽 파일의 줄과 함수). 없으면 0 과 빈 문자열.
    edge_line: u32,
    edge_function: String,
    found: Found,
}

impl Step {
    /// 간선 없이 넣는 보충(이름만 일치·심볼 미상). 항상 확신 낮음이다.
    pub(crate) fn supplement(from: &Found, found: &Found, rel: &str, basis: Basis) -> Step {
        Step {
            from: from.uid.clone(),
            from_name: from.hit.name.clone(),
            rel: rel.to_string(),
            low: true,
            edge_column_unknown: false,
            edge_line: 0,
            edge_function: String::new(),
            found: Found {
                hit: Hit {
                    basis,
                    ..found.hit.clone()
                },
                ..found.clone()
            },
        }
    }
}

/// 노드 `b` 를 읽는 열. `found_of` 가 이 순서로 읽는다.
pub(crate) const NODE_RETURN: &str =
    "b.uid, b.kind, b.repo, b.name, b.line, b.akey, b.file, b.symbol_kind";
const EDGE_RETURN: &str =
    "a.uid, a.name, type(r), r.confidence, r.column_unknown, r.line, r.function";
/// `EDGE_RETURN` 의 열 수.
const EDGE_COLUMNS: usize = 7;

pub(crate) fn found_of(row: &[Value], repo_names: &BTreeMap<String, String>) -> Found {
    let repo_path = text(&row[2]);
    let line = int(&row[4]) as u32;
    Found {
        uid: text(&row[0]),
        akey: text(&row[5]),
        hit: Hit {
            repo: repo_names.get(&repo_path).cloned().unwrap_or(repo_path),
            label: text(&row[1]),
            name: text(&row[3]),
            file: text(&row[6]),
            line: (line > 0).then_some(line),
            distance: 0,
            confidence: Confidence::High,
            column_unknown: false,
            via: String::new(),
            basis: Basis::Linked,
            symbol_kind: text(&row[7]),
            hops: 0,
        },
    }
}

fn step_from_row(row: &[Value], repo_names: &BTreeMap<String, String>) -> Step {
    Step {
        from: text(&row[0]),
        from_name: text(&row[1]),
        rel: text(&row[2]),
        low: text(&row[3]) == "low",
        edge_column_unknown: flag(&row[4]),
        edge_line: int(&row[5]) as u32,
        edge_function: text(&row[6]),
        found: found_of(&row[EDGE_COLUMNS..], repo_names),
    }
}

/// 시작 집합의 노드들.
fn found_nodes(
    store: &mut Store,
    uids: &[String],
    repo_names: &BTreeMap<String, String>,
) -> Result<Vec<Found>> {
    let rows = store.run(
        &format!("MATCH (b:Extracted) WHERE b.uid IN $uids RETURN {NODE_RETURN}"),
        params([("uids", list(uids.iter().map(|u| s(u)).collect()))]),
    )?;
    Ok(rows.iter().map(|row| found_of(row, repo_names)).collect())
}

fn expand(
    store: &mut Store,
    frontier: &[String],
    direction: Direction,
    repo_names: &BTreeMap<String, String>,
) -> Result<Vec<Step>> {
    let pattern = match direction {
        Direction::Dependents => "(a:Extracted)<-[r]-(b:Extracted)",
        Direction::Dependencies => "(a:Extracted)-[r]->(b:Extracted)",
    };
    // 파일 단위(IMPORTS)로 닿은 파일은 어느 심볼이 걸렸는지 모른다. 그 파일의 심볼에 붙은
    // 엔드포인트·테이블·API 호출을 파일에서 바로 이어, 파일 단위 사슬이 끊기지 않게 한다.
    let (via_symbols, via_types) = match direction {
        Direction::Dependents => (
            "(a:File)-[:DEFINES]->(:Symbol)<-[r]-(b:Extracted)",
            &["HANDLED_BY"][..],
        ),
        Direction::Dependencies => (
            "(a:File)-[:DEFINES]->(:Symbol)-[r]->(b:Extracted)",
            &["READS", "WRITES", "MAKES"][..],
        ),
    };
    let mut steps = Vec::new();
    for (pattern, types) in [(pattern, &DEPENDENCY_TYPES[..]), (via_symbols, via_types)] {
        let cypher = format!(
            "MATCH {pattern} WHERE a.uid IN $uids AND type(r) IN $types \
             RETURN {EDGE_RETURN}, {NODE_RETURN}"
        );
        let rows = store.run(
            &cypher,
            params([
                ("uids", list(frontier.iter().map(|u| s(u)).collect())),
                ("types", list(types.iter().map(|t| s(t)).collect())),
            ]),
        )?;
        steps.extend(rows.iter().map(|row| step_from_row(row, repo_names)));
    }
    Ok(steps)
}

/// 컬럼 대상일 때: 그 테이블을 컬럼을 모른 채 쓰는 파일들.
fn column_unknown_users(
    store: &mut Store,
    app: &AppRef,
    table: &str,
    repo_names: &BTreeMap<String, String>,
) -> Result<Vec<Step>> {
    let cypher = format!(
        "MATCH (a:Table {{app: $app, name: $table}})<-[r]-(b:Extracted) \
         WHERE type(r) IN ['READS', 'WRITES'] AND r.column_unknown = true \
         RETURN {EDGE_RETURN}, {NODE_RETURN}"
    );
    let rows = store.run(&cypher, params([("app", s(&app.uid)), ("table", s(table))]))?;
    Ok(rows
        .iter()
        .map(|row| step_from_row(row, repo_names))
        .collect())
}

/// 지금까지 닿은 노드의 (확신 낮음, 컬럼 미상, 건넌 사용 관계 수).
type Reached = BTreeMap<String, (bool, bool, u32)>;
/// 같은 것의 다른 면을 잇는 관계(핸들러 ↔ 엔드포인트 ↔ API 호출 ↔ 호출하는 함수). 단계로 세지 않는다.
const FREE_RELATIONS: [&str; 5] = ["HANDLED_BY", "HANDLED_IN", "CALLS", "MAKES", "DECLARED_IN"];

struct Walk {
    hits: Vec<Hit>,
    akeys: Vec<String>,
}

fn walk(
    store: &mut Store,
    start: &[String],
    direction: Direction,
    repo_names: &BTreeMap<String, String>,
    extra_first: Vec<Step>,
    supplements: Option<&Supplements>,
) -> Result<Walk> {
    let mut reached: Reached = start
        .iter()
        .map(|u| (u.clone(), (false, false, 0)))
        .collect();
    let mut result = Walk {
        hits: Vec::new(),
        akeys: Vec::new(),
    };
    let mut frontier = start.to_vec();
    let mut extra = extra_first;
    let mut distance = 1u32;
    while !frontier.is_empty() || !extra.is_empty() {
        let mut steps = expand(store, &frontier, direction, repo_names)?;
        // 확실한 경로가 먼저 자리를 잡게 한다: 같은 노드에 두 경로로 닿으면 처음 것이 남는다.
        steps.sort_by_key(|step| {
            let (low, unknown, _) = reached.get(&step.from).copied().unwrap_or_default();
            (unknown || step.edge_column_unknown, low || step.low)
        });
        steps.append(&mut extra);
        frontier = Vec::new();
        for step in steps {
            let Found { uid, akey, hit } = step.found;
            if reached.contains_key(&uid) {
                continue;
            }
            let (parent_low, parent_unknown, parent_hops) =
                reached.get(&step.from).copied().unwrap_or_default();
            let low = parent_low || step.low;
            let unknown = parent_unknown || step.edge_column_unknown;
            let hops = parent_hops + u32::from(!FREE_RELATIONS.contains(&step.rel.as_str()));
            reached.insert(uid.clone(), (low, unknown, hops));
            // 의존하는 파일·심볼은 그 사용처의 줄을, 파일은 함수도 보여 준다.
            let is_user = matches!(hit.label.as_str(), "File" | "Symbol");
            let is_use_site = direction == Direction::Dependents && is_user;
            let place = match step.edge_function.as_str() {
                "" => String::new(),
                function if is_use_site && hit.label == "File" => format!(" ({function})"),
                _ => String::new(),
            };
            let line = if is_use_site && step.edge_line > 0 {
                Some(step.edge_line)
            } else {
                hit.line
            };
            let found = Found {
                uid,
                akey,
                hit: Hit {
                    distance,
                    hops,
                    line,
                    confidence: if low {
                        Confidence::Low
                    } else {
                        Confidence::High
                    },
                    column_unknown: unknown,
                    via: match direction {
                        Direction::Dependents => {
                            format!("{} → {}{place}", step.rel, step.from_name)
                        }
                        Direction::Dependencies => format!("{} ← {}", step.rel, step.from_name),
                    },
                    ..hit
                },
            };
            // 다음 단계에 함께 넣을 보충(이름만 일치·심볼 미상).
            extra.extend(supplements.into_iter().flat_map(|s| s.steps(&found)));
            frontier.push(found.uid);
            result.akeys.push(found.akey);
            result.hits.push(found.hit);
        }
        distance += 1;
    }
    Ok(result)
}

fn coverage(
    store: &mut Store,
    app: &AppRef,
    stale: Vec<String>,
    dependents: &[Hit],
    supplements: &Supplements,
) -> Result<Coverage> {
    let with = |basis: Basis| dependents.iter().filter(|hit| hit.basis == basis).count();
    let repos = store.run(
        "MATCH (:App {uid: $app})-[:HAS_REPO]->(r:Repo) \
         RETURN r.name, r.head_commit, r.indexed_at ORDER BY r.position",
        params([("app", s(&app.uid))]),
    )?;
    let problems = store.run(
        "MATCH (p:Problem {app: $app}) RETURN p.kind, count(p)",
        params([("app", s(&app.uid))]),
    )?;
    let count = |kind: &str| {
        problems
            .iter()
            .find(|row| text(&row[0]) == kind)
            .map(|row| int(&row[1]) as usize)
            .unwrap_or(0)
    };
    Ok(Coverage {
        repos: repos
            .iter()
            .map(|row| RepoCoverage {
                name: text(&row[0]),
                head_commit: text(&row[1]),
                indexed_at: int(&row[2]),
            })
            .collect(),
        stale,
        unresolved_calls: count("UnresolvedCall"),
        unmatched_calls: count("UnmatchedCall"),
        unmatched_endpoints: count("UnmatchedEndpoint"),
        unresolved_imports: count("UnresolvedImport"),
        parse_failures: count("ParseFailure"),
        name_only: with(Basis::NameOnly),
        unknown_importers: with(Basis::UnknownImporter),
        unresolved_method_calls: supplements.unresolved_method_calls,
    })
}

/// 대상에서 양방향으로 따라간 영향 범위. `stale` 은 재인덱싱하지 못한 레포 이름이다.
pub fn impact(
    store: &mut Store,
    app: &AppRef,
    target: &Target,
    stale: Vec<String>,
) -> Result<ImpactReport> {
    let repo_names: BTreeMap<String, String> = app
        .repos
        .iter()
        .map(|repo| (repo.path.to_string_lossy().to_string(), repo.name.clone()))
        .collect();
    let start = target_uids(store, app, target)?;
    let supplements = Supplements::load(store, app, &repo_names)?;
    let around_start: Vec<Step> = found_nodes(store, &start, &repo_names)?
        .iter()
        .flat_map(|found| supplements.steps(found))
        .collect();
    let unknown_users: Vec<Step> = match target {
        Target::Column { table, .. } => column_unknown_users(store, app, table, &repo_names)?
            .into_iter()
            .map(|step| Step {
                edge_column_unknown: true,
                ..step
            })
            .collect(),
        _ => Vec::new(),
    };
    let dependents = walk(
        store,
        &start,
        Direction::Dependents,
        &repo_names,
        unknown_users.into_iter().chain(around_start).collect(),
        Some(&supplements),
    )?;
    let dependencies = walk(
        store,
        &start,
        Direction::Dependencies,
        &repo_names,
        Vec::new(),
        None,
    )?;
    let akeys = [dependents.akeys, dependencies.akeys].concat();
    Ok(ImpactReport {
        target: target.display(),
        notes: crate::notes::notes_around(store, app, target, &akeys)?,
        coverage: coverage(store, app, stale, &dependents.hits, &supplements)?,
        dependents: dependents.hits,
        dependencies: dependencies.hits,
    })
}

// ---- 출력 ----

fn hit_line(hit: &Hit) -> String {
    let place = match (hit.label.as_str(), hit.line) {
        ("File" | "Symbol", Some(line)) => format!("{}:{line}", hit.name),
        ("File" | "Symbol", None) | ("ApiCall", _) => hit.name.clone(),
        (_, Some(line)) => format!("{}  {}:{line}", hit.name, hit.file),
        (_, None) => format!("{}  {}", hit.name, hit.file),
    };
    let low = if hit.confidence == Confidence::Low {
        " (확신 낮음)"
    } else {
        ""
    };
    let unknown = if hit.column_unknown {
        " (컬럼 미상)"
    } else {
        ""
    };
    let basis = match hit.basis {
        Basis::Linked => "",
        Basis::NameOnly => " (이름만 일치)",
        Basis::UnknownImporter => " (심볼 미상)",
    };
    let tag = if hit.symbol_kind.is_empty() {
        &hit.label
    } else {
        &hit.symbol_kind
    };
    format!("    {place}  [{tag}]  {}{low}{unknown}{basis}\n", hit.via)
}

fn section(title: &str, hits: &[Hit], repo_order: &[String]) -> String {
    let mut out = format!("{title}\n");
    if hits.is_empty() {
        return out + "  (없음)\n";
    }
    let position = |hit: &Hit| repo_order.iter().position(|name| *name == hit.repo);
    // 줄 수 제한에 걸리면 먼 것부터 버린다: 가까운 순으로 자른 뒤 레포별로 묶는다.
    let mut sorted: Vec<&Hit> = hits.iter().collect();
    sorted.sort_by_key(|hit| (hit.distance, position(hit), hit.name.clone()));
    let mut shown: Vec<&Hit> = sorted.iter().take(MAX_HITS_SHOWN).copied().collect();
    shown.sort_by_key(|hit| position(hit));
    let mut current_repo = "";
    for hit in shown {
        if hit.repo != current_repo {
            current_repo = &hit.repo;
            out.push_str(&format!("  {current_repo}\n"));
        }
        out.push_str(&hit_line(hit));
    }
    if sorted.len() > MAX_HITS_SHOWN {
        out.push_str(&format!("  … 외 {}개\n", sorted.len() - MAX_HITS_SHOWN));
    }
    out
}

pub(crate) fn notes_section(notes: &[NoteView]) -> String {
    if notes.is_empty() {
        return "기록\n  (없음)\n".to_string();
    }
    let lines: String = notes
        .iter()
        .map(|note| {
            format!(
                "  [{}] {} ({}, {})\n",
                note.kind,
                note.text,
                note.id,
                note.targets.join(", ")
            )
        })
        .collect();
    format!("기록\n{lines}")
}

/// 인덱싱한 커밋과 낡은 레포.
pub(crate) fn coverage_head(coverage: &Coverage) -> String {
    let mut out = "범위\n".to_string();
    for name in &coverage.stale {
        out.push_str(&format!(
            "  ⚠ 낡음: {name} — 인덱스가 현재 파일과 다릅니다. 이 레포는 직접 확인하세요.\n"
        ));
    }
    let repos: Vec<String> = coverage
        .repos
        .iter()
        .map(|repo| format!("{} @ {}", repo.name, commit_label(&repo.head_commit)))
        .collect();
    out.push_str(&format!("  {}\n", repos.join("  ")));
    out
}

pub(crate) fn coverage_section(coverage: &Coverage) -> String {
    let mut out = coverage_head(coverage);
    out.push_str(&format!(
        "  {} {} · {} {} · {} {} · {} {} · {} {}\n",
        problem_label("UnresolvedCall"),
        coverage.unresolved_calls,
        problem_label("UnmatchedCall"),
        coverage.unmatched_calls,
        problem_label("UnmatchedEndpoint"),
        coverage.unmatched_endpoints,
        problem_label("UnresolvedImport"),
        coverage.unresolved_imports,
        problem_label("ParseFailure"),
        coverage.parse_failures,
    ));
    out.push_str(&format!(
        "  이름만 일치 {} · 심볼 미상 파일 {} · 수신자 미상 호출 {}\n",
        coverage.name_only, coverage.unknown_importers, coverage.unresolved_method_calls
    ));
    out
}

pub fn render(report: &ImpactReport) -> String {
    let repo_order: Vec<String> = report
        .coverage
        .repos
        .iter()
        .map(|r| r.name.clone())
        .collect();
    [
        format!("대상: {}\n", report.target),
        section(
            "따라 확인할 곳 (이 대상에 의존)",
            &report.dependents,
            &repo_order,
        ),
        section("이 대상이 의존하는 곳", &report.dependencies, &repo_order),
        notes_section(&report.notes),
        coverage_section(&report.coverage),
    ]
    .join("\n")
}
