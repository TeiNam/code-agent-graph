//! 통합 테스트 공용 도우미.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// `tests/fixtures/app` 을 임시 폴더의 `app/` 으로 복사한다.
pub fn fixture() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/app");
    copy_dir(&source, &dir.path().join("app"));
    dir
}

pub fn app_root(dir: &TempDir) -> PathBuf {
    dir.path().join("app").canonicalize().unwrap()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}
