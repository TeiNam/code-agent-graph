mod common;

use real_graph::extract::{typescript, walk};
use real_graph::model::RepoFacts;

fn mini(files: &[(&str, &str)]) -> RepoFacts {
    let dir = common::tree(files);
    typescript::extract(dir.path(), &walk(dir.path()).unwrap())
}

fn link_lines(f: &RepoFacts, kind: &str, from: &str) -> Vec<String> {
    let mut found: Vec<String> = f
        .links
        .iter()
        .filter(|l| l.kind.as_str() == kind && format!("{}::{}", l.file, l.from) == from)
        .map(|l| format!("{}::{}", l.to_file, l.to))
        .collect();
    found.sort();
    found
}

fn symbol<'a>(f: &'a RepoFacts, file: &str, name: &str) -> &'a real_graph::model::SymbolFact {
    f.symbols
        .iter()
        .find(|s| s.file == file && s.name == name)
        .unwrap_or_else(|| panic!("{file}::{name} 없음"))
}

#[test]
fn javascript_modules_resolve_like_typescript() {
    let f = mini(&[
        (
            "src/a.js",
            "export function list() {}\nexport class Svc {\n  get() {}\n}\n",
        ),
        (
            "src/b.mjs",
            "import { list } from './a.js';\nimport { Svc } from './a';\n\
             export function run() {\n  list();\n  new Svc().get();\n}\n",
        ),
        (
            "src/c.ts",
            "import { list } from './a';\nexport const again = () => list();\n",
        ),
    ]);
    assert_eq!(
        link_lines(&f, "USES", "src/b.mjs::run"),
        ["src/a.js::Svc", "src/a.js::Svc.get", "src/a.js::list"]
    );
    assert_eq!(
        link_lines(&f, "USES", "src/c.ts::again"),
        ["src/a.js::list"]
    );
    assert_eq!(symbol(&f, "src/a.js", "Svc.get").kind.as_str(), "method");
}

const USERS: &str = "\
function listUsers() {}
function create() {}
function hidden() {}
module.exports = { list: listUsers, create };
";
const EXTRA: &str = "\
/** 사용자를 지운다. */
exports.remove = (id) => {
  helper(id);
};
module.exports.count = function () {};
function helper(id) {}
";
const SVC: &str = "class Svc {\n  run() {}\n}\nmodule.exports = Svc;\n";
const APP: &str = "\
const users = require('./lib/users');
const { create, list: all } = require('./lib/users');
const extra = require('./lib/extra');
const Svc = require('./lib/svc');
const count = require('./lib/extra').count;

function main() {
  users.create();
  all();
  create();
  extra.remove(1);
  new Svc().run();
  count();
}
";

fn node_app() -> RepoFacts {
    mini(&[
        ("lib/users.js", USERS),
        ("lib/extra.js", EXTRA),
        ("lib/svc.js", SVC),
        ("app.js", APP),
    ])
}

#[test]
fn commonjs_requires_bind_modules_names_and_defaults() {
    let f = node_app();
    assert_eq!(
        link_lines(&f, "USES", "app.js::main"),
        [
            "lib/extra.js::count",
            "lib/extra.js::remove",
            "lib/svc.js::Svc",
            "lib/svc.js::Svc.run",
            "lib/users.js::create",
            "lib/users.js::listUsers",
        ]
    );
    let mut imports: Vec<_> = f
        .imports
        .iter()
        .filter(|(from, _)| from == "app.js")
        .map(|(_, to)| to.as_str())
        .collect();
    imports.sort();
    assert_eq!(imports, ["lib/extra.js", "lib/svc.js", "lib/users.js"]);
    assert!(f.opaque_imports.is_empty(), "{:?}", f.opaque_imports);
}

#[test]
fn commonjs_exports_make_symbols_and_mark_them_exported() {
    let f = node_app();
    let remove = symbol(&f, "lib/extra.js", "remove");
    assert_eq!(
        (
            remove.kind.as_str(),
            remove.exported,
            remove.doc.as_str(),
            remove.line
        ),
        ("function", true, "사용자를 지운다.", 2)
    );
    assert_eq!(remove.signature, "exports.remove = (id)");
    assert!(symbol(&f, "lib/extra.js", "count").exported);
    assert_eq!(
        link_lines(&f, "USES", "lib/extra.js::remove"),
        ["lib/extra.js::helper"]
    );
    let exported = |name: &str| symbol(&f, "lib/users.js", name).exported;
    assert_eq!(
        (
            exported("listUsers"),
            exported("create"),
            exported("hidden")
        ),
        (true, true, false)
    );
    assert!(symbol(&f, "lib/svc.js", "Svc").exported);
    // 이름을 나열하는 내보내기는 사용이 아니다(`export { a }` 와 같다).
    assert!(!f
        .links
        .iter()
        .any(|l| l.file == "lib/users.js" && l.from.is_empty()));
}

#[test]
fn required_module_passed_as_a_value_is_opaque() {
    let f = mini(&[
        ("svc.js", "exports.run = () => {};\n"),
        (
            "app.js",
            "const svc = require('./svc');\nfunction boot(register) {\n  register(svc);\n}\n",
        ),
    ]);
    assert_eq!(
        f.opaque_imports,
        [("app.js".to_string(), "svc.js".to_string())]
    );
}

#[test]
fn jsx_files_have_components_and_plain_js_does_not() {
    let f = mini(&[
        (
            "src/App.jsx",
            "import { Badge } from './Badge';\nexport function App() {\n  return <Badge />;\n}\n",
        ),
        (
            "src/Badge.js",
            "export const Badge = () => <span>new</span>;\n",
        ),
        ("src/util.js", "export function Format() {}\n"),
    ]);
    let kind = |file: &str, name: &str| symbol(&f, file, name).kind.as_str().to_string();
    assert_eq!(kind("src/App.jsx", "App"), "component");
    assert_eq!(kind("src/Badge.js", "Badge"), "component");
    assert_eq!(kind("src/util.js", "Format"), "function");
    assert_eq!(
        link_lines(&f, "USES", "src/App.jsx::App"),
        ["src/Badge.js::Badge"]
    );
}

#[test]
fn minified_bundles_are_not_read() {
    let f = mini(&[
        ("public/app.min.js", "function a(){}\n"),
        ("src/a.js", "export function a() {}\n"),
    ]);
    assert_eq!(f.files, ["src/a.js"]);
}

#[test]
fn unterminated_string_with_multibyte_text_does_not_panic() {
    let f = mini(&[(
        "a.js",
        "const m = require(\"./한\n);\nimport x from './한\n",
    )]);
    assert_eq!(f.files, ["a.js"]);
}

#[test]
fn commonjs_default_functions_barrels_and_quoted_keys_resolve() {
    let f = mini(&[
        (
            "work.js",
            "function helper() {}\nmodule.exports = function work() {\n  helper();\n};\n",
        ),
        ("leaf.js", "exports.run = () => {};\n"),
        ("barrel.js", "module.exports = require('./leaf');\n"),
        (
            "quoted.js",
            "function real() {}\nmodule.exports = { \"go\": real };\n",
        ),
        (
            "replaced.js",
            "class Old {\n  static run() {}\n}\nfunction current() {}\n\
             module.exports = Old;\nmodule.exports = { run: current };\n",
        ),
        (
            "app.js",
            "const work = require('./work');\nconst api = require('./barrel');\n\
             const quoted = require('./quoted');\nconst replaced = require('./replaced');\n\
             function main() {\n  work();\n  api.run();\n  quoted.go();\n  replaced.run();\n}\n",
        ),
    ]);
    assert_eq!(
        link_lines(&f, "USES", "app.js::main"),
        [
            "leaf.js::run",
            "quoted.js::real",
            "replaced.js::current",
            "work.js::work",
        ]
    );
    assert_eq!(link_lines(&f, "USES", "work.js::work"), ["work.js::helper"]);
    assert!(symbol(&f, "work.js", "work").exported);
}

#[test]
fn only_top_level_exports_count_and_esm_is_required_as_a_namespace() {
    let f = mini(&[
        (
            "cond.js",
            "class A {\n  static run() {}\n}\nclass B {\n  static run() {}\n}\n\
             module.exports = A;\nif (process.env.X) {\n  module.exports = B;\n}\n",
        ),
        (
            "esm.mjs",
            "export default class D {\n  static run() {}\n}\nexport function run() {}\n",
        ),
        (
            "app.js",
            "const cond = require('./cond');\nconst esm = require('./esm.mjs');\n\
             function main() {\n  cond.run();\n  esm.run();\n}\n",
        ),
    ]);
    assert_eq!(
        link_lines(&f, "USES", "app.js::main"),
        ["cond.js::A.run", "esm.mjs::run"]
    );
}

#[test]
fn overload_signatures_and_method_values_are_read_correctly() {
    let f = mini(&[
        (
            "a.ts",
            "export function f(a: string): void;\nexport function f(a: number): void;\n\
             export function f(a: any) {}\n\
             export class AuthService {\n  getMe() {}\n  name = '';\n}\n",
        ),
        (
            "b.ts",
            "import { AuthService } from './a';\n\
             export function pass(s: AuthService, cb: (x: unknown) => void) {\n  cb(s.getMe);\n}\n",
        ),
    ]);
    // 오버로드 선언의 이름은 읽기가 아니다.
    assert!(
        !f.links
            .iter()
            .any(|l| l.file == "a.ts" && l.from.is_empty()),
        "{:?}",
        f.links
    );
    // 타입을 아는 수신자의 메서드를 값으로 넘겨도 사용이다.
    assert_eq!(
        link_lines(&f, "USES", "b.ts::pass"),
        ["a.ts::AuthService", "a.ts::AuthService.getMe"]
    );
}
