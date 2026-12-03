//! 파일·폴더의 구조를 파일을 열지 않고 보여 준다.

use crate::impact::{file_candidates, file_target, repo_path, Target};
use crate::registry::AppRef;
use crate::store::{flag, int, params, s, text, Store};
use anyhow::{bail, Result};
use std::collections::BTreeMap;
use std::path::Path;

/// 한 번에 보여 주는 최대 줄 수.
pub const MAX_OUTLINE_LINES: usize = 200;
/// 구조가 이 줄 수를 넘으면 관계 줄(uses·used by·수신자 미상 호출)을 뺀다. 큰 파일에서는 그것이 절반을 넘는다.
pub const DETAILED_OUTLINE_LINES: usize = 80;
const LINKS_DROPPED: &str =
    "(큰 파일이라 uses·used by 는 뺐다. 심볼 하나의 관계는 impact 에 `파일::심볼` 로 묻는다)";
const MAX_USES_SHOWN: usize = 5;
const MAX_USERS_SHOWN: usize = 3;
/// 폴더 보기의 줄 수 한도. 파일들이 이 안에서 시그니처 몫을 나눠 갖는다.
pub const MAX_FOLDER_LINES: usize = 200;
/// 파일당 시그니처 몫이 이보다 작으면 이름만 적는다.
const MIN_FOLDER_SYMBOLS: usize = 3;
/// 폴더 보기에서 파일 하나에 적는 심볼 이름 수.
const MAX_NAMES_SHOWN: usize = 12;
const STALE_NOTE: &str = " — 기록 뒤 파일이 바뀜. 맞는지 확인하고 틀리면 forget";
const TOP_INDENT: usize = 2;
const METHOD_INDENT: usize = 4;
const DETAIL_INDENT: usize = 4;

struct Symbol {
    uid: String,
    signature: String,
    line: i64,
    end_line: i64,
    doc: String,
    parent: String,
    unresolved: Vec<String>,
}

/// 심볼 하나에서 나가고 들어오는 것.
#[derive(Default)]
struct Links {
    /// 테이블 → 컬럼들(테이블만 알면 비어 있다).
    reads: BTreeMap<String, Vec<String>>,
    writes: BTreeMap<String, Vec<String>>,
    uses: Vec<String>,
    users: Vec<String>,
}

fn local_name(node_name: &str) -> &str {
    node_name.rsplit("::").next().unwrap_or(node_name)
}

fn symbols_of(store: &mut Store, repo: &str, file: &str) -> Result<Vec<Symbol>> {
    let rows = store.run(
        "MATCH (n:Symbol {repo: $repo, file: $file}) \
         RETURN n.uid, n.signature, n.line, n.end_line, n.doc, n.parent, n.unresolved_calls \
         ORDER BY n.line",
        params([("repo", s(repo)), ("file", s(file))]),
    )?;
    Ok(rows
        .iter()
        .map(|row| Symbol {
            uid: text(&row[0]),
            signature: text(&row[1]),
            line: int(&row[2]),
            end_line: int(&row[3]),
            doc: text(&row[4]),
            parent: text(&row[5]),
            unresolved: text(&row[6])
                .split('|')
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .collect(),
        })
        .collect())
}

fn links_of(store: &mut Store, repo: &str, file: &str) -> Result<BTreeMap<String, Links>> {
    let place = || params([("repo", s(repo)), ("file", s(file))]);
    let mut links: BTreeMap<String, Links> = BTreeMap::new();
    let outgoing = store.run(
        "MATCH (a:Symbol {repo: $repo, file: $file})-[r]->(b:Extracted) \
         WHERE type(r) IN ['READS', 'WRITES', 'USES'] RETURN a.uid, type(r), b.kind, b.name",
        place(),
    )?;
    for row in &outgoing {
        let entry = links.entry(text(&row[0])).or_default();
        let (rel, kind, name) = (text(&row[1]), text(&row[2]), text(&row[3]));
        if rel == "USES" {
            entry.uses.push(name);
            continue;
        }
        let tables = if rel == "READS" {
            &mut entry.reads
        } else {
            &mut entry.writes
        };
        match name.split_once('.').filter(|_| kind == "Column") {
            Some((table, column)) => tables
                .entry(table.to_string())
                .or_default()
                .push(column.to_string()),
            None => {
                tables.entry(name).or_default();
            }
        }
    }
    let incoming = store.run(
        "MATCH (a:Symbol {repo: $repo, file: $file})<-[r]-(b:Extracted) \
         WHERE type(r) IN ['USES', 'HANDLED_BY'] RETURN a.uid, b.name",
        place(),
    )?;
    for row in &incoming {
        links
            .entry(text(&row[0]))
            .or_default()
            .users
            .push(text(&row[1]));
    }
    Ok(links)
}

/// `user(a, b), word`
fn tables_line(tables: &BTreeMap<String, Vec<String>>) -> String {
    tables
        .iter()
        .map(|(table, columns)| {
            let mut columns = columns.clone();
            columns.sort();
            columns.dedup();
            match columns.is_empty() {
                true => table.clone(),
                false => format!("{table}({})", columns.join(", ")),
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// 정렬해 앞의 `max` 개만. 더 있으면 `…` 를 붙인다.
fn some_of(names: &[String], max: usize) -> String {
    let mut sorted = names.to_vec();
    sorted.sort();
    sorted.dedup();
    let more = if sorted.len() > max { ", …" } else { "" };
    let shown: Vec<String> = sorted.into_iter().take(max).collect();
    format!("{}{more}", shown.join(", "))
}

/// 이 파일의 심볼은 파일 경로를 떼고 이름만 남긴다.
fn local_names(names: &[String], file: &str) -> Vec<String> {
    let own = format!("{file}::");
    names
        .iter()
        .map(|name| name.strip_prefix(&own).unwrap_or(name).to_string())
        .collect()
}

fn symbol_lines(
    symbol: &Symbol,
    links: Option<&Links>,
    file: &str,
    with_links: bool,
) -> Vec<String> {
    let indent = if symbol.parent.is_empty() {
        TOP_INDENT
    } else {
        METHOD_INDENT
    };
    let range = if symbol.end_line > symbol.line {
        format!(":{}-{}", symbol.line, symbol.end_line)
    } else {
        format!(":{}", symbol.line)
    };
    let head = format!(
        "{:indent$}{}  {range}  {}",
        "", symbol.signature, symbol.doc
    );
    let pad = " ".repeat(indent + DETAIL_INDENT);
    let empty = Links::default();
    let links = links.unwrap_or(&empty);
    let mut details = Vec::new();
    if !links.reads.is_empty() {
        details.push(format!("reads   {}", tables_line(&links.reads)));
    }
    if !links.writes.is_empty() {
        details.push(format!("writes  {}", tables_line(&links.writes)));
    }
    if with_links && !links.uses.is_empty() {
        let uses = local_names(&links.uses, file);
        details.push(format!("uses    {}", some_of(&uses, MAX_USES_SHOWN)));
    }
    if with_links && !symbol.unresolved.is_empty() {
        details.push(format!(
            "수신자 미상 호출  {}",
            symbol.unresolved.join(", ")
        ));
    }
    if with_links && !links.users.is_empty() {
        let mut users = local_names(&links.users, file);
        users.sort();
        users.dedup();
        details.push(format!(
            "used by {}곳: {}",
            users.len(),
            some_of(&users, MAX_USERS_SHOWN)
        ));
    }
    [head.trim_end().to_string()]
        .into_iter()
        .chain(details.into_iter().map(|detail| format!("{pad}{detail}")))
        .collect()
}

fn file_outline(store: &mut Store, repo: &str, title: &str, file: &str) -> Result<Vec<String>> {
    let symbols = symbols_of(store, repo, file)?;
    let links = links_of(store, repo, file)?;
    let body = |with_links: bool| -> Vec<String> {
        symbols
            .iter()
            .flat_map(|symbol| symbol_lines(symbol, links.get(&symbol.uid), file, with_links))
            .collect()
    };
    let title = vec![title.to_string()];
    if symbols.is_empty() {
        return Ok([title, vec!["  (심볼 없음)".to_string()]].concat());
    }
    let detailed = body(true);
    if detailed.len() <= DETAILED_OUTLINE_LINES {
        return Ok([title, detailed].concat());
    }
    Ok([title, vec![LINKS_DROPPED.to_string()], body(false)].concat())
}

/// 폴더 아래 파일마다 한 줄: `경로  — 최상위 심볼 이름들`. 파일이 없으면 빈 목록.
/// 폴더 보기의 최상위 심볼 하나.
struct TopSymbol {
    name: String,
    /// `시그니처  :줄 범위  설명`
    shown: String,
    exported: bool,
}

/// 폴더 안 파일들과 그 최상위 심볼.
fn folder_symbols(
    store: &mut Store,
    repo: &str,
    folder: &str,
) -> Result<Vec<(String, Vec<TopSymbol>)>> {
    let prefix = match folder.trim_matches('/') {
        "" | "." => String::new(),
        folder => format!("{folder}/"),
    };
    let files = store.run(
        "MATCH (f:File {repo: $repo}) RETURN f.name ORDER BY f.name",
        params([("repo", s(repo))]),
    )?;
    let top_level = store.run(
        "MATCH (n:Symbol {repo: $repo}) WHERE n.parent = '' \
         RETURN n.file, n.name, n.signature, n.line, n.end_line, n.doc, n.exported \
         ORDER BY n.line",
        params([("repo", s(repo))]),
    )?;
    let mut symbols: BTreeMap<String, Vec<TopSymbol>> = BTreeMap::new();
    for row in &top_level {
        let (line, end_line) = (int(&row[3]), int(&row[4]));
        let range = match end_line > line {
            true => format!(":{line}-{end_line}"),
            false => format!(":{line}"),
        };
        let shown = format!("{}  {range}  {}", text(&row[2]), text(&row[5]));
        symbols.entry(text(&row[0])).or_default().push(TopSymbol {
            name: local_name(&text(&row[1])).to_string(),
            shown: shown.trim_end().to_string(),
            exported: flag(&row[6]),
        });
    }
    Ok(files
        .iter()
        .map(|row| text(&row[0]))
        .filter(|file| file.starts_with(&prefix))
        .map(|file| {
            let found = symbols.remove(&file).unwrap_or_default();
            (file, found)
        })
        .collect())
}

/// 파일마다 최상위 심볼의 시그니처를 적는다(내보낸 것 먼저). 파일이 많아 파일당 몫이
/// `MIN_FOLDER_SYMBOLS` 보다 작아지면 이름만 적는다.
fn folder_outline(store: &mut Store, repo: &str, folder: &str) -> Result<Vec<String>> {
    let files = folder_symbols(store, repo, folder)?;
    let share = MAX_FOLDER_LINES.saturating_sub(files.len()) / files.len().max(1);
    if share < MIN_FOLDER_SYMBOLS {
        return Ok(files
            .iter()
            .map(|(file, symbols)| {
                let names: Vec<String> = symbols.iter().map(|s| s.name.clone()).collect();
                match names.is_empty() {
                    true => format!("  {file}"),
                    false => format!("  {file}  — {}", listed(&names, MAX_NAMES_SHOWN)),
                }
            })
            .collect());
    }
    Ok(files
        .iter()
        .flat_map(|(file, symbols)| {
            let (public, private): (Vec<&TopSymbol>, Vec<&TopSymbol>) =
                symbols.iter().partition(|symbol| symbol.exported);
            let shown = public.into_iter().chain(private).take(share);
            let more = symbols.len().saturating_sub(share);
            [format!("  {file}")]
                .into_iter()
                .chain(shown.map(|symbol| format!("    {}", symbol.shown)))
                .chain((more > 0).then(|| format!("    … 외 {more}개 (이 파일을 outline)")))
                .collect::<Vec<String>>()
        })
        .collect())
}

/// 파일의 수정 시각(유닉스 초). 알 수 없으면 `None`.
fn modified_at(file: &Path) -> Option<i64> {
    let modified = std::fs::metadata(file).ok()?.modified().ok()?;
    let since = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(since.as_secs() as i64)
}

/// 이 파일에 붙은 기록. 이전 작업에서 알아낸 것을 다시 읽지 않게 구조와 함께 준다.
// shortcut: 낡음은 파일 수정 시각으로만 본다(체크아웃만 해도 낡았다고 뜬다),
// 틀린 경고가 거슬리면 기록할 때 심볼 본문의 해시를 함께 저장한다
fn note_lines(notes: &[crate::notes::NoteView], file: &Path) -> String {
    if notes.is_empty() {
        return String::new();
    }
    let modified = modified_at(file);
    let lines: String = notes
        .iter()
        .map(|note| {
            let is_stale = modified.is_some_and(|at| at > note.created_at);
            let stale = if is_stale { STALE_NOTE } else { "" };
            format!(
                "  [{}] {} ({}, {}){stale}\n",
                note.kind,
                note.text,
                note.id,
                note.targets.join(", ")
            )
        })
        .collect();
    format!("기록\n{lines}")
}

/// 앞의 `max` 개만. 더 있으면 `…` 를 붙인다.
fn listed(names: &[String], max: usize) -> String {
    let more = if names.len() > max { ", …" } else { "" };
    let shown: Vec<&str> = names.iter().take(max).map(String::as_str).collect();
    format!("{}{more}", shown.join(", "))
}

fn cut(lines: Vec<String>, max: usize) -> String {
    let total = lines.len();
    let mut shown: Vec<String> = lines.into_iter().take(max).collect();
    if total > max {
        shown.push(format!("… 외 {}개", total - max));
    }
    shown.join("\n") + "\n"
}

fn titled(title: String, body: Vec<String>) -> String {
    cut([vec![title], body].concat(), MAX_FOLDER_LINES)
}

/// `raw` 는 파일, 폴더(레포 이름으로 시작하거나 `cwd` 기준), `repo:<이름>`.
/// 파일 안에서 짧은 이름이 `short` 인 심볼들의 이름(`Class.method` 꼴). 파일이 아니면 빈 목록.
pub(crate) fn symbols_named(
    store: &mut Store,
    app: &AppRef,
    cwd: &Path,
    raw_file: &str,
    short: &str,
) -> Result<Vec<String>> {
    let Some(Target::File { repo, path }) = file_target(store, app, cwd, raw_file)? else {
        return Ok(Vec::new());
    };
    let rows = store.run(
        "MATCH (n:Symbol {repo: $repo, file: $file}) RETURN n.name ORDER BY n.line",
        params([("repo", s(&repo_path(app, &repo))), ("file", s(&path))]),
    )?;
    Ok(rows
        .iter()
        .map(|row| local_name(&text(&row[0])).to_string())
        .filter(|name| name.rsplit('.').next() == Some(short))
        .collect())
}

pub fn outline(store: &mut Store, app: &AppRef, cwd: &Path, raw: &str) -> Result<String> {
    let raw = raw.trim();
    if let Some(name) = raw.strip_prefix("repo:") {
        if !app.repos.iter().any(|repo| repo.name == name) {
            bail!("앱 {} 에 레포 '{name}' 이(가) 없습니다", app.name);
        }
        let body = folder_outline(store, &repo_path(app, name), "")?;
        return Ok(titled(name.to_string(), body));
    }
    if let Some(Target::File { repo, path }) = file_target(store, app, cwd, raw)? {
        let title = format!("{repo}/{path}");
        let root = repo_path(app, &repo);
        let lines = file_outline(store, &root, &title, &path)?;
        let file = Path::new(&root).join(&path);
        let notes = crate::notes::notes_in_file(store, app, &Target::File { repo, path })?;
        let noted = note_lines(&notes, &file);
        // 기록을 제목 바로 아래에 둔다: 긴 구조가 뒤에서 잘려도 기록은 남는다.
        let shown = cut(lines, MAX_OUTLINE_LINES);
        return Ok(match shown.split_once('\n') {
            Some((title, symbols)) => format!("{title}\n{noted}{symbols}"),
            None => shown + &noted,
        });
    }
    let whole_repo = app
        .repos
        .iter()
        .filter(|repo| repo.name == raw.trim_end_matches('/'))
        .map(|repo| (repo.name.clone(), String::new()));
    for (repo, folder) in whole_repo.chain(file_candidates(app, cwd, raw)) {
        let body = folder_outline(store, &repo_path(app, &repo), &folder)?;
        if !body.is_empty() {
            let title = format!("{repo}/{}", folder.trim_matches('/'));
            return Ok(titled(title.trim_end_matches('/').to_string(), body));
        }
    }
    bail!("대상 '{raw}' 을(를) 찾지 못했습니다. search 로 이름을 확인하세요.")
}
