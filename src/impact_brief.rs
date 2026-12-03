//! `impact` 의 기본 출력: 직접 의존하는 곳만 부르는 줄의 코드와 함께, 나머지는 요약으로.
//!
//! 전체 탐색 결과(`impact::render`)는 줄마다 대상 경로를 되풀이하고 여러 단계를 모두 적어
//! 길다. 여기서는 에이전트가 다시 grep 하지 않아도 되게 코드 한 줄을 싣고 나머지를 줄인다.

use crate::impact::{coverage_head, coverage_section, notes_section, Hit, ImpactReport};
use crate::impact_symbols::Basis;
use crate::model::Confidence;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

/// 직접 의존으로 보는 단계 수.
const DIRECT_HOPS: u32 = 1;
/// 직접 의존에서 보여 주는 확정 연결의 최대 줄 수.
const DIRECT_SHOWN: usize = 80;
/// 보여 주는 이름만 일치의 수. 나머지는 개수만 적는다.
pub const NAME_ONLY_SHOWN: usize = 5;
/// 간접 의존에서 레포마다 적는 파일 수.
const INDIRECT_FILES_SHOWN: usize = 8;
/// 코드 한 줄에서 보여 주는 글자 수.
const CODE_CHARS: usize = 110;
const DEFAULT_RELATION: &str = "USES";

/// 레포 이름 → 레포 폴더. 부르는 줄의 코드를 읽는 데 쓴다.
pub type Roots = BTreeMap<String, PathBuf>;

/// 읽은 파일의 줄들.
#[derive(Default)]
struct Sources {
    files: HashMap<PathBuf, Vec<String>>,
}

impl Sources {
    fn line(&mut self, roots: &Roots, hit: &Hit) -> Option<String> {
        let path = roots.get(&hit.repo)?.join(file_of(hit));
        let lines = self.files.entry(path.clone()).or_insert_with(|| {
            std::fs::read_to_string(&path)
                .map(|text| text.lines().map(str::to_string).collect())
                .unwrap_or_default()
        });
        let text = lines.get(hit.line?.checked_sub(1)? as usize)?.trim();
        // 따옴표만 있는 줄(여러 줄 문자열의 시작)은 보여 줄 것이 없다.
        text.chars()
            .any(char::is_alphanumeric)
            .then(|| text.chars().take(CODE_CHARS).collect())
    }
}

fn is_code(hit: &Hit) -> bool {
    matches!(hit.label.as_str(), "File" | "Symbol")
}

pub(crate) fn file_of(hit: &Hit) -> &str {
    if hit.file.is_empty() {
        hit.name.split("::").next().unwrap_or(&hit.name)
    } else {
        &hit.file
    }
}

/// `via`(`USES → 파일::심볼 (함수)`)를 관계와 건너온 쪽으로 나눈다.
fn relation(hit: &Hit) -> (&str, &str) {
    let (rel, from) = hit
        .via
        .split_once(" → ")
        .or_else(|| hit.via.split_once(" ← "))
        .unwrap_or((&hit.via, ""));
    (rel, from.split(" (").next().unwrap_or(from))
}

fn marks(hit: &Hit) -> String {
    let basis = match hit.basis {
        Basis::Linked => "",
        Basis::NameOnly => " (이름만 일치)",
        Basis::UnknownImporter => " (심볼 미상)",
    };
    // 이름만 일치·심볼 미상은 그 표시가 이미 확신 낮음을 뜻한다.
    let is_low = hit.basis == Basis::Linked && hit.confidence == Confidence::Low;
    let low = if is_low { " (확신 낮음)" } else { "" };
    let unknown = if hit.column_unknown {
        " (컬럼 미상)"
    } else {
        ""
    };
    format!("{basis}{low}{unknown}")
}

/// 대상이 아닌 것을 거쳐 왔거나 사용이 아닌 관계면 그것을 적는다.
fn note_of(hit: &Hit, target: &str) -> String {
    let (rel, from) = relation(hit);
    let through = match from.rsplit("::").next() {
        Some(short) if !from.is_empty() && !target.ends_with(from) => format!(" → {short}"),
        _ => String::new(),
    };
    match (hit.basis, rel) {
        (Basis::Linked, DEFAULT_RELATION) if through.is_empty() => String::new(),
        (Basis::Linked, _) => format!("  {rel}{through}"),
        _ => through,
    }
}

fn code_line(hit: &Hit, target: &str, sources: &mut Sources, roots: &Roots) -> String {
    let symbol = match hit.name.split_once("::") {
        Some((_, symbol)) => symbol,
        None => "(파일 수준)",
    };
    let at = hit.line.map(|line| format!(":{line} ")).unwrap_or_default();
    let code = sources
        .line(roots, hit)
        .map(|code| format!("  | {code}"))
        .unwrap_or_default();
    format!(
        "      {at}{symbol}{}{}{code}\n",
        note_of(hit, target),
        marks(hit)
    )
}

fn other_line(hit: &Hit, target: &str) -> String {
    let place = match hit.line {
        // API 호출은 이름이 이미 `파일:줄` 이다.
        Some(line) if !hit.file.is_empty() && !hit.name.starts_with(&hit.file) => {
            format!("  {}:{line}", hit.file)
        }
        _ => String::new(),
    };
    format!(
        "    {}  [{}]{place}{}{}\n",
        hit.name,
        hit.label,
        note_of(hit, target),
        marks(hit)
    )
}

/// 레포 → 파일 순으로 묶은 직접 의존.
fn direct(hits: &[&Hit], report: &ImpactReport, roots: &Roots) -> String {
    let mut sources = Sources::default();
    let mut sorted = hits.to_vec();
    sorted.sort_by_key(|hit| {
        (
            repo_position(report, hit),
            !is_code(hit),
            file_of(hit),
            hit.line,
        )
    });
    let (mut repo, mut file) = ("", "");
    let mut out = String::new();
    for hit in sorted {
        if hit.repo != repo {
            (repo, file) = (&hit.repo, "");
            out.push_str(&format!("  {repo}\n"));
        }
        if !is_code(hit) {
            out.push_str(&other_line(hit, &report.target));
            continue;
        }
        if file_of(hit) != file {
            file = file_of(hit);
            out.push_str(&format!("    {file}\n"));
        }
        out.push_str(&code_line(hit, &report.target, &mut sources, roots));
    }
    out
}

fn repo_position(report: &ImpactReport, hit: &Hit) -> usize {
    let repos = &report.coverage.repos;
    repos
        .iter()
        .position(|repo| repo.name == hit.repo)
        .unwrap_or(repos.len())
}

/// 간접 의존: 레포별 개수와 파일 이름, 닿은 엔드포인트. `full` 이면 파일마다 한 줄에 개수를 적는다.
fn indirect(hits: &[&Hit], full: bool) -> String {
    let mut by_repo: BTreeMap<&str, (usize, BTreeMap<&str, usize>)> = BTreeMap::new();
    let mut endpoints = BTreeSet::new();
    for hit in hits {
        if hit.label == "Endpoint" {
            endpoints.insert(hit.name.as_str());
        }
        if is_code(hit) {
            let entry = by_repo.entry(&hit.repo).or_default();
            entry.0 += 1;
            *entry.1.entry(file_of(hit)).or_default() += 1;
        }
    }
    let mut out = String::new();
    for (repo, (count, files)) in by_repo {
        if full {
            out.push_str(&format!("  {repo} {count}곳\n"));
            for (file, hits) in &files {
                out.push_str(&format!("    {file} ({hits}곳)\n"));
            }
            continue;
        }
        let shown: Vec<&str> = files.keys().take(INDIRECT_FILES_SHOWN).copied().collect();
        let rest = match files.len() - shown.len() {
            0 => String::new(),
            more => format!(" 외 파일 {more}개"),
        };
        out.push_str(&format!("  {repo} {count}곳: {}{rest}\n", shown.join(", ")));
    }
    if !endpoints.is_empty() {
        let names: Vec<&str> = endpoints.into_iter().collect();
        out.push_str(&format!("  엔드포인트: {}\n", names.join(", ")));
    }
    out
}

fn dependents(report: &ImpactReport, roots: &Roots, full: bool) -> String {
    let (direct_shown, name_only_shown) = match full {
        true => (usize::MAX, usize::MAX),
        false => (DIRECT_SHOWN, NAME_ONLY_SHOWN),
    };
    let (near, far): (Vec<&Hit>, Vec<&Hit>) = report
        .dependents
        .iter()
        .partition(|hit| hit.hops <= DIRECT_HOPS);
    let (by_name, linked): (Vec<&Hit>, Vec<&Hit>) = near
        .into_iter()
        .partition(|hit| hit.basis == Basis::NameOnly);
    let shown: Vec<&Hit> = linked
        .iter()
        .take(direct_shown)
        .chain(by_name.iter().take(name_only_shown))
        .copied()
        .collect();
    let mut out = format!("직접 의존 {}곳 (고치면 함께 확인)\n", linked.len());
    out.push_str(&match shown.is_empty() {
        true => "  (없음)\n".to_string(),
        false => direct(&shown, report, roots),
    });
    if linked.len() > direct_shown {
        out.push_str(&format!("  … 외 {}곳\n", linked.len() - direct_shown));
    }
    if by_name.len() > name_only_shown {
        let more = by_name.len() - name_only_shown;
        out.push_str(&format!("  … 이름만 일치 {more}곳 더\n"));
    }
    if !far.is_empty() {
        out.push_str(&format!(
            "\n간접 의존 {}곳\n{}",
            far.len(),
            indirect(&far, full)
        ));
    }
    out
}

fn dependencies(report: &ImpactReport, full: bool) -> String {
    let near: Vec<&Hit> = report
        .dependencies
        .iter()
        .filter(|hit| full || hit.hops <= DIRECT_HOPS)
        .collect();
    if near.is_empty() {
        return "이 대상이 쓰는 것\n  (없음)\n".to_string();
    }
    let mut out = "이 대상이 쓰는 것\n".to_string();
    for hit in &near {
        let (rel, _) = relation(hit);
        let rel = if rel == DEFAULT_RELATION { "" } else { rel };
        let line = hit.line.map(|line| format!(":{line}")).unwrap_or_default();
        let shown = format!("  {}{line}  {rel}{}", hit.name, marks(hit));
        out.push_str(&format!("{}\n", shown.trim_end()));
    }
    let far = report.dependencies.len() - near.len();
    if far > 0 {
        out.push_str(&format!("  … 그 너머 {far}곳\n"));
    }
    out
}

/// 줄인 것이 있나: 간접 의존, 보여 주지 않은 직접 의존·이름만 일치.
fn is_cut(report: &ImpactReport) -> bool {
    let near = |hit: &&Hit| hit.hops <= DIRECT_HOPS;
    let by_name = |hit: &&Hit| hit.basis == Basis::NameOnly;
    let direct = report.dependents.iter().filter(near);
    report.dependents.iter().any(|hit| !near(&hit))
        || report.dependencies.iter().any(|hit| !near(&hit))
        || direct.clone().filter(by_name).count() > NAME_ONLY_SHOWN
        || direct.filter(|hit| !by_name(hit)).count() > DIRECT_SHOWN
}

/// 기본 출력: 직접 의존은 (`DIRECT_SHOWN` 곳까지) 전부, 나머지는 요약.
pub fn render(report: &ImpactReport, roots: &Roots) -> String {
    rendered(report, roots, false)
}

/// 줄이지 않은 출력: 직접 의존과 이름만 일치 전부, 간접 의존은 파일마다 개수.
pub fn render_full(report: &ImpactReport, roots: &Roots) -> String {
    rendered(report, roots, true)
}

fn rendered(report: &ImpactReport, roots: &Roots, full: bool) -> String {
    let hint = match !full && is_cut(report) {
        true => {
            "\n위 직접 의존이 전부다. 간접 의존의 파일 전체와 이름만 일치 전부만 full 로 본다.\n"
        }
        false => "",
    };
    [
        format!("대상: {}\n", report.target),
        dependents(report, roots, full) + &crate::impact_text::section(report, roots),
        dependencies(report, full),
        notes_section(&report.notes),
        // 앱 전체의 미해석 숫자는 이 대상과 무관하다. 기본 출력에는 커밋과 낡음만 싣는다.
        match full {
            true => coverage_section(&report.coverage),
            false => format!("{}{hint}", coverage_head(&report.coverage)),
        },
    ]
    .join("\n")
}
