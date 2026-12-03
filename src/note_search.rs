//! 기록을 본문의 낱말로 찾는다. 요청에 파일 경로가 없어도 쌓인 기록이 닿게 한다.

use crate::notes::{views, NoteView};
use crate::registry::{app_akey, AppRef};
use crate::store::{int, list, params, s, text, Store};
use anyhow::Result;
use std::collections::HashMap;

/// 이보다 짧은 낱말은 찾지 않는다.
const WORD_MIN_CHARS: usize = 2;
/// 한글 낱말은 조사·어미가 붙으므로 이 길이까지 뒤를 잘라 가며 찾는다.
const STEM_MIN_CHARS: usize = 2;

/// 질의를 낱말로 자른다(소문자, 중복 없음).
fn words(query: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for word in query.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
        let word = word.to_lowercase();
        if word.chars().count() >= WORD_MIN_CHARS && !found.contains(&word) {
            found.push(word);
        }
    }
    found
}

/// 낱말이 글에 나오나. 한글 낱말은 뒤(조사·어미)를 잘라 가며 본다.
pub(crate) fn mentions(haystack: &str, word: &str) -> bool {
    if word.is_ascii() {
        return haystack.contains(word);
    }
    let chars: Vec<char> = word.chars().collect();
    (STEM_MIN_CHARS..=chars.len())
        .rev()
        .any(|len| haystack.contains(&chars[..len].iter().collect::<String>()))
}

/// 이 앱의 레포나 앱 자체에 붙은 모든 기록.
fn all_notes(store: &mut Store, app: &AppRef) -> Result<Vec<NoteView>> {
    let app_key = app_akey(&app.name);
    let rows = store.run(
        "MATCH (n:Note)-[:ABOUT]->(t:Anchor) \
         RETURN n.id, n.kind, n.text, n.created_at, t.key ORDER BY n.created_at, n.id, t.key",
        Default::default(),
    )?;
    let ours: Vec<_> = rows
        .into_iter()
        .filter(|row| {
            let key = text(&row[4]);
            key == app_key
                || app
                    .repos
                    .iter()
                    .any(|repo| key.starts_with(&format!("{}|", repo.project)))
        })
        .collect();
    Ok(views(&ours))
}

/// 질의의 낱말이 `min_words` 개 이상 나오는 기록을, 드문 낱말이 많이 맞은 순으로 `limit` 개.
pub(crate) fn matching(
    store: &mut Store,
    app: &AppRef,
    query: &str,
    min_words: usize,
    limit: usize,
) -> Result<Vec<NoteView>> {
    let words = words(query);
    let notes = all_notes(store, app)?;
    let texts: Vec<String> = notes
        .iter()
        .map(|note| format!("{} {}", note.text, note.targets.join(" ")).to_lowercase())
        .collect();
    // 어느 기록에나 나오는 낱말(설명, 흐름 …)은 가볍게, 드문 낱말은 무겁게 센다.
    let weights: Vec<f64> = words
        .iter()
        .map(|word| {
            let holders = texts.iter().filter(|text| mentions(text, word)).count();
            (1.0 + notes.len() as f64 / holders.max(1) as f64).ln()
        })
        .collect();
    let mut scored: Vec<(f64, &NoteView)> = notes
        .iter()
        .zip(&texts)
        .filter_map(|(note, text)| {
            let hits: Vec<f64> = words
                .iter()
                .zip(&weights)
                .filter(|(word, _)| mentions(text, word))
                .map(|(_, weight)| *weight)
                .collect();
            (hits.len() >= min_words.min(words.len()).max(1)).then(|| (hits.iter().sum(), note))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(scored
        .into_iter()
        .take(limit)
        .map(|(_, note)| note.clone())
        .collect())
}

/// 기록들을, 심볼 대상마다 지금 그래프의 줄 범위를 붙여 보여 준다(확인할 때 그 범위만 읽게 한다).
pub(crate) fn render(store: &mut Store, app: &AppRef, notes: &[NoteView]) -> Result<String> {
    let names: Vec<String> = notes
        .iter()
        .flat_map(|note| note.targets.iter())
        .filter(|target| target.contains("::"))
        .cloned()
        .collect();
    let rows = store.run(
        "MATCH (n:Extracted {app: $app}) WHERE n.kind = 'Symbol' AND n.name IN $names \
         RETURN n.name, n.line, n.end_line",
        params([
            ("app", s(&app.uid)),
            ("names", list(names.iter().map(|name| s(name)).collect())),
        ]),
    )?;
    let ranges: HashMap<String, String> = rows
        .iter()
        .map(|row| {
            (
                text(&row[0]),
                format!(" :{}-{}", int(&row[1]), int(&row[2])),
            )
        })
        .collect();
    let lines: String = notes
        .iter()
        .map(|note| {
            let targets: Vec<String> = note
                .targets
                .iter()
                .map(|target| format!("{target}{}", ranges.get(target).map_or("", String::as_str)))
                .collect();
            format!("  [{}] {} ({})\n", note.kind, note.text, targets.join(", "))
        })
        .collect();
    Ok(format!("기록\n{lines}"))
}
