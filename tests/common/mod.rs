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

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Output, Stdio};

fn cli(home: &Path, cwd: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_real-graph"));
    command.env("REAL_GRAPH_HOME", home).current_dir(cwd);
    command
}

/// `real-graph <args>` 를 실행한다.
pub fn run_cli(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    cli(home, cwd).args(args).output().unwrap()
}

/// `real-graph serve` 에 JSON-RPC 줄을 써 넣고, `id` 가 있는 요청 수만큼 응답을 읽는다.
pub fn mcp_session(home: &Path, cwd: &Path, lines: &[&str]) -> Vec<serde_json::Value> {
    let mut child = cli(home, cwd)
        .arg("serve")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut replies = Vec::new();
    for line in lines {
        writeln!(stdin, "{line}").unwrap();
        stdin.flush().unwrap();
        if line.contains("\"id\"") {
            let mut reply = String::new();
            stdout.read_line(&mut reply).unwrap();
            replies.push(serde_json::from_str(&reply).unwrap());
        }
    }
    drop(stdin);
    child.wait().unwrap();
    replies
}

/// (경로, 내용) 목록으로 임시 레포를 만든다.
pub fn tree(files: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, content) in files {
        let target = dir.path().join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, content).unwrap();
    }
    dir
}
