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

use real_graph::index::{self, IndexSummary};
use real_graph::registry::{self, AppRef};
use real_graph::store::{Store, LOCK_TIMEOUT};

/// 픽스처를 등록·인덱싱한 쓰기 스토어와 앱.
pub fn indexed(dir: &TempDir) -> (Store, AppRef, IndexSummary) {
    let mut store = Store::open_write(&dir.path().join("home"), LOCK_TIMEOUT).unwrap();
    let spec = registry::discover(&app_root(dir)).unwrap();
    let app = registry::save(&mut store, &spec).unwrap();
    let summary = index::index_app(&mut store, &app).unwrap();
    let app = registry::app_for(&mut store, &app_root(dir))
        .unwrap()
        .unwrap();
    (store, app, summary)
}
