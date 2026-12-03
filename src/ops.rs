//! CLI 와 MCP 가 함께 쓰는 명령. 스토어를 열고 닫는 유일한 곳이다.
//!
//! 모든 명령은 요청마다 스토어를 열고 닫는다. 오래 쥐는 핸들이 없다.
// shortcut: 조회마다 스토어를 다시 연다(스냅샷 로드 + WAL 재생). 여는 시간이 문제가
// 되면 MCP 서버가 OpenMode::Follow 핸들을 계속 쥐도록 바꾼다.

use crate::impact::{self, notes_section, Target};
use crate::index::{self, IndexSummary};
use crate::note_search;
use crate::notes::{self, NoteKind};
use crate::registry::{self, AppRef, AppSpec};
use crate::store::{Busy, Store, LOCK_TIMEOUT};
use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 조회 중 재인덱싱이 쓰기 잠금을 기다리는 한도.
pub const REFRESH_WAIT: Duration = Duration::from_secs(2);

/// `search` 가 보여 주는 기록 수.
const SEARCH_NOTES: usize = 10;
const NOT_REGISTERED: &str =
    "이 폴더는 등록된 앱이 아닙니다. 앱 루트에서 `real-graph add .` 를 실행하세요.";

fn pick_app(store: &mut Store, cwd: &Path, app: Option<&str>) -> Result<AppRef> {
    let found = match app {
        Some(name) => registry::app_named(store, name)?,
        None => registry::app_for(store, cwd)?,
    };
    found.ok_or_else(|| anyhow!(NOT_REGISTERED))
}

fn render_summary(app: &str, summary: &IndexSummary) -> String {
    format!(
        "앱 {app} 인덱싱 완료\n  파일 {}\n  심볼 {}\n  엔드포인트 {}\n  테이블 {}\n  짝지은 호출 {}/{}\n  문제 {}개 (`real-graph status` 로 확인)\n",
        summary.files,
        summary.symbols,
        summary.endpoints,
        summary.tables,
        summary.matched_calls,
        summary.api_calls,
        summary.problems
    )
}

fn register(home: &Path, spec: &AppSpec) -> Result<String> {
    let mut store = Store::open_write(home, LOCK_TIMEOUT)?;
    let app = registry::save(&mut store, spec)?;
    let summary = index::index_app(&mut store, &app)?;
    store.close()?;
    Ok(render_summary(&app.name, &summary))
}

/// 경로를 앱으로 등록하고 곧바로 인덱싱한다.
pub fn add(home: &Path, path: &Path) -> Result<String> {
    register(home, &registry::discover(path)?)
}

/// 떨어져 있는 레포들을 한 앱으로 묶어 등록한다.
pub fn add_group(home: &Path, name: &str, paths: &[PathBuf]) -> Result<String> {
    register(home, &registry::group(name, paths)?)
}

pub fn index(home: &Path, cwd: &Path, app: Option<&str>) -> Result<String> {
    let mut store = Store::open_write(home, LOCK_TIMEOUT)?;
    let app = pick_app(&mut store, cwd, app)?;
    let summary = index::index_app(&mut store, &app)?;
    store.close()?;
    Ok(render_summary(&app.name, &summary))
}

/// 읽기 전용 스토어, 앱, 재인덱싱하지 못해 낡은 채인 레포 이름.
struct Fresh {
    store: Store,
    app: AppRef,
    stale: Vec<String>,
}

fn open_read(home: &Path) -> Result<Store> {
    Store::open_read(home)?.ok_or_else(|| anyhow!(NOT_REGISTERED))
}

/// 낡은 레포가 있으면 재인덱싱한 뒤 읽기 전용으로 연다. 쓰기 잠금을 못 얻으면 낡은 채로 답한다.
fn fresh(home: &Path, cwd: &Path, app: Option<&str>) -> Result<Fresh> {
    let mut store = open_read(home)?;
    let found = pick_app(&mut store, cwd, app)?;
    if index::stale_repos(&found).is_empty() {
        return Ok(Fresh {
            store,
            app: found,
            stale: Vec::new(),
        });
    }
    drop(store);
    match Store::open_write(home, REFRESH_WAIT) {
        Ok(mut writer) => {
            index::index_app(&mut writer, &found)?;
            writer.close()?;
        }
        Err(error) if error.downcast_ref::<Busy>().is_some() => {}
        Err(error) => return Err(error),
    }
    let mut store = open_read(home)?;
    let app = pick_app(&mut store, cwd, app)?;
    let stale = index::stale_repos(&app);
    Ok(Fresh { store, app, stale })
}

fn stale_warning(stale: &[String]) -> String {
    stale
        .iter()
        .map(|name| {
            format!("⚠ 낡음: {name} — 인덱스가 현재 파일과 다릅니다. 이 레포는 직접 확인하세요.\n")
        })
        .collect()
}

fn impact_report(
    home: &Path,
    cwd: &Path,
    app: Option<&str>,
    target: &str,
) -> Result<(impact::ImpactReport, AppRef)> {
    let mut fresh = fresh(home, cwd, app)?;
    let target = impact::parse_target(&mut fresh.store, &fresh.app, cwd, target)?;
    let report = impact::impact(&mut fresh.store, &fresh.app, &target, fresh.stale)?;
    Ok((report, fresh.app))
}

/// 직접 의존하는 곳과 부르는 줄의 코드. 간접 의존은 요약한다.
pub fn impact(home: &Path, cwd: &Path, app: Option<&str>, target: &str) -> Result<String> {
    let (report, app) = impact_report(home, cwd, app, target)?;
    Ok(crate::impact_brief::render(&report, &roots_of(&app)))
}

fn roots_of(app: &AppRef) -> crate::impact_brief::Roots {
    app.repos
        .iter()
        .map(|repo| (repo.name.clone(), repo.path.clone()))
        .collect()
}

/// 직접 의존과 이름만 일치 전부, 간접 의존은 파일마다 개수.
pub fn impact_full(home: &Path, cwd: &Path, app: Option<&str>, target: &str) -> Result<String> {
    let (report, app) = impact_report(home, cwd, app, target)?;
    Ok(crate::impact_brief::render_full(&report, &roots_of(&app)))
}

pub fn source(home: &Path, cwd: &Path, app: Option<&str>, targets: &[String]) -> Result<String> {
    let mut fresh = fresh(home, cwd, app)?;
    let shown = crate::source::source(&mut fresh.store, &fresh.app, cwd, targets)?;
    Ok(stale_warning(&fresh.stale) + &shown)
}

/// 질문이나 이름 묶음에 맞는 심볼들의 본문.
pub fn explore(home: &Path, cwd: &Path, app: Option<&str>, query: &str) -> Result<String> {
    let mut fresh = fresh(home, cwd, app)?;
    let shown = crate::explore::explore(&mut fresh.store, &fresh.app, query)?;
    Ok(stale_warning(&fresh.stale) + &shown)
}

/// 프롬프트 훅용: 요청이 심볼 이름을 말할 때만 그 본문을 `max_chars` 안에서 돌려준다.
pub fn explore_named(
    home: &Path,
    cwd: &Path,
    query: &str,
    max_chars: usize,
) -> Result<Option<String>> {
    let mut fresh = fresh(home, cwd, None)?;
    crate::explore::explore_within(&mut fresh.store, &fresh.app, query, max_chars, true)
}

/// `cwd` 가 속한 등록된 앱의 이름.
pub fn app_name(home: &Path, cwd: &Path) -> Result<String> {
    let mut store = open_read(home)?;
    Ok(pick_app(&mut store, cwd, None)?.name)
}

pub fn outline(home: &Path, cwd: &Path, app: Option<&str>, target: &str) -> Result<String> {
    let mut fresh = fresh(home, cwd, app)?;
    let shown = crate::outline::outline(&mut fresh.store, &fresh.app, cwd, target)?;
    Ok(stale_warning(&fresh.stale) + &shown)
}

/// 대상마다 `one` 을 돌려 이어 붙인다. 하나뿐이면 오류를 그대로 내고, 여럿이면 실패한 대상만 오류로 적는다.
fn each(targets: &[String], one: impl Fn(&str) -> Result<String>) -> Result<String> {
    match targets {
        [] => anyhow::bail!("대상을 하나 이상 주세요"),
        [only] => one(only),
        many => Ok(many
            .iter()
            .map(|target| one(target).unwrap_or_else(|e| format!("대상: {target}\n  오류: {e}\n")))
            .collect::<Vec<String>>()
            .join("\n")),
    }
}

/// 여러 대상의 `impact` 를 한 번에.
pub fn impact_many(
    home: &Path,
    cwd: &Path,
    app: Option<&str>,
    targets: &[String],
    full: bool,
) -> Result<String> {
    let run = if full { impact_full } else { impact };
    each(targets, |target| run(home, cwd, app, target))
}

/// 여러 파일·폴더의 `outline` 을 한 번에.
pub fn outline_many(
    home: &Path,
    cwd: &Path,
    app: Option<&str>,
    targets: &[String],
) -> Result<String> {
    each(targets, |target| outline(home, cwd, app, target))
}

/// 파일 안에서 짧은 이름이 `short` 인 심볼들의 `impact` 대상 표기(`파일::Class.method`).
pub fn symbols_named(home: &Path, cwd: &Path, file: &str, short: &str) -> Result<Vec<String>> {
    let mut fresh = fresh(home, cwd, None)?;
    let names = crate::outline::symbols_named(&mut fresh.store, &fresh.app, cwd, file, short)?;
    Ok(names.iter().map(|name| format!("{file}::{name}")).collect())
}

pub fn search(home: &Path, cwd: &Path, app: Option<&str>, query: &str) -> Result<String> {
    let mut fresh = fresh(home, cwd, app)?;
    let hits = notes::search(&mut fresh.store, &fresh.app, query)?;
    let noted = note_search::matching(
        &mut fresh.store,
        &fresh.app,
        query,
        usize::MAX,
        SEARCH_NOTES,
    )?;
    let found = match (hits.is_empty(), noted.is_empty()) {
        (_, true) => notes::render_search(&hits),
        (true, false) => notes_section(&noted),
        (false, false) => notes::render_search(&hits) + "\n" + &notes_section(&noted),
    };
    Ok(stale_warning(&fresh.stale) + &found)
}

/// 요청의 낱말이 `min_words` 개 이상 맞는 기록(프롬프트 훅이 미리 넣는다). 없으면 `None`.
pub fn notes_matching(
    home: &Path,
    cwd: &Path,
    prompt: &str,
    min_words: usize,
    limit: usize,
) -> Result<Option<String>> {
    let mut fresh = fresh(home, cwd, None)?;
    let noted = note_search::matching(&mut fresh.store, &fresh.app, prompt, min_words, limit)?;
    if noted.is_empty() {
        return Ok(None);
    }
    note_search::render(&mut fresh.store, &fresh.app, &noted).map(Some)
}

pub fn status(home: &Path, cwd: &Path, app: Option<&str>) -> Result<String> {
    let mut fresh = fresh(home, cwd, app)?;
    let status = index::status(&mut fresh.store, &fresh.app)?;
    Ok(stale_warning(&fresh.stale) + &index::render_status(&status))
}

pub fn note(
    home: &Path,
    cwd: &Path,
    app: Option<&str>,
    targets: &[String],
    text: &str,
    kind: &str,
) -> Result<String> {
    let kind: NoteKind = kind.parse()?;
    if targets.is_empty() {
        bail!("기록을 붙일 대상을 하나 이상 주세요");
    }
    let mut store = Store::open_write(home, LOCK_TIMEOUT)?;
    let app = pick_app(&mut store, cwd, app)?;
    let parsed = targets
        .iter()
        .map(|raw| impact::parse_target(&mut store, &app, cwd, raw))
        .collect::<Result<Vec<Target>>>()?;
    let id = notes::add_note(&mut store, &app, &parsed, text, kind)?;
    store.close()?;
    Ok(format!("기록했습니다 (id: {id})"))
}

pub fn forget(home: &Path, id: &str) -> Result<String> {
    let mut store = Store::open_write(home, LOCK_TIMEOUT)?;
    let removed = notes::forget(&mut store, id)?;
    store.close()?;
    if !removed {
        bail!("id 가 {id} 인 기록이 없습니다");
    }
    Ok("지웠습니다".to_string())
}
