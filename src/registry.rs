//! 앱·레포 등록과 조회, 프로젝트 식별.

use crate::store::{i, list, params, s, text, Params, Store};
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

const REPOS_FILE: &str = "repos.txt";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSpec {
    pub name: String,
    pub path: PathBuf,
    pub remote: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSpec {
    pub uid: String,
    pub name: String,
    /// 묶음 앱(`group`)은 루트가 없다.
    pub root: Option<PathBuf>,
    pub repos: Vec<RepoSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRef {
    pub name: String,
    pub path: PathBuf,
    pub project: String,
    pub head_commit: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRef {
    pub uid: String,
    pub name: String,
    pub repos: Vec<RepoRef>,
}

/// `git -C <path> <args>` 의 출력. 실패하면 `None`.
pub fn git(path: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    (output.status.success() && !text.trim().is_empty()).then(|| text.trim().to_string())
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string())
}

fn absolute(path: &Path) -> Result<PathBuf> {
    path.canonicalize()
        .with_context(|| format!("{} 를 찾을 수 없습니다", path.display()))
}

/// 경로를 앱으로 읽는다: `repos.txt` 가 있는 홈 폴더, 또는 git 레포 하나.
pub fn discover(path: &Path) -> Result<AppSpec> {
    let root = absolute(path)?;
    let repos = if root.join(REPOS_FILE).is_file() {
        repos_from_file(&root)?
    } else if root.join(".git").exists() {
        vec![RepoSpec {
            name: folder_name(&root),
            remote: git(&root, &["remote", "get-url", "origin"]),
            path: root.clone(),
        }]
    } else {
        bail!(
            "{} 는 repos.txt 도 없고 git 레포도 아닙니다",
            root.display()
        );
    };
    Ok(AppSpec {
        uid: root.to_string_lossy().to_string(),
        name: folder_name(&root),
        root: Some(root),
        repos,
    })
}

fn repos_from_file(root: &Path) -> Result<Vec<RepoSpec>> {
    let listing = std::fs::read_to_string(root.join(REPOS_FILE))
        .with_context(|| format!("{REPOS_FILE} 을 읽을 수 없습니다"))?;
    listing
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let mut fields = line.split_whitespace();
            let folder = fields.next().unwrap_or_default();
            let path = root.join(folder);
            if !path.is_dir() {
                bail!("{folder} 가 없습니다. bootstrap 을 먼저 실행하세요");
            }
            let remote = fields
                .next()
                .map(str::to_string)
                .or_else(|| git(&path, &["remote", "get-url", "origin"]));
            Ok(RepoSpec {
                name: folder.to_string(),
                path,
                remote,
            })
        })
        .collect()
}

/// 떨어져 있는 레포 폴더들을 한 앱으로 묶는다.
pub fn group(name: &str, paths: &[PathBuf]) -> Result<AppSpec> {
    if name.trim().is_empty() || paths.is_empty() {
        bail!("앱 이름과 레포 경로가 하나 이상 필요합니다");
    }
    let repos = paths
        .iter()
        .map(|path| {
            let path = absolute(path)?;
            Ok(RepoSpec {
                name: folder_name(&path),
                remote: git(&path, &["remote", "get-url", "origin"]),
                path,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(AppSpec {
        uid: format!("group:{name}"),
        name: name.to_string(),
        root: None,
        repos,
    })
}

/// 체크아웃이 달라도 같은 프로젝트 식별자: 원격 URL, 없으면 경로.
pub fn project_of(repo: &RepoSpec) -> String {
    match &repo.remote {
        Some(remote) => remote
            .trim_end_matches('/')
            .trim_end_matches(".git")
            .to_string(),
        None => repo.path.to_string_lossy().to_string(),
    }
}

/// 앱과 레포를 저장한다. 같은 `uid` 로 다시 저장하면 레포 목록을 교체한다.
pub fn save(store: &mut Store, app: &AppSpec) -> Result<AppRef> {
    let paths: Vec<_> = app
        .repos
        .iter()
        .map(|repo| s(&repo.path.to_string_lossy()))
        .collect();
    let root = app
        .root
        .as_ref()
        .map(|root| root.to_string_lossy().to_string())
        .unwrap_or_default();
    // 노드 uid 가 레포 경로로 시작하므로 한 경로가 두 앱에 들어가면 그래프가 섞인다.
    let taken = store.run(
        "MATCH (a:App)-[:HAS_REPO]->(r:Repo) WHERE r.uid IN $paths AND a.uid <> $uid \
         RETURN r.uid, a.name LIMIT 1",
        params([("uid", s(&app.uid)), ("paths", list(paths.clone()))]),
    )?;
    if let Some(row) = taken.first() {
        bail!(
            "{} 는 이미 앱 {} 에 속해 있습니다. 한 레포는 한 앱에만 등록할 수 있습니다.",
            text(&row[0]),
            text(&row[1])
        );
    }
    store.transaction(|store| {
        store.run(
            "MERGE (a:App {uid: $uid}) SET a.name = $name, a.root = $root, a.akey = $akey",
            params([
                ("uid", s(&app.uid)),
                ("name", s(&app.name)),
                ("root", s(&root)),
                ("akey", s(&app_akey(&app.name))),
            ]),
        )?;
        store.run(
            "MATCH (:App {uid: $uid})-[:HAS_REPO]->(r:Repo) WHERE NOT r.uid IN $paths \
             DETACH DELETE r",
            params([("uid", s(&app.uid)), ("paths", list(paths))]),
        )?;
        for (position, repo) in app.repos.iter().enumerate() {
            save_repo(store, &app.uid, position, repo)?;
        }
        Ok(())
    })?;
    app_by_uid(store, &app.uid)?.context("저장한 앱을 다시 읽지 못했습니다")
}

fn save_repo(store: &mut Store, app_uid: &str, position: usize, repo: &RepoSpec) -> Result<()> {
    let project = project_of(repo);
    store.run(
        "MATCH (a:App {uid: $app}) MERGE (r:Repo {uid: $path}) \
         ON CREATE SET r.fingerprint = '', r.head_commit = '', r.indexed_at = 0 \
         SET r.name = $name, r.project = $project, r.app = $app, r.position = $position, \
             r.akey = $akey \
         MERGE (a)-[:HAS_REPO]->(r)",
        params([
            ("app", s(app_uid)),
            ("path", s(&repo.path.to_string_lossy())),
            ("name", s(&repo.name)),
            ("project", s(&project)),
            ("position", i(position as i64)),
            ("akey", s(&repo_akey(&project))),
        ]),
    )?;
    Ok(())
}

pub fn app_akey(name: &str) -> String {
    format!("app:{name}|App|")
}

pub fn repo_akey(project: &str) -> String {
    format!("{project}|Repo|")
}

fn app_by_uid(store: &mut Store, uid: &str) -> Result<Option<AppRef>> {
    let apps = store.run(
        "MATCH (a:App {uid: $uid}) RETURN a.name",
        params([("uid", s(uid))]),
    )?;
    let Some(app) = apps.first() else {
        return Ok(None);
    };
    let repos = store.run(
        "MATCH (:App {uid: $uid})-[:HAS_REPO]->(r:Repo) \
         RETURN r.name, r.uid, r.project, r.head_commit, r.fingerprint ORDER BY r.position",
        params([("uid", s(uid))]),
    )?;
    Ok(Some(AppRef {
        uid: uid.to_string(),
        name: text(&app[0]),
        repos: repos
            .iter()
            .map(|row| RepoRef {
                name: text(&row[0]),
                path: PathBuf::from(text(&row[1])),
                project: text(&row[2]),
                head_commit: text(&row[3]),
                fingerprint: text(&row[4]),
            })
            .collect(),
    }))
}

/// `cwd` 가 속한 앱: 가장 깊은 레포, 없으면 가장 깊은 앱 루트.
pub fn app_for(store: &mut Store, cwd: &Path) -> Result<Option<AppRef>> {
    let cwd = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
    let by_repo = store.run("MATCH (r:Repo) RETURN r.uid, r.app", Params::new())?;
    let by_root = store.run(
        "MATCH (a:App) WHERE a.root <> '' RETURN a.root, a.uid",
        Params::new(),
    )?;
    let deepest = |rows: &[Vec<crate::store::Value>]| {
        rows.iter()
            .map(|row| (text(&row[0]), text(&row[1])))
            .filter(|(path, _)| cwd.starts_with(path))
            .max_by_key(|(path, _)| path.len())
            .map(|(_, uid)| uid)
    };
    match deepest(&by_repo).or_else(|| deepest(&by_root)) {
        Some(uid) => app_by_uid(store, &uid),
        None => Ok(None),
    }
}

pub fn app_named(store: &mut Store, name: &str) -> Result<Option<AppRef>> {
    let rows = store.run(
        "MATCH (a:App {name: $name}) RETURN a.uid ORDER BY a.uid",
        params([("name", s(name))]),
    )?;
    match rows.as_slice() {
        [] => Ok(None),
        [only] => app_by_uid(store, &text(&only[0])),
        many => {
            let roots: Vec<String> = many.iter().map(|row| text(&row[0])).collect();
            bail!("이름이 {name} 인 앱이 여러 개입니다: {}", roots.join(", "))
        }
    }
}
