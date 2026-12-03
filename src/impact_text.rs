//! 대상 이름을 텍스트로 찾아, 그래프 목록에 없는 줄만 돌려준다.
//!
//! 에이전트는 `impact` 결과를 받고도 같은 이름을 다시 grep 해 확인한다(측정에서 매번 그랬다).
//! 그 확인을 여기서 대신 해서, 빠진 것이 없다는 근거와 목록 밖의 줄을 함께 준다.

use crate::impact::ImpactReport;
use crate::impact_brief::{file_of, Roots};
use std::collections::{BTreeMap, BTreeSet};

/// 목록 밖의 줄을 이만큼까지 보여 준다. 넘으면 흔한 이름이라 개수만 적는다.
const OTHERS_SHOWN: usize = 30;
/// 코드 한 줄에서 보여 주는 글자 수.
const CODE_CHARS: usize = 110;

/// `파일::Class.method` 의 `method`. 심볼이 아니면 `None`.
fn short_name(target: &str) -> Option<&str> {
    let (_, symbol) = target.split_once("::")?;
    symbol.rsplit('.').next().filter(|name| !name.is_empty())
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// 줄에 이름이 낱말로(다른 식별자의 일부가 아니게) 나오나.
pub(crate) fn mentions(line: &str, name: &str) -> bool {
    line.match_indices(name).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        let after = line[at + name.len()..].chars().next();
        !before.is_some_and(is_word) && !after.is_some_and(is_word)
    })
}

/// 목록 밖의 줄: 레포 → 파일 → (줄, 코드).
type Others = BTreeMap<String, BTreeMap<String, Vec<(u32, String)>>>;

fn listed(others: &Others) -> String {
    let mut out = String::new();
    for (repo, files) in others {
        out.push_str(&format!("  {repo}\n"));
        for (file, lines) in files {
            out.push_str(&format!("    {file}\n"));
            for (line, code) in lines {
                out.push_str(&format!("      :{line}  | {code}\n"));
            }
        }
    }
    out
}

/// 심볼 대상이면 텍스트 확인 결과. 아니면 빈 문자열.
pub(crate) fn section(report: &ImpactReport, roots: &Roots) -> String {
    let Some(name) = short_name(&report.target) else {
        return String::new();
    };
    if roots.is_empty() {
        return String::new();
    }
    let in_list: BTreeSet<(&str, &str, u32)> = report
        .dependents
        .iter()
        .filter_map(|hit| Some((hit.repo.as_str(), file_of(hit), hit.line?)))
        .collect();
    let (mut covered, mut outside) = (0usize, 0usize);
    let mut others = Others::new();
    for (repo, root) in roots {
        // 읽지 못하는 레포·파일은 건너뛴다: 이 확인은 보조 근거다.
        for file in crate::extract::walk(root).unwrap_or_default() {
            let Ok(text) = std::fs::read_to_string(root.join(&file)) else {
                continue;
            };
            for (index, line) in text.lines().enumerate() {
                if !mentions(line, name) {
                    continue;
                }
                let number = index as u32 + 1;
                if in_list.contains(&(repo.as_str(), file.as_str(), number)) {
                    covered += 1;
                    continue;
                }
                outside += 1;
                let code = line.trim().chars().take(CODE_CHARS).collect();
                let files = others.entry(repo.clone()).or_default();
                files.entry(file.clone()).or_default().push((number, code));
            }
        }
    }
    let head = format!(
        "텍스트 확인: `{name}` 가 나오는 줄 {}개 = 위 목록 {covered}",
        covered + outside
    );
    match outside {
        0 => format!("{head}. 그 밖에는 없다(다시 grep 하지 않아도 된다).\n"),
        more if more > OTHERS_SHOWN => format!(
            "{head} + 그 밖 {more} (흔한 이름이라 텍스트로는 가려낼 수 없다. 위 목록을 믿고, 의심되는 파일만 범위를 좁혀 확인한다)\n"
        ),
        more => format!(
            "{head} + 그 밖 {more} (아래. 정의·import·주석이거나 같은 호출자 안의 다른 줄이다. 다시 grep 하지 않아도 된다)\n{}",
            listed(&others)
        ),
    }
}
