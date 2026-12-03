//! 소스에서 사실을 뽑는다. 파일 걷기와 레포 하나 추출의 진입점.

pub mod python;
mod python_routes;
mod python_symbols;
pub mod resolve;
pub mod rust;
mod rust_refs;
mod rust_symbols;
pub mod sql;
mod tree;
pub mod typescript;
mod typescript_calls;
mod typescript_commonjs;
mod typescript_symbols;
mod typescript_wrappers;

use crate::model::{KnownTables, RepoFacts, Schema};
use anyhow::{Context, Result};
use ignore::WalkBuilder;
use std::path::Path;

/// 추출 대상 확장자.
pub const SOURCE_EXTENSIONS: [&str; 9] =
    ["py", "ts", "tsx", "js", "jsx", "mjs", "cjs", "rs", "sql"];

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
    let real_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut files = Vec::new();
    for entry in walker {
        let entry = entry.with_context(|| format!("{} 를 걷는 중 오류", root.display()))?;
        let path = entry.path();
        if !path.is_file() || !has_source_extension(path) {
            continue;
        }
        // 레포 밖을 가리키는 링크는 이 레포의 코드가 아니다(밖의 파일 내용을 내보내지 않는다).
        let leaves_repo = entry.path_is_symlink()
            && !path
                .canonicalize()
                .is_ok_and(|real| real.starts_with(&real_root));
        if leaves_repo {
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

/// 레포 하나의 DDL 만 읽는다. 인덱서가 앱 전체의 테이블 목록을 먼저 만들 때 쓴다.
pub fn schema_of(root: &Path) -> Result<Schema> {
    Ok(sql::read_schema(root, &walk(root)?).0)
}

/// 레포 하나를 추출한다.
pub fn repo(root: &Path, known: &KnownTables) -> Result<RepoFacts> {
    let files = walk(root)?;
    let (schema, problems) = sql::read_schema(root, &files);
    let sql_facts = RepoFacts {
        files: files
            .iter()
            .filter(|f| f.ends_with(".sql"))
            .cloned()
            .collect(),
        schema,
        problems,
        ..RepoFacts::default()
    };
    Ok(sql_facts
        .merge(python::extract(root, &files, known))
        .merge(rust::extract(root, &files, known))
        .merge(typescript::extract(root, &files)))
}
