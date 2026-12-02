//! 파일·폴더의 구조를 파일을 열지 않고 보여 준다.

use crate::impact::{file_candidates, file_target, repo_path, Target};
use crate::registry::AppRef;
use crate::store::{int, params, s, text, Store};
use anyhow::{bail, Result};
use std::collections::BTreeMap;
use std::path::Path;

/// 한 번에 보여 주는 최대 줄 수.
pub const MAX_OUTLINE_LINES: usize = 200;
/// 시그니처 뒤 줄 범위를 맞추는 칸.
const SIGNATURE_WIDTH: usize = 54;
const MAX_USES_SHOWN: usize = 5;
const MAX_USERS_SHOWN: usize = 3;
/// 폴더 보기에서 파일 하나에 적는 심볼 이름 수.
const MAX_NAMES_SHOWN: usize = 12;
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

fn symbol_lines(symbol: &Symbol, links: Option<&Links>) -> Vec<String> {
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
    let width = SIGNATURE_WIDTH - indent;
    let head = format!(
        "{:indent$}{:<width$}  {range}  {}",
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
    if !links.uses.is_empty() {
        details.push(format!("uses    {}", some_of(&links.uses, MAX_USES_SHOWN)));
    }
    if !symbol.unresolved.is_empty() {
        details.push(format!(
            "수신자 미상 호출  {}",
            symbol.unresolved.join(", ")
        ));
    }
    if !links.users.is_empty() {
        let mut users = links.users.clone();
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
    let body = symbols
        .iter()
        .flat_map(|symbol| symbol_lines(symbol, links.get(&symbol.uid)));
    let lines: Vec<String> = [title.to_string()].into_iter().chain(body).collect();
    if symbols.is_empty() {
        return Ok([lines, vec!["  (심볼 없음)".to_string()]].concat());
    }
    Ok(lines)
}

/// 폴더 아래 파일마다 한 줄: `경로  — 최상위 심볼 이름들`. 파일이 없으면 빈 목록.
fn folder_outline(store: &mut Store, repo: &str, folder: &str) -> Result<Vec<String>> {
    let prefix = match folder.trim_matches('/') {
        "" | "." => String::new(),
        folder => format!("{folder}/"),
    };
    let files = store.run(
        "MATCH (f:File {repo: $repo}) RETURN f.name ORDER BY f.name",
        params([("repo", s(repo))]),
    )?;
    let top_level = store.run(
        "MATCH (n:Symbol {repo: $repo}) WHERE n.parent = '' RETURN n.file, n.name ORDER BY n.line",
        params([("repo", s(repo))]),
    )?;
    let mut names: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for row in &top_level {
        let symbol = local_name(&text(&row[1])).to_string();
        names.entry(text(&row[0])).or_default().push(symbol);
    }
    Ok(files
        .iter()
        .map(|row| text(&row[0]))
        .filter(|file| file.starts_with(&prefix))
        .map(|file| match names.get(&file) {
            Some(found) => {
                let more = if found.len() > MAX_NAMES_SHOWN {
                    ", …"
                } else {
                    ""
                };
                let shown: Vec<&str> = found
                    .iter()
                    .take(MAX_NAMES_SHOWN)
                    .map(String::as_str)
                    .collect();
                format!("  {file}  — {}{more}", shown.join(", "))
            }
            None => format!("  {file}"),
        })
        .collect())
}

fn cut(lines: Vec<String>) -> String {
    let total = lines.len();
    let mut shown: Vec<String> = lines.into_iter().take(MAX_OUTLINE_LINES).collect();
    if total > MAX_OUTLINE_LINES {
        shown.push(format!("… 외 {}개", total - MAX_OUTLINE_LINES));
    }
    shown.join("\n") + "\n"
}

fn titled(title: String, body: Vec<String>) -> String {
    cut([vec![title], body].concat())
}

/// `raw` 는 파일, 폴더(레포 이름으로 시작하거나 `cwd` 기준), `repo:<이름>`.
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
        return Ok(cut(file_outline(
            store,
            &repo_path(app, &repo),
            &title,
            &path,
        )?));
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
