//! 언어를 모르는 참조 해석기.
//!
//! 언어별 추출기는 파일마다 "심볼 + import 로 묶인 이름 + 아직 안 풀린 참조"(`FileScope`)만
//! 만든다. 여기서 그 참조를 확실히 풀리는 것만 `SymbolLink` 로 잇고, 수신자를 모르는 메서드
//! 호출은 이름만 적어 둔다(조회할 때 "이름만 일치" 로 쓴다).

use crate::model::{LinkKind, SymbolFact, SymbolKind, SymbolLink};
use std::collections::{BTreeSet, HashMap, HashSet};

/// 상속 사슬을 따라가는 한도. 순환에서 멈추기 위한 값이다.
const MAX_RESOLVE_DEPTH: usize = 8;

/// import 로 묶인 이름이 가리키는 것.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Binding {
    /// `from a import f` / `import { f } from './a'`
    Symbol { file: String, name: String },
    /// `import x from './a'`
    Default { file: String },
    /// `import a` / `import * as a from './a'`
    Module { file: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefKind {
    /// `foo`, `Foo()`, `<Foo />`, 타입 표기
    Name(String),
    /// `obj.name` / `obj.name()`
    Member {
        object: String,
        name: String,
        is_call: bool,
    },
    /// `self.m`, `this.m`
    SelfMember { name: String, is_call: bool },
    /// 수신자 타입을 아는 `obj.m`
    Typed { class: String, name: String },
}

/// 아직 풀지 않은 참조 하나. `from` 은 감싸는 심볼 이름, 모듈 수준이면 빈 문자열.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawRef {
    pub from: String,
    pub line: u32,
    pub kind: RefKind,
}

/// `base` 는 그 파일에서 보이는 이름: `Base` 또는 `mod.Base`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassBase {
    pub class: String,
    pub base: String,
}

#[derive(Debug, Clone, Default)]
pub struct FileScope {
    pub path: String,
    pub symbols: Vec<SymbolFact>,
    pub bindings: HashMap<String, Binding>,
    /// 이 파일이 통째로 재내보내는(가져오는) 파일.
    pub star_sources: Vec<String>,
    /// 기본 내보내기가 가리키는 이 파일의 이름.
    pub default_export: Option<String>,
    pub bases: Vec<ClassBase>,
    pub refs: Vec<RawRef>,
    /// 동적 import 로 가져온 파일.
    pub dynamic_imports: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Resolved {
    /// `unresolved_calls` 가 채워진 심볼.
    pub symbols: Vec<SymbolFact>,
    pub links: Vec<SymbolLink>,
    pub opaque_imports: Vec<(String, String)>,
    pub star_reexports: Vec<(String, String)>,
}

/// (파일, 심볼 이름)
type Found = (String, String);

enum Outcome {
    Link(Found),
    /// 클래스가 아닌 심볼을 거친 호출(`DB.query()`): 그 심볼로 잇고, 메서드 이름도 남긴다.
    LinkAndName(Found, String),
    Opaque(String),
    Unresolved(String),
    Nothing,
}

struct Index<'a> {
    scopes: HashMap<&'a str, &'a FileScope>,
    kinds: HashMap<(&'a str, &'a str), SymbolKind>,
}

impl<'a> Index<'a> {
    fn new(scopes: &'a [FileScope]) -> Index<'a> {
        let kinds = scopes
            .iter()
            .flat_map(|scope| {
                scope
                    .symbols
                    .iter()
                    .map(move |s| ((scope.path.as_str(), s.name.as_str()), s.kind))
            })
            .collect();
        Index {
            scopes: scopes.iter().map(|s| (s.path.as_str(), s)).collect(),
            kinds,
        }
    }

    fn kind(&self, found: &Found) -> Option<SymbolKind> {
        self.kinds
            .get(&(found.0.as_str(), found.1.as_str()))
            .copied()
    }

    /// 파일 `file` 에서 보이는 이름 `name` 이 가리키는 심볼.
    fn find(&self, file: &str, name: &str) -> Option<Found> {
        self.find_in(file, name, &mut HashSet::new())
    }

    /// `seen` 은 이미 본 (파일, 이름). 서로를 통째로 가져오는 파일들에서 같은 곳을 다시 보지 않는다.
    fn find_in<'s>(
        &'s self,
        file: &'s str,
        name: &'s str,
        seen: &mut HashSet<(&'s str, &'s str)>,
    ) -> Option<Found> {
        if !seen.insert((file, name)) {
            return None;
        }
        let scope = self.scopes.get(file)?;
        if self.kinds.contains_key(&(file, name)) {
            return Some((file.to_string(), name.to_string()));
        }
        let bound = match scope.bindings.get(name) {
            Some(Binding::Symbol { file, name }) => self.find_in(file, name, seen),
            Some(Binding::Default { file }) => self
                .scopes
                .get(file.as_str())
                .and_then(|target| target.default_export.as_deref())
                .and_then(|exported| self.find_in(file, exported, seen)),
            Some(Binding::Module { .. }) | None => None,
        };
        bound.or_else(|| {
            scope
                .star_sources
                .iter()
                .find_map(|source| self.find_in(source, name, seen))
        })
    }

    /// `Base` 또는 `mod.Base` 로 적힌 이름.
    fn find_dotted(&self, file: &str, text: &str) -> Option<Found> {
        let Some((object, name)) = text.split_once('.') else {
            return self.find(file, text);
        };
        match self.scopes.get(file)?.bindings.get(object)? {
            Binding::Module { file } => self.find(file, name),
            _ => None,
        }
    }

    fn parents(&self, class: &Found) -> Vec<Found> {
        self.scopes
            .get(class.0.as_str())
            .map(|scope| {
                scope
                    .bases
                    .iter()
                    .filter(|base| base.class == class.1)
                    .filter_map(|base| self.find_dotted(&class.0, &base.base))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 클래스의 메서드. 없으면 부모를 차례로 본다.
    fn find_method(&self, class: &Found, name: &str, depth: usize) -> Option<Found> {
        if depth > MAX_RESOLVE_DEPTH {
            return None;
        }
        let own = (class.0.clone(), format!("{}.{name}", class.1));
        if self.kind(&own).is_some() {
            return Some(own);
        }
        self.parents(class)
            .iter()
            .find_map(|parent| self.find_method(parent, name, depth + 1))
    }

    fn is_class(&self, found: &Found) -> bool {
        matches!(
            self.kind(found),
            Some(SymbolKind::Class | SymbolKind::Interface | SymbolKind::Enum)
        )
    }

    fn member(&self, scope: &FileScope, reference: &RawRef) -> Outcome {
        let RefKind::Member {
            object,
            name,
            is_call,
        } = &reference.kind
        else {
            return Outcome::Nothing;
        };
        if let Some(Binding::Module { file }) = scope.bindings.get(object) {
            return link_or_nothing(self.find(file, name));
        }
        match self.find(&scope.path, object) {
            // 메서드가 없으면 그 심볼 자체를 쓴 것이다(`Cls.attr`, `CONFIG.get(x)`).
            Some(target) if self.is_class(&target) => {
                Outcome::Link(self.find_method(&target, name, 0).unwrap_or(target))
            }
            Some(target) if *is_call => Outcome::LinkAndName(target, name.clone()),
            Some(target) => Outcome::Link(target),
            None if *is_call => Outcome::Unresolved(name.clone()),
            None => Outcome::Nothing,
        }
    }

    fn outcome(&self, scope: &FileScope, reference: &RawRef) -> Outcome {
        match &reference.kind {
            RefKind::Name(name) => match scope.bindings.get(name) {
                Some(Binding::Module { file }) => Outcome::Opaque(file.clone()),
                _ => link_or_nothing(self.find(&scope.path, name)),
            },
            RefKind::Member { .. } => self.member(scope, reference),
            RefKind::SelfMember { name, is_call } => {
                let class = scope
                    .symbols
                    .iter()
                    .find(|s| s.name == reference.from)
                    .map(|s| (scope.path.clone(), s.parent.clone()));
                // 자기·부모 클래스에 없는 호출(자식이 정의하는 메서드, 믹스인)은 이름으로 남긴다.
                match class.and_then(|class| self.find_method(&class, name, 0)) {
                    Some(method) => Outcome::Link(method),
                    None if *is_call => Outcome::Unresolved(name.clone()),
                    None => Outcome::Nothing,
                }
            }
            RefKind::Typed { class, name } => self
                .find_dotted(&scope.path, class)
                .filter(|target| self.is_class(target))
                .and_then(|target| self.find_method(&target, name, 0))
                .map(Outcome::Link)
                .unwrap_or_else(|| Outcome::Unresolved(name.clone())),
        }
    }

    /// 상속과, 부모의 같은 이름 메서드를 다시 정의한 것.
    fn inheritance(&self, scope: &FileScope) -> Vec<SymbolLink> {
        let extends = scope.symbols.iter().flat_map(|class| {
            self.parents(&(scope.path.clone(), class.name.clone()))
                .into_iter()
                .map(move |parent| link(LinkKind::Extends, scope, &class.name, parent, class.line))
        });
        let overrides = scope
            .symbols
            .iter()
            .filter(|s| s.kind == SymbolKind::Method)
            .filter_map(|method| {
                let name = method.name.rsplit('.').next()?;
                let class = (scope.path.clone(), method.parent.clone());
                let inherited = self
                    .parents(&class)
                    .iter()
                    .find_map(|parent| self.find_method(parent, name, 1))?;
                Some(link(
                    LinkKind::Overrides,
                    scope,
                    &method.name,
                    inherited,
                    method.line,
                ))
            });
        extends.chain(overrides).collect()
    }
}

fn link_or_nothing(found: Option<Found>) -> Outcome {
    found.map(Outcome::Link).unwrap_or(Outcome::Nothing)
}

fn link(kind: LinkKind, scope: &FileScope, from: &str, to: Found, line: u32) -> SymbolLink {
    SymbolLink {
        kind,
        file: scope.path.clone(),
        from: from.to_string(),
        to_file: to.0,
        to: to.1,
        line,
    }
}

/// 자기 자신으로 가는 것과 같은 관계의 반복을 뺀다(첫 줄 번호가 남는다).
fn distinct(links: Vec<SymbolLink>) -> Vec<SymbolLink> {
    let mut seen = BTreeSet::new();
    links
        .into_iter()
        .filter(|l| !(l.file == l.to_file && l.from == l.to))
        .filter(|l| {
            seen.insert((
                l.kind,
                l.file.clone(),
                l.from.clone(),
                l.to_file.clone(),
                l.to.clone(),
            ))
        })
        .collect()
}

fn sorted(pairs: Vec<(String, String)>) -> Vec<(String, String)> {
    pairs
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// 모든 파일의 참조를 푼다.
pub fn resolve(scopes: Vec<FileScope>) -> Resolved {
    let index = Index::new(&scopes);
    let mut links = Vec::new();
    let mut opaque = Vec::new();
    let mut unresolved: HashMap<(&str, &str), Vec<String>> = HashMap::new();
    for scope in &scopes {
        for reference in &scope.refs {
            let (to, name) = match index.outcome(scope, reference) {
                Outcome::Link(to) => (Some(to), None),
                Outcome::LinkAndName(to, name) => (Some(to), Some(name)),
                Outcome::Unresolved(name) => (None, Some(name)),
                Outcome::Opaque(file) => {
                    opaque.push((scope.path.clone(), file));
                    (None, None)
                }
                Outcome::Nothing => (None, None),
            };
            links.extend(
                to.map(|to| link(LinkKind::Uses, scope, &reference.from, to, reference.line)),
            );
            // 모듈 수준 코드(`from` 이 빈 문자열)의 호출은 적어 둘 심볼이 없다.
            if let Some(name) = name.filter(|_| !reference.from.is_empty()) {
                let names = unresolved
                    .entry((scope.path.as_str(), reference.from.as_str()))
                    .or_default();
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        links.extend(index.inheritance(scope));
        opaque.extend(
            scope
                .dynamic_imports
                .iter()
                .map(|to| (scope.path.clone(), to.clone())),
        );
    }
    let symbols = scopes
        .iter()
        .flat_map(|scope| scope.symbols.iter())
        .map(|symbol| SymbolFact {
            unresolved_calls: unresolved
                .get(&(symbol.file.as_str(), symbol.name.as_str()))
                .cloned()
                .unwrap_or_default(),
            ..symbol.clone()
        })
        .collect();
    let stars = scopes
        .iter()
        .flat_map(|scope| {
            scope
                .star_sources
                .iter()
                .map(|to| (scope.path.clone(), to.clone()))
        })
        .collect();
    Resolved {
        symbols,
        links: distinct(links),
        opaque_imports: sorted(opaque),
        star_reexports: sorted(stars),
    }
}
