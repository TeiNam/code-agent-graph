//! 심볼 하나의 본문만 돌려준다. 함수 하나를 보려고 파일을 통째로 읽지 않게 한다.

use crate::graph::{symbol_name, uid};
use crate::impact::{parse_target, repo_path, Target};
use crate::registry::AppRef;
use crate::store::{int, params, s, Store};
use anyhow::{bail, Context, Result};
use std::path::Path;

/// 한 심볼에서 돌려주는 최대 줄 수.
pub const MAX_LINES: usize = 300;

fn body(store: &mut Store, app: &AppRef, cwd: &Path, raw: &str) -> Result<String> {
    let Target::Symbol { repo, path, name } = parse_target(store, app, cwd, raw)? else {
        bail!(
            "'{raw}' 은(는) 심볼이 아닙니다. `파일::심볼` 로 주세요(파일 전체는 Read 로 읽습니다)."
        );
    };
    let root = repo_path(app, &repo);
    let rows = store.run(
        "MATCH (n:Symbol {uid: $uid}) RETURN n.line, n.end_line",
        params([("uid", s(&uid(&root, "Symbol", &symbol_name(&path, &name))))]),
    )?;
    let row = rows.first().context("심볼의 줄 범위를 찾지 못했습니다")?;
    let first = int(&row[0]).max(1) as usize;
    let last = (int(&row[1]) as usize).max(first);
    let file = Path::new(&root).join(&path);
    let text = std::fs::read_to_string(&file)
        .with_context(|| format!("{} 을(를) 읽을 수 없습니다", file.display()))?;
    let lines: String = text
        .lines()
        .enumerate()
        .skip(first - 1)
        .take((last + 1 - first).min(MAX_LINES))
        .map(|(index, line)| format!("{:<4}{line}\n", index + 1))
        .collect();
    let cut = match (last + 1 - first).checked_sub(MAX_LINES) {
        Some(more) if more > 0 => format!("… {more}줄 더 있습니다. Read 로 이어서 읽으세요.\n"),
        _ => String::new(),
    };
    Ok(format!(
        "{repo}/{}  :{first}-{last}\n{lines}{cut}",
        symbol_name(&path, &name)
    ))
}

/// 심볼들의 본문. 하나라도 찾지 못하면 오류다.
pub fn source(store: &mut Store, app: &AppRef, cwd: &Path, targets: &[String]) -> Result<String> {
    if targets.is_empty() {
        bail!("본문을 볼 `파일::심볼` 을 하나 이상 주세요");
    }
    let bodies = targets
        .iter()
        .map(|raw| body(store, app, cwd, raw))
        .collect::<Result<Vec<String>>>()?;
    Ok(bodies.join("\n"))
}
