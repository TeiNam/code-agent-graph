//! 기록·삭제·검색.
//!
//! 기록은 노드가 아니라 안정 키(`Anchor.key` = `프로젝트|종류|이름`)에 붙는다.
//! 그래서 재인덱싱에 지워지지 않고, 같은 프로젝트의 다른 체크아웃에서도 보인다.

use crate::impact::{target_uids, Target};
use crate::registry::{app_akey, repo_akey, AppRef};
use crate::store::{i, int, list, params, s, text, Store, Value};
use anyhow::{bail, Result};
use std::collections::hash_map::DefaultHasher;
use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

/// 검색 결과 최대 개수.
pub const SEARCH_LIMIT: usize = 50;
const NOTE_ID_LENGTH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    Rule,
    Pitfall,
    Review,
    Summary,
}

impl NoteKind {
    pub fn as_str(self) -> &'static str {
        match self {
            NoteKind::Rule => "rule",
            NoteKind::Pitfall => "pitfall",
            NoteKind::Review => "review",
            NoteKind::Summary => "summary",
        }
    }
}

impl FromStr for NoteKind {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<NoteKind> {
        match value {
            "rule" => Ok(NoteKind::Rule),
            "pitfall" => Ok(NoteKind::Pitfall),
            "review" => Ok(NoteKind::Review),
            "summary" => Ok(NoteKind::Summary),
            _ => bail!("kind 는 rule, pitfall, review, summary 중 하나입니다"),
        }
    }
}

/// 조회 결과로 보여 주는 기록.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteView {
    pub id: String,
    pub kind: String,
    pub text: String,
    pub targets: Vec<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub label: String,
    pub repo: String,
    pub name: String,
    /// `impact` 에 그대로 넘길 수 있는 문자열.
    pub target: String,
}

fn strings(values: &[String]) -> Value {
    list(values.iter().map(|value| s(value)).collect())
}

fn akeys_of(store: &mut Store, uids: &[String]) -> Result<Vec<String>> {
    let rows = store.run(
        "MATCH (n:Extracted) WHERE n.uid IN $uids RETURN DISTINCT n.akey",
        params([("uids", strings(uids))]),
    )?;
    Ok(rows.iter().map(|row| text(&row[0])).collect())
}

/// 대상의 안정 키. 테이블은 테이블 하나의 키만 준다(컬럼으로 넓히지 않는다).
pub fn anchor_keys(store: &mut Store, app: &AppRef, target: &Target) -> Result<Vec<String>> {
    match target {
        Target::App => Ok(vec![app_akey(&app.name)]),
        Target::Repo(name) => Ok(app
            .repos
            .iter()
            .filter(|repo| repo.name == *name)
            .map(|repo| repo_akey(&repo.project))
            .collect()),
        Target::Table(table) => {
            let rows = store.run(
                "MATCH (t:Table {app: $app, name: $name}) RETURN t.akey",
                params([("app", s(&app.uid)), ("name", s(table))]),
            )?;
            Ok(rows.iter().map(|row| text(&row[0])).collect())
        }
        Target::Endpoint { .. } | Target::Column { .. } => {
            let uids = target_uids(store, app, target)?;
            akeys_of(store, &uids)
        }
        // 파일·심볼은 자신에게만 붙는다(탐색의 시작 집합은 그 안의 심볼·메서드까지 넓다).
        Target::File { .. } | Target::Symbol { .. } => {
            let own: Vec<String> = target_uids(store, app, target)?
                .into_iter()
                .take(1)
                .collect();
            akeys_of(store, &own)
        }
    }
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn new_id(text: &str, nanos: u128) -> String {
    let mut hasher = DefaultHasher::new();
    (text, nanos).hash(&mut hasher);
    let hex = format!("{:016x}", hasher.finish());
    hex[..NOTE_ID_LENGTH].to_string()
}

/// 대상들에 기록을 붙인다. 돌려주는 값은 기록 `id`.
pub fn add_note(
    store: &mut Store,
    app: &AppRef,
    targets: &[Target],
    text: &str,
    kind: NoteKind,
) -> Result<String> {
    if text.trim().is_empty() {
        bail!("기록 내용이 비어 있습니다");
    }
    let mut keys = BTreeSet::new();
    for target in targets {
        keys.extend(anchor_keys(store, app, target)?);
    }
    if keys.is_empty() {
        bail!("기록을 붙일 대상이 없습니다");
    }
    let nanos = now_nanos();
    let id = new_id(text, nanos);
    store.transaction(|store| {
        store.run(
            "CREATE (:Note {id: $id, kind: $kind, text: $text, created_at: $at})",
            params([
                ("id", s(&id)),
                ("kind", s(kind.as_str())),
                ("text", s(text)),
                ("at", i((nanos / 1_000_000_000) as i64)),
            ]),
        )?;
        for key in &keys {
            store.run(
                "MATCH (n:Note {id: $id}) MERGE (a:Anchor {key: $key}) MERGE (n)-[:ABOUT]->(a)",
                params([("id", s(&id)), ("key", s(key))]),
            )?;
        }
        Ok(())
    })?;
    Ok(id)
}

/// 기록을 지운다. 그런 `id` 가 없으면 `false`.
pub fn forget(store: &mut Store, id: &str) -> Result<bool> {
    let found = store.run(
        "MATCH (n:Note {id: $id}) RETURN count(n)",
        params([("id", s(id))]),
    )?;
    if found.first().map(|row| int(&row[0])).unwrap_or(0) == 0 {
        return Ok(false);
    }
    store.transaction(|store| {
        store.run(
            "MATCH (n:Note {id: $id}) DETACH DELETE n",
            params([("id", s(id))]),
        )?;
        store.run(
            "MATCH (a:Anchor) OPTIONAL MATCH (a)<-[:ABOUT]-(n:Note) \
             WITH a, count(n) AS notes WHERE notes = 0 DELETE a",
            Default::default(),
        )?;
        Ok(())
    })?;
    Ok(true)
}

/// 안정 키에서 사람이 읽을 대상 이름.
fn key_label(key: &str) -> String {
    let mut parts = key.splitn(3, '|');
    let (_, kind, name) = (parts.next(), parts.next(), parts.next());
    match (kind, name) {
        (Some("App"), _) => "app".to_string(),
        (Some("Repo"), _) => "repo".to_string(),
        (_, Some(name)) => name.to_string(),
        _ => key.to_string(),
    }
}

/// 파일과 그 파일이 정의한 심볼에 붙은 기록.
pub(crate) fn notes_in_file(
    store: &mut Store,
    app: &AppRef,
    file: &Target,
) -> Result<Vec<NoteView>> {
    let uids = target_uids(store, app, file)?;
    let keys = akeys_of(store, &uids)?;
    notes_for(store, &keys)
}

/// 주어진 안정 키들 중 하나에라도 붙은 기록.
pub fn notes_for(store: &mut Store, akeys: &[String]) -> Result<Vec<NoteView>> {
    let rows = store.run(
        "MATCH (n:Note)-[:ABOUT]->(a:Anchor) WHERE a.key IN $keys \
         WITH DISTINCT n MATCH (n)-[:ABOUT]->(t:Anchor) \
         RETURN n.id, n.kind, n.text, n.created_at, t.key \
         ORDER BY n.created_at, n.id, t.key",
        params([("keys", strings(akeys))]),
    )?;
    Ok(views(&rows))
}

/// `(id, kind, text, created_at, 안정 키)` 행들을 기록으로 묶는다(같은 기록의 행은 이어져 있어야 한다).
pub(crate) fn views(rows: &[Vec<Value>]) -> Vec<NoteView> {
    let mut notes: Vec<NoteView> = Vec::new();
    for row in rows {
        let id = text(&row[0]);
        let target = key_label(&text(&row[4]));
        match notes.last_mut().filter(|note| note.id == id) {
            Some(note) => note.targets.push(target),
            None => notes.push(NoteView {
                id,
                kind: text(&row[1]),
                text: text(&row[2]),
                created_at: int(&row[3]),
                targets: vec![target],
            }),
        }
    }
    notes
}

/// 컬럼의 안정 키면 그 컬럼이 속한 테이블의 안정 키. 테이블에 붙인 기록은 컬럼을 볼 때도 나와야 한다.
fn table_key_of_column(key: &str) -> Option<String> {
    let (project, rest) = key.split_once("|Column|")?;
    let (table, _) = rest.split_once('.')?;
    Some(format!("{project}|Table|{table}"))
}

/// 심볼 키에서 그 파일의 키. 파일에 붙인 기록은 그 안의 심볼을 볼 때도 나온다.
fn file_key_of_symbol(key: &str) -> Option<String> {
    let (project, rest) = key.split_once("|Symbol|")?;
    let (file, _) = rest.split_once("::")?;
    Some(format!("{project}|File|{file}"))
}

/// 메서드 심볼의 키에서 그 클래스의 키.
fn class_key_of_method(key: &str) -> Option<String> {
    let (head, symbol) = key.split_once("|Symbol|")?.1.split_once("::")?;
    let (class, _) = symbol.rsplit_once('.')?;
    let project = key.split_once("|Symbol|")?.0;
    Some(format!("{project}|Symbol|{head}::{class}"))
}

/// 대상과 그 주변(`akeys`), 그리고 앱·레포 자체에 붙은 기록.
pub fn notes_around(
    store: &mut Store,
    app: &AppRef,
    target: &Target,
    akeys: &[String],
) -> Result<Vec<NoteView>> {
    let start = target_uids(store, app, target)?;
    let nearby: Vec<String> = [akeys_of(store, &start)?, akeys.to_vec()].concat();
    let keys: BTreeSet<String> = nearby
        .iter()
        .flat_map(|key| {
            let wider = table_key_of_column(key).or_else(|| file_key_of_symbol(key));
            wider.into_iter().chain(class_key_of_method(key))
        })
        .chain(nearby.iter().cloned())
        .chain([app_akey(&app.name)])
        .chain(app.repos.iter().map(|repo| repo_akey(&repo.project)))
        .collect();
    notes_for(store, &keys.into_iter().collect::<Vec<_>>())
}

/// 이 앱의 현재 체크아웃에 대상이 없는 기록.
pub fn orphans(store: &mut Store, app: &AppRef) -> Result<Vec<NoteView>> {
    let present: BTreeSet<String> = store
        .run(
            "MATCH (n:Extracted {app: $app}) RETURN DISTINCT n.akey",
            params([("app", s(&app.uid))]),
        )?
        .iter()
        .map(|row| text(&row[0]))
        .chain(app.repos.iter().map(|repo| repo_akey(&repo.project)))
        .collect();
    let anchored = store.run(
        "MATCH (:Note)-[:ABOUT]->(a:Anchor) RETURN DISTINCT a.key",
        Default::default(),
    )?;
    let missing: Vec<String> = anchored
        .iter()
        .map(|row| text(&row[0]))
        .filter(|key| {
            app.repos
                .iter()
                .any(|repo| key.starts_with(&format!("{}|", repo.project)))
        })
        .filter(|key| !present.contains(key))
        .collect();
    if missing.is_empty() {
        return Ok(Vec::new());
    }
    notes_for(store, &missing)
}

/// 이름·경로 일부로 대상을 찾는다.
pub fn search(store: &mut Store, app: &AppRef, query: &str) -> Result<Vec<SearchHit>> {
    let query = query.trim();
    if query.is_empty() {
        bail!("검색어가 비어 있습니다");
    }
    let rows = store.run(
        "MATCH (n:Extracted {app: $app}) \
         WHERE n.kind IN ['File', 'Endpoint', 'Table', 'Column', 'Symbol'] \
           AND toLower(n.name) CONTAINS toLower($query) \
         RETURN n.kind, n.repo, n.name ORDER BY n.kind, n.name LIMIT $limit",
        params([
            ("app", s(&app.uid)),
            ("query", s(query)),
            ("limit", i(SEARCH_LIMIT as i64)),
        ]),
    )?;
    Ok(rows
        .iter()
        .map(|row| {
            let (label, repo_path, name) = (text(&row[0]), text(&row[1]), text(&row[2]));
            let repo = app
                .repos
                .iter()
                .find(|repo| repo.path.to_string_lossy() == repo_path)
                .map(|repo| repo.name.clone())
                .unwrap_or(repo_path);
            let target = if label == "File" || label == "Symbol" {
                format!("{repo}/{name}")
            } else {
                name.clone()
            };
            SearchHit {
                label,
                repo,
                name,
                target,
            }
        })
        .collect())
}

/// 검색 결과를 한 줄씩.
pub fn render_search(hits: &[SearchHit]) -> String {
    if hits.is_empty() {
        return "일치하는 대상이 없습니다\n".to_string();
    }
    hits.iter()
        .map(|hit| format!("[{}] {}\n", hit.label, hit.target))
        .collect()
}
