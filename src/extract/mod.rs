//! 소스에서 사실을 뽑는다. 파일 걷기와 레포 하나 추출의 진입점.

pub mod python;
mod python_routes;
pub mod sql;
mod tree;

use anyhow::{Context, Result};
use ignore::WalkBuilder;
use std::path::Path;

/// 추출 대상 확장자.
pub const SOURCE_EXTENSIONS: [&str; 4] = ["py", "ts", "tsx", "sql"];

/// `.gitignore` 에 없어도 항상 건너뛰는 폴더.
const SKIPPED_DIRS: [&str; 5] = ["node_modules", ".venv", "venv", "__pycache__", "target"];

/// 추출 대상 파일의 레포 기준 경로(`/` 구분, 정렬).
pub fn walk(root: &Path) -> Result<Vec<String>> {
    let walker = WalkBuilder::new(root)
        // 상위 폴더의 .gitignore 는 읽지 않는다. 홈 레포가 하위 레포 폴더를
        // 통째로 무시하는 구성(english-note)에서 레포 전체가 빠지기 때문이다.
        .parents(false)
        .require_git(false)
        .filter_entry(|entry| {
            !SKIPPED_DIRS
                .iter()
                .any(|dir| entry.file_name().to_str() == Some(dir))
        })
        .build();
    let mut files = Vec::new();
    for entry in walker {
        let entry = entry.with_context(|| format!("{} 를 걷는 중 오류", root.display()))?;
        let path = entry.path();
        if !path.is_file() || !has_source_extension(path) {
            continue;
        }
        let relative = path.strip_prefix(root).unwrap_or(path);
        files.push(relative.to_string_lossy().replace('\\', "/"));
    }
    files.sort();
    Ok(files)
}

fn has_source_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| SOURCE_EXTENSIONS.contains(&ext))
}
