//! 질문이나 이름 묶음에 맞는 심볼의 본문을 한 번에 돌려준다.
//!
//! 구조와 줄 범위만 주면 에이전트가 본문을 읽으러 다시 턴을 쓴다(측정으로 확인). 그래서 관련
//! 심볼을 고르고, 그것이 부르는 것을 한 단계 따라가, 줄 번호가 붙은 본문을 파일별로 묶어 준다.

use crate::note_search;
use crate::registry::AppRef;
use crate::store::{int, list, params, s, text, Store};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// 한 번에 돌려주는 최대 글자 수.
pub const EXPLORE_MAX_CHARS: usize = 16_000;
/// 심볼 하나에서 보여 주는 최대 줄 수.
const SYMBOL_MAX_LINES: usize = 80;
/// 부르는 것을 따라가는 상위 심볼 수.
const SEEDS: usize = 4;
/// 따라간 이웃의 점수는 원래 심볼의 이 비율이다.
const NEIGHBOR_WEIGHT: f64 = 0.5;
/// 안에 다른 심볼을 품은 긴 심볼(큰 클래스)은 앞부분만 보이므로 낮춘다.
const LONG_CONTAINER_WEIGHT: f64 = 0.6;
/// 이보다 짧은 낱말은 찾지 않는다(한글은 두 글자부터).
const TERM_MIN_CHARS: usize = 3;
const HANGUL_TERM_MIN_CHARS: usize = 2;
const EXACT_NAME: f64 = 3.0;
const NAME_WORD: f64 = 2.0;
const PATH_OR_DOC: f64 = 1.0;
/// 질의가 말한 엔드포인트의 핸들러와 호출하는 코드는 맨 앞에 온다.
const ENDPOINT_BOOST: f64 = 1_000.0;
/// 질의에서 찾는 엔드포인트 수.
const ENDPOINTS: usize = 3;
/// 상위 심볼은 본문을 이만큼 더 길게 보여 준다.
const SEED_LINES_FACTOR: usize = 2;
/// 긴 심볼을 발췌할 때 항상 싣는 머리 줄 수와, 맞은 줄의 앞뒤로 싣는 줄 수.
const EXCERPT_HEAD_LINES: usize = 10;
const EXCERPT_CONTEXT_LINES: usize = 6;
/// 폴더를 물으면 파일마다 고르게 보이도록 심볼 하나의 본문을 이만큼만 싣는다.
const FOLDER_SYMBOL_LINES: usize = 25;
/// 스키마를 묻는 낱말. 이 중 하나가 나오면 테이블과 컬럼을 함께 적는다.
const SCHEMA_WORDS: [&str; 9] = [
    "table",
    "tables",
    "schema",
    "column",
    "columns",
    "migration",
    "테이블",
    "스키마",
    "컬럼",
];
/// 적는 테이블 수.
const TABLES_SHOWN: usize = 40;
/// 심볼마다 적는 사용처 이름 수.
const USERS_SHOWN: usize = 6;
/// 본문 없이 이름만 적는 나머지 심볼 수.
const REST_SHOWN: usize = 12;
/// 함께 보여 주는 기록 수와, 기록이 질의와 겹쳐야 하는 낱말 수.
const NOTES_SHOWN: usize = 3;
const NOTE_WORDS: usize = 2;
const NOTHING: &str = "일치하는 심볼이 없습니다. 함수·클래스·파일 이름을 넣어 다시 부르거나 search 로 이름을 찾는다.\n";
const FOOTER: &str =
    "위 본문은 Read 로 읽은 것과 같다(줄 번호 그대로). 같은 파일을 다시 열거나 grep 하지 않는다. \
더 필요하면 그 이름을 넣어 explore 를 다시 부른다.\n";

struct Symbol {
    uid: String,
    repo: String,
    /// `파일::Class.method`
    name: String,
    file: String,
    line: usize,
    end_line: usize,
    doc: String,
    has_parent: bool,
}

impl Symbol {
    fn local(&self) -> &str {
        self.name.rsplit("::").next().unwrap_or(&self.name)
    }

    fn lines(&self) -> usize {
        self.end_line.max(self.line) + 1 - self.line
    }

    fn overlaps(&self, other: &Symbol) -> bool {
        self.repo == other.repo
            && self.file == other.file
            && self.line <= other.end_line.max(other.line)
            && other.line <= self.end_line.max(self.line)
    }
}

/// `getToolRegistry`, `get_tool_registry` → `get`, `tool`, `registry`.
fn subwords(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut was_lower = false;
    for c in name.chars() {
        if !c.is_alphanumeric() || (c.is_uppercase() && was_lower) {
            words.push(String::new());
        }
        if c.is_alphanumeric() {
            words.last_mut().unwrap().extend(c.to_lowercase());
        }
        was_lower = c.is_lowercase() || c.is_ascii_digit();
    }
    words.retain(|word| !word.is_empty());
    words
}

fn is_long_enough(term: &str) -> bool {
    let min = match term.is_ascii() {
        true => TERM_MIN_CHARS,
        false => HANGUL_TERM_MIN_CHARS,
    };
    term.chars().count() >= min
}

/// 질의의 낱말과 그 조각(소문자, 중복 없음).
fn terms(query: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for piece in query.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
        let whole = piece.to_lowercase();
        for term in std::iter::once(whole).chain(subwords(piece)) {
            if is_long_enough(&term) && !found.contains(&term) {
                found.push(term);
            }
        }
    }
    found
}

/// 낱말 하나가 심볼에 얼마나 맞나(안 맞으면 0).
fn match_of(symbol: &Symbol, term: &str) -> f64 {
    if !term.is_ascii() {
        return match note_search::mentions(&symbol.doc, term) {
            true => PATH_OR_DOC,
            false => 0.0,
        };
    }
    let local = symbol.local().to_lowercase();
    if local.split('.').any(|part| part == term) {
        return EXACT_NAME;
    }
    if subwords(&local).iter().any(|word| word == term) {
        return NAME_WORD;
    }
    let in_path = subwords(&symbol.file).iter().any(|word| word == term);
    match in_path || symbol.doc.contains(term) {
        true => PATH_OR_DOC,
        false => 0.0,
    }
}

fn all_symbols(store: &mut Store, app: &AppRef) -> Result<Vec<Symbol>> {
    let rows = store.run(
        "MATCH (n:Extracted {app: $app}) WHERE n.kind = 'Symbol' \
         RETURN n.uid, n.repo, n.name, n.file, n.line, n.end_line, n.doc, n.parent",
        params([("app", s(&app.uid))]),
    )?;
    Ok(rows
        .iter()
        .map(|row| Symbol {
            uid: text(&row[0]),
            repo: text(&row[1]),
            name: text(&row[2]),
            file: text(&row[3]),
            line: int(&row[4]).max(1) as usize,
            end_line: int(&row[5]).max(0) as usize,
            doc: text(&row[6]).to_lowercase(),
            has_parent: !text(&row[7]).is_empty(),
        })
        .collect())
}

/// 심볼 위치 → 점수. 드문 낱말이 맞을수록 높다.
fn scores(symbols: &[Symbol], query: &str) -> HashMap<usize, f64> {
    let mut total: HashMap<usize, f64> = HashMap::new();
    for term in terms(query) {
        let hits: Vec<(usize, f64)> = symbols
            .iter()
            .enumerate()
            .map(|(at, symbol)| (at, match_of(symbol, &term)))
            .filter(|(_, strength)| *strength > 0.0)
            .collect();
        let rarity = (1.0 + symbols.len() as f64 / hits.len().max(1) as f64).ln();
        for (at, strength) in hits {
            *total.entry(at).or_default() += strength * rarity;
        }
    }
    let parents: HashSet<(&str, &str)> = symbols
        .iter()
        .filter(|symbol| symbol.has_parent)
        .filter_map(|symbol| {
            let class = symbol.local().rsplit_once('.')?.0;
            Some((symbol.file.as_str(), class))
        })
        .collect();
    for (at, score) in total.iter_mut() {
        let symbol = &symbols[*at];
        let is_container = parents.contains(&(symbol.file.as_str(), symbol.local()));
        if is_container && symbol.lines() > SYMBOL_MAX_LINES {
            *score *= LONG_CONTAINER_WEIGHT;
        }
    }
    total
}

fn uid_list(uids: &[&str]) -> crate::store::Value {
    list(uids.iter().map(|uid| s(uid)).collect())
}

/// `seeds` 가 부르는 것을 한 단계 따라가 점수를 나눠 준다. 새로 닿은 심볼을 점수 순으로 돌려준다.
fn with_neighbors(
    store: &mut Store,
    symbols: &[Symbol],
    total: &mut HashMap<usize, f64>,
    seeds: &[(usize, f64)],
) -> Result<Vec<(usize, f64)>> {
    let uids: Vec<&str> = seeds
        .iter()
        .map(|(at, _)| symbols[*at].uid.as_str())
        .collect();
    let rows = store.run(
        "MATCH (a:Extracted)-[r]->(b:Extracted) \
         WHERE a.uid IN $uids AND type(r) = 'USES' AND b.kind = 'Symbol' RETURN a.uid, b.uid",
        params([("uids", uid_list(&uids))]),
    )?;
    let position: HashMap<&str, usize> = symbols
        .iter()
        .enumerate()
        .map(|(at, symbol)| (symbol.uid.as_str(), at))
        .collect();
    let mut reached: Vec<(usize, f64)> = Vec::new();
    for row in &rows {
        let (from, to) = (text(&row[0]), text(&row[1]));
        let (Some(from), Some(to)) = (position.get(from.as_str()), position.get(to.as_str()))
        else {
            continue;
        };
        let shared = seeds
            .iter()
            .find(|(at, _)| at == from)
            .map_or(0.0, |(_, score)| score * NEIGHBOR_WEIGHT);
        if !total.contains_key(to) {
            reached.push((*to, shared));
        }
        let entry = total.entry(*to).or_default();
        *entry = entry.max(shared);
    }
    reached.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    reached.dedup_by_key(|(at, _)| *at);
    Ok(reached)
}

const HTTP_METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];

/// 질의가 경로(`/api/episodes/{id}`)를 말하면 그 엔드포인트의 핸들러와, 그것을 호출하는 코드의 uid.
/// 이름이 서로 달라 낱말로는 이어지지 않는 프론트엔드 ↔ 백엔드를 그래프로 잇는다.
fn endpoint_symbols(store: &mut Store, app: &AppRef, query: &str) -> Result<Vec<String>> {
    if !query.contains('/') {
        return Ok(Vec::new());
    }
    let asked = terms(query);
    let methods: Vec<&String> = asked
        .iter()
        .filter(|term| HTTP_METHODS.contains(&term.as_str()))
        .collect();
    let rows = store.run(
        "MATCH (e:Extracted {app: $app}) WHERE e.kind = 'Endpoint' RETURN e.uid, e.name",
        params([("app", s(&app.uid))]),
    )?;
    let matched: Vec<String> = rows
        .iter()
        .filter(|row| {
            let name = text(&row[1]).to_lowercase();
            let (method, path) = name.split_once(' ').unwrap_or(("", &name));
            let mut fixed = path
                .split('/')
                .filter(|part| is_long_enough(part) && !part.starts_with(['{', ':', '<']));
            let method_fits = methods.is_empty() || methods.iter().any(|asked| *asked == method);
            method_fits
                && fixed.clone().count() > 0
                && fixed.all(|part| asked.iter().any(|term| term == part))
        })
        .map(|row| text(&row[0]))
        .take(ENDPOINTS)
        .collect();
    let uids: Vec<&str> = matched.iter().map(String::as_str).collect();
    let handlers = store.run(
        "MATCH (e:Extracted)-[:HANDLED_BY]->(h:Extracted) WHERE e.uid IN $uids RETURN h.uid",
        params([("uids", uid_list(&uids))]),
    )?;
    let callers = store.run(
        "MATCH (o:Extracted)-[:MAKES]->(c:Extracted)-[:CALLS]->(e:Extracted) \
         WHERE e.uid IN $uids RETURN o.uid",
        params([("uids", uid_list(&uids))]),
    )?;
    Ok(handlers
        .iter()
        .chain(&callers)
        .map(|row| text(&row[0]))
        .collect())
}

fn ranked(total: &HashMap<usize, f64>) -> Vec<(usize, f64)> {
    let mut order: Vec<(usize, f64)> = total.iter().map(|(at, score)| (*at, *score)).collect();
    order.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    order
}

/// 심볼 uid → 그것을 쓰는 것들의 이름.
fn users_of(store: &mut Store, uids: &[&str]) -> Result<HashMap<String, Vec<String>>> {
    let rows = store.run(
        "MATCH (a:Extracted)<-[r]-(b:Extracted) \
         WHERE a.uid IN $uids AND type(r) IN ['USES', 'HANDLED_BY'] RETURN a.uid, b.name",
        params([("uids", uid_list(uids))]),
    )?;
    let mut users: HashMap<String, Vec<String>> = HashMap::new();
    for row in &rows {
        users.entry(text(&row[0])).or_default().push(text(&row[1]));
    }
    Ok(users)
}

fn repo_name(app: &AppRef, repo_path: &str) -> String {
    app.repos
        .iter()
        .find(|repo| repo.path.to_string_lossy() == repo_path)
        .map_or_else(|| repo_path.to_string(), |repo| repo.name.clone())
}

/// 줄 번호가 붙은 본문. 길면 앞부분만.
/// 긴 심볼에서 보여 줄 줄 위치(0부터): 머리와, 질의의 낱말이 나오는 줄의 앞뒤.
/// 맞는 줄이 없으면 앞부분만이다.
fn excerpt(symbol: &Symbol, lines: &[String], max_lines: usize, asked: &[String]) -> Vec<usize> {
    let first = symbol.line - 1;
    let end = (first + symbol.lines()).min(lines.len());
    if end - first.min(end) <= max_lines {
        return (first..end).collect();
    }
    let own = symbol.local().to_lowercase();
    let wanted: Vec<&String> = asked
        .iter()
        .filter(|term| term.is_ascii() && !own.contains(term.as_str()))
        .collect();
    let mut keep: BTreeSet<usize> = (first..first + EXCERPT_HEAD_LINES.min(max_lines)).collect();
    let rest = lines.iter().enumerate().take(end);
    for (at, line) in rest.skip(first + EXCERPT_HEAD_LINES) {
        let line = line.to_lowercase();
        if keep.len() >= max_lines || !wanted.iter().any(|term| line.contains(term.as_str())) {
            continue;
        }
        keep.extend(
            at.saturating_sub(EXCERPT_CONTEXT_LINES).max(first)
                ..(at + EXCERPT_CONTEXT_LINES + 1).min(end),
        );
    }
    if keep.len() <= EXCERPT_HEAD_LINES {
        return (first..first + max_lines).collect();
    }
    keep.into_iter().collect()
}

/// 줄 번호가 붙은 본문. 길면 머리와 질의에 맞는 부분만 싣고, 건너뛴 곳은 `…` 로 적는다.
fn body(symbol: &Symbol, lines: &[String], max_lines: usize, asked: &[String]) -> String {
    let shown = excerpt(symbol, lines, max_lines, asked);
    let mut out = String::new();
    let mut previous = None;
    for at in &shown {
        if previous.is_some_and(|before| before + 1 != *at) {
            out.push_str("    …\n");
        }
        out.push_str(&format!("{:<4}{}\n", at + 1, lines[*at]));
        previous = Some(*at);
    }
    match symbol.lines().checked_sub(shown.len()) {
        Some(more) if more > 0 => format!(
            "{out}    … 싣지 않은 {more}줄 (:{}-{})\n",
            symbol.line, symbol.end_line
        ),
        _ => out,
    }
}

fn users_line(users: Option<&Vec<String>>) -> String {
    let Some(users) = users.filter(|users| !users.is_empty()) else {
        return String::new();
    };
    let names: Vec<&str> = users
        .iter()
        .take(USERS_SHOWN)
        // 심볼은 `파일이름::심볼` 로 줄이고, 엔드포인트(`GET /경로`)는 그대로 둔다.
        .map(|name| match name.contains("::") {
            true => name.rsplit('/').next().unwrap_or(name),
            false => name.as_str(),
        })
        .collect();
    let more = match users.len() - names.len() {
        0 => String::new(),
        more => format!(" 외 {more}곳"),
    };
    format!("  used by {}곳: {}{more}", users.len(), names.join(", "))
}

/// 고른 심볼들을 파일별로 묶어 적는다. 한도를 넘기 전까지만 본문을 싣는다.
fn rendered(
    app: &AppRef,
    chosen: &[&Symbol],
    users: &HashMap<String, Vec<String>>,
    budget: usize,
    lines_for: &dyn Fn(usize) -> usize,
    asked: &[String],
) -> (String, Vec<String>) {
    let mut files: HashMap<PathBuf, Vec<String>> = HashMap::new();
    let mut sections: BTreeMap<(usize, usize), String> = BTreeMap::new();
    let mut file_order: Vec<(&str, &str)> = Vec::new();
    let (mut used, mut rest) = (0, Vec::new());
    for (rank, symbol) in chosen.iter().enumerate() {
        let max_lines = lines_for(rank);
        let path = Path::new(&symbol.repo).join(&symbol.file);
        let lines = files.entry(path.clone()).or_insert_with(|| {
            std::fs::read_to_string(&path)
                .map(|text| text.lines().map(str::to_string).collect())
                .unwrap_or_default()
        });
        let section = format!(
            "  ── {}  :{}-{}{}\n{}",
            symbol.local(),
            symbol.line,
            symbol.end_line.max(symbol.line),
            users_line(users.get(&symbol.uid)),
            body(symbol, lines, max_lines, asked)
        );
        let size = section.chars().count();
        if used + size > budget {
            rest.push(format!("{}::{}", symbol.file, symbol.local()));
            continue;
        }
        used += size;
        let key = (symbol.repo.as_str(), symbol.file.as_str());
        let at = file_order
            .iter()
            .position(|file| *file == key)
            .unwrap_or_else(|| {
                file_order.push(key);
                file_order.len() - 1
            });
        sections.insert((at, symbol.line), section);
    }
    let mut out = String::new();
    let mut current = usize::MAX;
    for ((at, _), section) in sections {
        if at != current {
            current = at;
            let (repo, file) = file_order[at];
            out.push_str(&format!("\n{}/{file}\n", repo_name(app, repo)));
        }
        out.push_str(&section);
    }
    (out, rest)
}

/// 질의가 말한 폴더(`crates/dbmon/src/store`). 인덱싱된 파일이 그 아래에 있어야 한다.
fn folder_of(app: &AppRef, symbols: &[Symbol], query: &str) -> Option<String> {
    query
        .split(|c: char| !(c.is_ascii_alphanumeric() || "/._-".contains(c)))
        .map(|word| word.trim_matches(['/', '.']))
        .filter(|word| word.contains('/'))
        .find(|word| symbols.iter().any(|symbol| is_under(app, symbol, word)))
        .map(str::to_string)
}

fn is_under(app: &AppRef, symbol: &Symbol, folder: &str) -> bool {
    format!("/{}/{}", repo_name(app, &symbol.repo), symbol.file).contains(&format!("/{folder}/"))
}

/// 폴더 안 심볼을 파일을 돌아가며 한 개씩 고른다(파일 안에서는 점수 순).
fn round_robin<'a>(symbols: &'a [Symbol], total: &HashMap<usize, f64>) -> Vec<&'a Symbol> {
    // 낱말이 맞은 것 먼저, 테스트는 뒤로, 나머지는 파일에 나온 순서대로.
    let mut order: Vec<usize> = total.keys().copied().collect();
    order.sort_by(|a, b| {
        let key = |at: &usize| (symbols[*at].local().starts_with("test"), symbols[*at].line);
        total[b].total_cmp(&total[a]).then(key(a).cmp(&key(b)))
    });
    let mut by_file: BTreeMap<(&str, &str), Vec<usize>> = BTreeMap::new();
    for at in order {
        let symbol = &symbols[at];
        by_file
            .entry((&symbol.repo, &symbol.file))
            .or_default()
            .push(at);
    }
    let longest = by_file.values().map(Vec::len).max().unwrap_or(0);
    (0..longest)
        .flat_map(|turn| by_file.values().filter_map(move |file| file.get(turn)))
        .map(|at| &symbols[*at])
        .collect()
}

/// 질의가 스키마를 묻거나 테이블 이름을 말하면 테이블과 컬럼을 한 줄씩 적는다.
fn schema_section(
    store: &mut Store,
    app: &AppRef,
    query: &str,
    named_only: bool,
) -> Result<String> {
    let asked = terms(query);
    let rows = store.run(
        "MATCH (n:Extracted {app: $app}) WHERE n.kind IN ['Table', 'Column'] \
         RETURN n.kind, n.name, n.file, n.line ORDER BY n.name",
        params([("app", s(&app.uid))]),
    )?;
    let mut tables: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    for row in &rows {
        let (kind, name) = (text(&row[0]), text(&row[1]));
        match name.split_once('.').filter(|_| kind == "Column") {
            Some((table, column)) => {
                let entry = tables.entry(table.to_string()).or_default();
                entry.1.push(column.to_string());
            }
            None => {
                let place = format!("{}:{}", text(&row[2]), int(&row[3]));
                tables.entry(name).or_default().0 = place;
            }
        }
    }
    let about_schema = asked
        .iter()
        .any(|term| SCHEMA_WORDS.iter().any(|word| term.starts_with(word)));
    let named: Vec<&String> = tables
        .keys()
        .filter(|table| asked.contains(&table.to_lowercase()))
        .collect();
    // 미리 넣을 때는 스키마를 물으면서 테이블 이름까지 말한 경우만이다(전체 목록은 부를 때 준다).
    if named_only && (named.is_empty() || !about_schema) {
        return Ok(String::new());
    }
    let shown: Vec<&String> = match (named.is_empty(), about_schema) {
        (false, _) => named,
        (true, true) => tables.keys().collect(),
        (true, false) => return Ok(String::new()),
    };
    if shown.is_empty() {
        return Ok(String::new());
    }
    let lines: String = shown
        .iter()
        .take(TABLES_SHOWN)
        .map(|table| {
            let (place, columns) = &tables[*table];
            format!("  {table}  ({place}): {}\n", columns.join(", "))
        })
        .collect();
    let more = match shown.len().checked_sub(TABLES_SHOWN) {
        Some(more) if more > 0 => format!("  … 외 {more}개\n"),
        _ => String::new(),
    };
    Ok(format!("테이블 {}개\n{lines}{more}", shown.len()))
}

/// 질의에 맞는 심볼들의 본문. `needs_name` 이면 질의가 심볼 이름을 통째로 말했을 때만 돌려준다.
// shortcut: `list`·`get` 같은 흔한 영어 낱말도 이름으로 본다, 영어 요청에서 헛주입이 보이면 불용어를 둔다
pub fn explore_within(
    store: &mut Store,
    app: &AppRef,
    query: &str,
    max_chars: usize,
    needs_name: bool,
) -> Result<Option<String>> {
    let symbols = all_symbols(store, app)?;
    let mut direct = scores(&symbols, query);
    let linked = endpoint_symbols(store, app, query)?;
    for (at, symbol) in symbols.iter().enumerate() {
        if linked.contains(&symbol.uid) {
            *direct.entry(at).or_default() += ENDPOINT_BOOST;
        }
    }
    let named = terms(query).iter().any(|term| {
        direct
            .keys()
            .any(|at| match_of(&symbols[*at], term) >= EXACT_NAME)
    });
    if needs_name {
        // 미리 넣을 때는 주석만 맞은 심볼을 싣지 않는다(한글 낱말은 주석에 흔해 헛짚는다).
        let asked = terms(query);
        direct.retain(|at, _| {
            linked.contains(&symbols[*at].uid)
                || asked
                    .iter()
                    .any(|term| match_of(&symbols[*at], term) >= NAME_WORD)
        });
    }
    let folder = folder_of(app, &symbols, query);
    let schema = schema_section(store, app, query, needs_name)?;
    if let Some(folder) = &folder {
        // 폴더를 물었으면 그 안의 것만, 낱말이 맞지 않은 심볼도 후보로 둔다.
        direct.retain(|at, _| is_under(app, &symbols[*at], folder));
        for (at, symbol) in symbols.iter().enumerate() {
            if is_under(app, symbol, folder) {
                direct.entry(at).or_default();
            }
        }
    }
    let is_named = named || folder.is_some() || !schema.is_empty();
    if (direct.is_empty() && schema.is_empty()) || (needs_name && !is_named) {
        return Ok(None);
    }
    let candidates: Vec<&Symbol> = match &folder {
        Some(_) => round_robin(&symbols, &direct),
        None => {
            // 흐름은 대개 두 단계 이상 이어진다: 상위 심볼이 부르는 것, 그리고 그것이 부르는 것.
            let seeds: Vec<(usize, f64)> = ranked(&direct).into_iter().take(SEEDS).collect();
            let reached = with_neighbors(store, &symbols, &mut direct, &seeds)?;
            let next: Vec<(usize, f64)> = reached.into_iter().take(SEEDS).collect();
            with_neighbors(store, &symbols, &mut direct, &next)?;
            ranked(&direct)
                .iter()
                .map(|(at, _)| &symbols[*at])
                .collect()
        }
    };
    let mut chosen: Vec<&Symbol> = Vec::new();
    for symbol in candidates {
        if !chosen.iter().any(|picked| picked.overlaps(symbol)) {
            chosen.push(symbol);
        }
    }
    let lines_for = |rank: usize| match (folder.is_some(), rank < SEEDS) {
        (true, _) => FOLDER_SYMBOL_LINES,
        (false, true) => SYMBOL_MAX_LINES * SEED_LINES_FACTOR,
        (false, false) => SYMBOL_MAX_LINES,
    };
    let uids: Vec<&str> = chosen.iter().map(|symbol| symbol.uid.as_str()).collect();
    let users = users_of(store, &uids)?;
    let noted = note_search::matching(store, app, query, NOTE_WORDS, NOTES_SHOWN)?;
    let notes = match noted.is_empty() {
        true => String::new(),
        false => note_search::render(store, app, &noted)?,
    };
    let fixed =
        notes.chars().count() + schema.chars().count() + FOOTER.chars().count() + REST_SHOWN * 80;
    let budget = max_chars.saturating_sub(fixed);
    let asked = terms(query);
    let (shown, rest) = rendered(app, &chosen, &users, budget, &lines_for, &asked);
    let more = match rest.is_empty() {
        true => String::new(),
        false => format!(
            "\n본문을 싣지 않은 관련 심볼: {}\n",
            rest.iter()
                .take(REST_SHOWN)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    Ok(Some(format!("{notes}{schema}{shown}{more}\n{FOOTER}")))
}

/// 질문이나 이름 묶음에 맞는 심볼들의 본문.
pub fn explore(store: &mut Store, app: &AppRef, query: &str) -> Result<String> {
    Ok(explore_within(store, app, query, EXPLORE_MAX_CHARS, false)?
        .unwrap_or_else(|| NOTHING.to_string()))
}
