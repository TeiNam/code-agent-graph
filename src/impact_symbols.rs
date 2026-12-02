//! 심볼 단위 영향 탐색의 보충.
//!
//! 간선으로 이어지지 않았지만 빠뜨리면 안 되는 두 가지를 "확신 낮음" 으로 넣는다.
//! 1. 이름만 일치: 수신자를 몰라 풀지 못한 메서드 호출(`x.save()`)이 닿은 메서드와 이름이 같다.
//! 2. 심볼 미상: 닿은 심볼의 파일을 통째로 가져와 무엇을 쓰는지 알 수 없는 파일.

use crate::impact::{found_of, Found, Step, NODE_RETURN};
use crate::registry::AppRef;
use crate::store::{params, s, text, Store};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// 재내보내기 사슬을 따라가는 한도. 순환에서 멈추기 위한 값이다.
const MAX_REEXPORT_DEPTH: usize = 8;
const NAME_ONLY_LABEL: &str = "이름만 일치";
const UNKNOWN_IMPORTER_LABEL: &str = "통째 import";

/// 결과에 든 근거.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Basis {
    /// 그래프의 관계를 따라 닿았다.
    #[default]
    Linked,
    /// 수신자를 모르는 호출의 이름이 같다.
    NameOnly,
    /// 파일을 통째로 가져와 무엇을 쓰는지 모른다.
    UnknownImporter,
}

/// 앱 전체에서 한 번 읽어 두는 보충 자료.
#[derive(Default)]
pub(crate) struct Supplements {
    /// 메서드 이름 → 그 이름을 수신자 미상으로 부르는 심볼.
    callers: HashMap<String, Vec<Found>>,
    /// 파일 uid → 그 파일을 통째로 가져오는 파일.
    importers: HashMap<String, Vec<Found>>,
    /// 파일 uid → 그 파일을 통째로 재내보내는 파일의 uid.
    reexporters: HashMap<String, Vec<String>>,
    /// 앱 전체의 수신자 미상 호출 수.
    pub unresolved_method_calls: usize,
}

impl Supplements {
    pub(crate) fn load(
        store: &mut Store,
        app: &AppRef,
        repo_names: &BTreeMap<String, String>,
    ) -> Result<Supplements> {
        let app_param = || params([("app", s(&app.uid))]);
        let mut loaded = Supplements::default();
        let calling = store.run(
            &format!(
                "MATCH (b:Symbol {{app: $app}}) WHERE b.unresolved_calls <> '' \
                 RETURN b.unresolved_calls, {NODE_RETURN}"
            ),
            app_param(),
        )?;
        for row in &calling {
            let found = found_of(&row[1..], repo_names);
            for name in text(&row[0]).split('|').filter(|name| !name.is_empty()) {
                loaded.unresolved_method_calls += 1;
                let callers = loaded.callers.entry(name.to_string()).or_default();
                callers.push(found.clone());
            }
        }
        let opaque = store.run(
            &format!(
                "MATCH (b:File {{app: $app}})-[e:IMPORTS]->(f:File) WHERE e.opaque = true \
                 RETURN f.uid, {NODE_RETURN}"
            ),
            app_param(),
        )?;
        for row in &opaque {
            let importers = loaded.importers.entry(text(&row[0])).or_default();
            importers.push(found_of(&row[1..], repo_names));
        }
        let stars = store.run(
            "MATCH (b:File {app: $app})-[e:IMPORTS]->(f:File) WHERE e.reexport_all = true \
             RETURN f.uid, b.uid",
            app_param(),
        )?;
        for row in &stars {
            let reexporters = loaded.reexporters.entry(text(&row[0])).or_default();
            reexporters.push(text(&row[1]));
        }
        Ok(loaded)
    }

    /// 파일과, 그 파일을 통째로 재내보내는 파일들(닫힘).
    fn with_reexporters(&self, file: String) -> BTreeSet<String> {
        let mut all = BTreeSet::from([file.clone()]);
        let mut frontier = vec![file];
        for _ in 0..MAX_REEXPORT_DEPTH {
            frontier = frontier
                .iter()
                .filter_map(|file| self.reexporters.get(file))
                .flatten()
                .filter(|file| all.insert((*file).clone()))
                .cloned()
                .collect();
            if frontier.is_empty() {
                break;
            }
        }
        all
    }

    /// 심볼 `node` 에 닿았을 때 함께 넣을 것.
    pub(crate) fn steps(&self, node: &Found) -> Vec<Step> {
        if node.hit.label != "Symbol" {
            return Vec::new();
        }
        let step =
            |found: &Found, rel: &str, basis: Basis| Step::supplement(node, found, rel, basis);
        let symbol = node.hit.name.rsplit("::").next().unwrap_or("");
        let method = symbol.rsplit('.').next().unwrap_or("");
        let callers = (node.hit.symbol_kind == "method")
            .then(|| self.callers.get(method))
            .flatten()
            .into_iter()
            .flatten()
            .map(|found| step(found, NAME_ONLY_LABEL, Basis::NameOnly));
        // 심볼 uid 는 `{레포}|Symbol|{파일}::{이름}` 이다.
        let repo = node.uid.split("|Symbol|").next().unwrap_or("");
        let file = crate::graph::uid(repo, "File", &node.hit.file);
        let files = self.with_reexporters(file);
        let importers = files
            .iter()
            .filter_map(|file| self.importers.get(file))
            .flatten()
            .map(|found| step(found, UNKNOWN_IMPORTER_LABEL, Basis::UnknownImporter));
        callers.chain(importers).collect()
    }
}
