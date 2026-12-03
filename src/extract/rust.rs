//! Rust 추출기: 모듈 경로와 `use` 해석, 심볼·참조, SQL 문자열.

use super::python_symbols::receiver_map;
use super::resolve::{resolve, Binding, ClassBase, FileScope, RawRef, RefKind};
use super::rust_refs::{collect, SqlText, Walk};
use super::rust_symbols::{collect_receivers, declare, Declared};
use super::sql::{analyze_dynamic_sql, analyze_sql, names_a_table};
use super::tree::{children, load, text};
use crate::model::{KnownTables, Problem, ProblemKind, RepoFacts, TableUse};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use tree_sitter::Node;

const SOURCE_DIR: &str = "src";
/// 파일 하나하나가 크레이트 루트인 폴더.
const TARGET_DIRS: [&str; 3] = ["tests", "benches", "examples"];
const ROOT_MODULES: [&str; 2] = ["lib", "main"];
const PATH_SEPARATOR: &str = "::";
const PATH_KEYWORDS: [&str; 3] = ["crate", "self", "super"];
const MANIFEST: &str = "Cargo.toml";

fn join(base: &str, rest: &str) -> String {
    match base {
        "" => rest.to_string(),
        _ => format!("{base}/{rest}"),
    }
}

/// 파일이 모듈 트리의 어디에 있는가.
#[derive(Debug, Clone, Default)]
struct Location {
    /// `Cargo.toml` 이 있는 폴더(레포 기준, 루트면 빈 문자열).
    package: String,
    /// 모듈 파일을 찾는 기준 폴더: `src`, `tests`.
    base: String,
    /// 그 기준에서의 모듈 경로.
    module: Vec<String>,
    /// 이 파일의 경로.
    file: String,
}

/// `a/b.rs`·`a/b/mod.rs` → `[a, b]`. 루트 파일(`lib.rs`, `main.rs`)은 빈 경로.
fn module_path(parts: &[&str]) -> Vec<String> {
    let Some((file, folders)) = parts.split_last() else {
        return Vec::new();
    };
    let stem = file.trim_end_matches(".rs");
    let is_root = folders.is_empty() && ROOT_MODULES.contains(&stem);
    let own = (stem != "mod" && !is_root).then_some(stem);
    folders
        .iter()
        .copied()
        .chain(own)
        .map(str::to_string)
        .collect()
}

fn locate(file: &str) -> Location {
    Location {
        file: file.to_string(),
        ..place(file)
    }
}

fn place(file: &str) -> Location {
    let parts: Vec<&str> = file.split('/').collect();
    let folders = &parts[..parts.len() - 1];
    let source = folders.iter().position(|part| *part == SOURCE_DIR);
    let target = folders.iter().position(|part| TARGET_DIRS.contains(part));
    match (source, target) {
        (Some(at), _) => Location {
            package: parts[..at].join("/"),
            base: parts[..=at].join("/"),
            module: module_path(&parts[at + 1..]),
            ..Location::default()
        },
        // `tests/` 바로 아래 파일은 그 자체가 루트다.
        (None, Some(at)) => Location {
            package: parts[..at].join("/"),
            base: parts[..=at].join("/"),
            module: match &parts[at + 1..] {
                [_] => Vec::new(),
                nested => module_path(nested),
            },
            ..Location::default()
        },
        (None, None) => Location {
            package: folders.join("/"),
            base: folders.join("/"),
            module: Vec::new(),
            ..Location::default()
        },
    }
}

/// `Cargo.toml` 의 크레이트 이름: `[lib] name`, 없으면 `[package] name`. `-` 는 `_` 가 된다.
fn crate_name(root: &Path, package: &str) -> Option<String> {
    let manifest = std::fs::read_to_string(root.join(package).join(MANIFEST)).ok()?;
    let mut section = "";
    let mut names: HashMap<&str, &str> = HashMap::new();
    for row in manifest.lines().map(str::trim) {
        if row.starts_with('[') {
            section = row;
            continue;
        }
        let value = row
            .strip_prefix("name")
            .and_then(|rest| rest.trim_start().strip_prefix('='));
        if let Some(value) = value {
            let bare = value.split('#').next().unwrap_or(value).trim();
            names.insert(section, bare.trim_matches(['"', '\'']));
        }
    }
    names
        .get("[lib]")
        .or_else(|| names.get("[package]"))
        .map(|name| name.replace('-', "_"))
}

/// 경로가 가리키는 것.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    Module(String),
    Item(String, String),
}

impl Target {
    fn file(&self) -> &str {
        match self {
            Target::Module(file) | Target::Item(file, _) => file,
        }
    }
}

struct Paths<'a> {
    files: &'a BTreeSet<&'a str>,
    /// 크레이트 이름 → 그 `src` 폴더.
    crates: HashMap<String, String>,
}

impl Paths<'_> {
    fn module_file(&self, base: &str, module: &[String]) -> Option<String> {
        let candidates: Vec<String> = match module {
            [] => ROOT_MODULES
                .iter()
                .map(|root| format!("{root}.rs"))
                .collect(),
            _ => {
                let path = module.join("/");
                vec![format!("{path}.rs"), format!("{path}/mod.rs")]
            }
        };
        candidates
            .iter()
            .map(|candidate| join(base, candidate))
            .find(|candidate| self.files.contains(candidate.as_str()))
    }

    /// `current` 모듈에서 적은 경로 `parts` 를 푼다. 외부 크레이트면 `None`.
    fn resolve(&self, here: &Location, current: &[String], parts: &[String]) -> Option<Target> {
        let (first, rest) = parts.split_first()?;
        let supers = parts.iter().take_while(|part| *part == "super").count();
        // 루트 파일(`main.rs`, `tests/it.rs`)에서 적은 `crate::x` 의 루트는 그 파일 자신이다.
        let own_root = (here.module.is_empty() && !self.crates.contains_key(first.as_str()))
            .then(|| here.file.clone());
        // (기준 폴더, 루트부터의 경로, 모듈로 풀려야 하는 최소 조각 수)
        let (base, absolute, least) = match first.as_str() {
            "crate" => (here.base.clone(), rest.to_vec(), 0),
            "self" => (here.base.clone(), [current, rest].concat(), 0),
            "super" => {
                let kept = current.len().checked_sub(supers)?;
                let absolute = [&current[..kept], &parts[supers..]].concat();
                (here.base.clone(), absolute, 0)
            }
            name => match self.crates.get(name) {
                Some(source) => (source.clone(), rest.to_vec(), 0),
                // 자식 모듈 이름으로 시작해야 이 크레이트의 것이다.
                None => (
                    here.base.clone(),
                    [current, parts].concat(),
                    current.len() + 1,
                ),
            },
        };
        (least..=absolute.len()).rev().find_map(|taken| {
            let file = match (taken, &own_root) {
                (0, Some(own)) => own.clone(),
                _ => self.module_file(&base, &absolute[..taken])?,
            };
            Some(match absolute.get(taken) {
                Some(name) => Target::Item(file, name.clone()),
                None => Target::Module(file),
            })
        })
    }
}

// ---- use 선언 ----

/// `use` 가 가져오는 경로 하나.
#[derive(Debug, PartialEq, Eq)]
struct UsePath {
    parts: Vec<String>,
    alias: Option<String>,
    is_glob: bool,
}

/// 중괄호 밖의 쉼표로 나눈다.
fn split_top(list: &str) -> Vec<&str> {
    let mut depth = 0usize;
    let mut start = 0;
    let mut found = Vec::new();
    for (at, ch) in list.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                found.push(&list[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    found.push(&list[start..]);
    found
        .into_iter()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect()
}

fn path_parts(path: &str) -> Vec<String> {
    path.split(PATH_SEPARATOR)
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

/// `a::{b, c::d as e, self, *}` 를 경로 하나씩으로 편다.
fn expand(prefix: &[String], tree: &str, out: &mut Vec<UsePath>) {
    for part in split_top(tree) {
        if let Some((head, list)) = part.split_once('{') {
            let inner = list
                .rsplit_once('}')
                .map(|(inner, _)| inner)
                .unwrap_or(list);
            expand(&[prefix, &path_parts(head)].concat(), inner, out);
            continue;
        }
        let (path, alias) = match part.split_once(" as ") {
            Some((path, alias)) => (path, Some(alias.trim().to_string())),
            None => (part, None),
        };
        let parts = [prefix, &path_parts(path)].concat();
        let is_glob = parts.last().is_some_and(|last| last == "*");
        // `a::{self}` 는 `a` 자체다.
        let is_self_item = parts.len() > 1 && parts.last().is_some_and(|last| last == "self");
        let kept = parts.len() - usize::from(is_glob || is_self_item);
        out.push(UsePath {
            parts: parts[..kept].to_vec(),
            alias,
            is_glob,
        });
    }
}

/// 파일 하나에서 읽은 것.
#[derive(Default)]
struct RustFile {
    path: String,
    /// `#[tauri::command]` 함수.
    commands: Vec<crate::model::EndpointFact>,
    imports: Vec<String>,
    bindings: HashMap<String, Binding>,
    star_sources: Vec<String>,
    scope: FileScope,
    sql: Vec<SqlText>,
    problems: Vec<Problem>,
}

struct Context<'a> {
    source: &'a str,
    paths: &'a Paths<'a>,
    here: Location,
}

fn add_import(out: &mut RustFile, file: &str) {
    if file != out.path && !out.imports.iter().any(|known| known == file) {
        out.imports.push(file.to_string());
    }
}

fn bind(out: &mut RustFile, local: String, target: Target) {
    add_import(out, target.file());
    let binding = match target {
        Target::Module(file) => Binding::Module { file },
        // 같은 파일의 같은 이름(`use super::f` 를 파일 안 모듈에서)은 묶을 것이 없다.
        Target::Item(file, name) if file == out.path && name == local => return,
        Target::Item(file, name) => Binding::Symbol { file, name },
    };
    out.bindings.insert(local, binding);
}

fn use_declaration(node: Node, context: &Context, current: &[String], out: &mut RustFile) {
    let Some(argument) = node.child_by_field_name("argument") else {
        return;
    };
    let flat = text(argument, context.source)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut found = Vec::new();
    expand(&[], &flat, &mut found);
    for path in found {
        let Some(target) = context.paths.resolve(&context.here, current, &path.parts) else {
            continue;
        };
        match (path.is_glob, &target) {
            (true, Target::Module(file)) if *file != out.path => {
                add_import(out, file);
                out.star_sources.push(file.clone());
            }
            (true, _) => {}
            (false, _) => {
                let local = path.alias.or_else(|| path.parts.last().cloned());
                if let Some(local) = local.filter(|local| local != "_") {
                    bind(out, local, target);
                }
            }
        }
    }
}

/// `use` 와 `mod x;` 를 읽는다. `inline` 은 감싸는 파일 안 모듈들.
fn declarations(node: Node, context: &Context, inline: &[String], out: &mut RustFile) {
    let current = [context.here.module.as_slice(), inline].concat();
    match node.kind() {
        "use_declaration" => return use_declaration(node, context, &current, out),
        "mod_item" => {
            let Some(name) = node.child_by_field_name("name") else {
                return;
            };
            let name = text(name, context.source).to_string();
            let Some(body) = node.child_by_field_name("body") else {
                // `mod x;` 는 이름만 묶는다. 선언만으로는 import 가 아니다.
                let child = [current, vec![name.clone()]].concat();
                if let Some(file) = context.paths.module_file(&context.here.base, &child) {
                    out.bindings.insert(name, Binding::Module { file });
                }
                return;
            };
            let inner = [inline, &[name]].concat();
            return declarations(body, context, &inner, out);
        }
        _ => {}
    }
    for child in children(node) {
        declarations(child, context, inline, out);
    }
}

/// 본문에 경로로 적은 것(`crate::a::f()`)의 앞부분을 묶는다.
fn bind_inline_paths(context: &Context, refs: &[RawRef], bases: &[ClassBase], out: &mut RustFile) {
    // `impl crate::base::Tr for S` 의 부모는 `crate::base.Tr` 로 적혀 있다.
    let base_owners = bases
        .iter()
        .filter_map(|base| base.base.rsplit_once('.'))
        .map(|(owner, _)| owner);
    let owners: BTreeSet<&str> = refs
        .iter()
        .filter_map(|reference| match &reference.kind {
            RefKind::Member { object, .. } => Some(object.as_str()),
            _ => None,
        })
        .chain(base_owners)
        .filter(|owner| owner.contains(PATH_SEPARATOR) || PATH_KEYWORDS.contains(owner))
        .collect();
    for owner in owners {
        if out.bindings.contains_key(owner) {
            continue;
        }
        let parts = path_parts(owner);
        let bound = parts
            .split_first()
            .and_then(|(first, rest)| Some((out.bindings.get(first)?, rest)));
        let target = match bound {
            // `use crate::a;` 뒤의 `a::deep::f()`: 묶인 모듈에서 이어서 푼다.
            Some((Binding::Module { file }, rest)) => {
                let there = locate(file);
                let onward = [&["self".to_string()], rest].concat();
                context.paths.resolve(&there, &there.module, &onward)
            }
            // `Type::Variant::…` 는 그 타입의 것이다.
            Some((Binding::Symbol { file, name }, _)) => {
                Some(Target::Item(file.clone(), name.clone()))
            }
            _ => context
                .paths
                .resolve(&context.here, &context.here.module, &parts),
        };
        if let Some(target) = target {
            bind(out, owner.to_string(), target);
        }
    }
}

/// 파일 안 모듈(`mod inner { … }`)에서 적은 이름은 그 모듈의 심볼이 먼저다.
fn prefer_inline(reference: RawRef, prefixes: &BTreeSet<&str>, names: &BTreeSet<&str>) -> RawRef {
    let prefix = prefixes
        .iter()
        .filter(|prefix| reference.from.starts_with(**prefix))
        .max_by_key(|prefix| prefix.len());
    let Some(prefix) = prefix else {
        return reference;
    };
    let inner = |name: String| {
        let full = format!("{prefix}{name}");
        match names.contains(full.as_str()) {
            true => full,
            false => name,
        }
    };
    let kind = match reference.kind {
        RefKind::Name(name) => RefKind::Name(inner(name)),
        // `self::helper()` 는 이 모듈의 것이다.
        RefKind::Member { object, name, .. }
            if object == "self" && names.contains(format!("{prefix}{name}").as_str()) =>
        {
            RefKind::Name(format!("{prefix}{name}"))
        }
        RefKind::Member {
            object,
            name,
            is_call,
        } => RefKind::Member {
            object: inner(object),
            name,
            is_call,
        },
        RefKind::Typed { class, name } => RefKind::Typed {
            class: inner(class),
            name,
        },
        other => other,
    };
    RawRef { kind, ..reference }
}

fn parse_file(root: &Path, file: &str, paths: &Paths) -> RustFile {
    let empty = RustFile {
        path: file.to_string(),
        ..RustFile::default()
    };
    let (source, tree, problem) = match load(root, file, &tree_sitter_rust::LANGUAGE.into()) {
        Ok(loaded) => loaded,
        Err(problem) => {
            return RustFile {
                problems: vec![problem],
                ..empty
            }
        }
    };
    let context = Context {
        source: &source,
        paths,
        here: locate(file),
    };
    let Declared {
        scope,
        owners,
        nested,
        commands,
    } = declare(tree.root_node(), &source, file);
    let mut receivers = Default::default();
    collect_receivers(tree.root_node(), &source, &owners, "", &mut receivers);
    let walk = Walk {
        source: &source,
        owners: &owners,
        receivers: receiver_map(&receivers),
    };
    let found = collect(tree.root_node(), &walk);
    let mut out = RustFile {
        problems: problem.into_iter().collect(),
        ..empty
    };
    declarations(tree.root_node(), &context, &[], &mut out);
    bind_inline_paths(&context, &found.refs, &scope.bases, &mut out);
    let prefixes: BTreeSet<&str> = nested
        .iter()
        .filter_map(|(short, full)| full.strip_suffix(short.as_str()))
        .collect();
    let names: BTreeSet<&str> = scope.symbols.iter().map(|s| s.name.as_str()).collect();
    // 파일 안 모듈의 심볼은 그 모듈 안에서 짧은 이름으로 부른다.
    for (short, full) in &nested {
        let file = file.to_string();
        let name = full.clone();
        out.bindings
            .entry(short.clone())
            .or_insert(Binding::Symbol { file, name });
    }
    // Rust 에서 모듈은 값이 아니다: 모듈과 이름이 같은 읽기는 다른 것이다.
    let refs = found
        .refs
        .into_iter()
        .map(|reference| prefer_inline(reference, &prefixes, &names))
        .filter(|reference| match &reference.kind {
            RefKind::Name(name) => !matches!(out.bindings.get(name), Some(Binding::Module { .. })),
            _ => true,
        })
        .collect();
    RustFile {
        scope: FileScope { refs, ..scope },
        sql: found.sql,
        commands,
        ..out
    }
}

/// SQL 로 보이는 문자열을 테이블 사용으로 바꾼다. `{` 가 있으면 실행 때 조립되는 SQL 이다.
fn table_uses(file: &RustFile, known: &KnownTables) -> (Vec<TableUse>, Vec<Problem>) {
    let mut uses = Vec::new();
    let mut problems = Vec::new();
    for sql in &file.sql {
        let found = if sql.text.contains('{') {
            analyze_dynamic_sql(&sql.text, known)
        } else {
            analyze_sql(&sql.text, known)
        };
        if found.is_empty() && names_a_table(&sql.text) {
            problems.push(Problem {
                kind: ProblemKind::ParseFailure,
                file: file.path.clone(),
                line: sql.line,
                what: "SQL 문자열에서 알려진 테이블을 찾지 못함".to_string(),
            });
        }
        uses.extend(found.into_iter().map(|found| TableUse {
            file: file.path.clone(),
            function: sql.from.clone(),
            line: sql.line,
            table: found.table,
            columns: found.columns,
            write: found.write,
            confidence: found.confidence,
        }));
    }
    (uses, problems)
}

pub fn extract(root: &Path, files: &[String], known: &KnownTables) -> RepoFacts {
    let rust_files: Vec<&String> = files.iter().filter(|f| f.ends_with(".rs")).collect();
    let file_set: BTreeSet<&str> = rust_files.iter().map(|f| f.as_str()).collect();
    let packages: BTreeSet<String> = rust_files.iter().map(|f| locate(f).package).collect();
    let paths = Paths {
        files: &file_set,
        crates: packages
            .iter()
            .filter_map(|package| Some((crate_name(root, package)?, join(package, SOURCE_DIR))))
            .collect(),
    };
    let parsed: Vec<RustFile> = rust_files
        .iter()
        .map(|file| parse_file(root, file, &paths))
        .collect();
    let (uses, sql_problems): (Vec<_>, Vec<_>) =
        parsed.iter().map(|file| table_uses(file, known)).unzip();
    let resolved = resolve(
        parsed
            .iter()
            .map(|file| FileScope {
                bindings: file.bindings.clone(),
                star_sources: file.star_sources.clone(),
                ..file.scope.clone()
            })
            .collect(),
    );
    RepoFacts {
        symbols: resolved.symbols,
        links: resolved.links,
        opaque_imports: resolved.opaque_imports,
        star_reexports: resolved.star_reexports,
        files: parsed.iter().map(|f| f.path.clone()).collect(),
        imports: parsed
            .iter()
            .flat_map(|f| f.imports.iter().map(|to| (f.path.clone(), to.clone())))
            .collect(),
        table_uses: uses.into_iter().flatten().collect(),
        endpoints: parsed.iter().flat_map(|f| f.commands.clone()).collect(),
        problems: parsed
            .iter()
            .flat_map(|f| f.problems.clone())
            .chain(sql_problems.into_iter().flatten())
            .collect(),
        ..RepoFacts::default()
    }
}
