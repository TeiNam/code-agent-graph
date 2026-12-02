mod common;

use real_graph::outline;

fn try_outline(raw: &str) -> anyhow::Result<String> {
    let dir = common::fixture();
    let (mut s, app, _) = common::indexed(&dir);
    outline::outline(&mut s, &app, &common::app_root(&dir), raw)
}

fn outline_of(raw: &str) -> String {
    try_outline(raw).unwrap()
}

#[test]
fn file_outline_shows_signatures_ranges_and_links() {
    let out = outline_of("be/services/report_service.py");
    assert!(out.starts_with("be/services/report_service.py\n"), "{out}");
    assert!(out.contains("  class ReportService(BaseService)"), "{out}");
    assert!(out.contains("    def build(self, user_id, sink)"), "{out}");
    assert!(out.contains(":14-18"), "{out}");
    assert!(
        out.contains("uses    services/auth_service.py::AuthService.get_me"),
        "{out}"
    );
    assert!(out.contains("수신자 미상 호출  write"), "{out}");
    assert!(
        out.contains("used by 1곳: services/report_service.py::ReportService.build"),
        "{out}"
    );
    let auth = outline_of("be/services/auth_service.py");
    assert!(auth.contains("reads   user(nickname, user_id)"), "{auth}");
    assert!(auth.contains("used by"), "{auth}");
}

#[test]
fn folder_outline_lists_files_with_top_level_symbols() {
    let out = outline_of("be/services");
    assert!(
        out.contains("services/report_service.py  — summarize, ReportService, export_all"),
        "{out}"
    );
    assert!(!out.contains("def build"), "{out}");
    assert!(!out.contains("apis/routes"), "{out}");
    let repo = outline_of("repo:fe");
    assert!(
        repo.contains("src/pages/Badge.tsx  — useBadge, Badge"),
        "{repo}"
    );
}

#[test]
fn outline_of_nothing_is_an_error() {
    for raw in ["be/nosuch", "repo:nosuch"] {
        let message = try_outline(raw).unwrap_err().to_string();
        assert!(
            message.contains("찾지 못했습니다") || message.contains("없습니다"),
            "{message}"
        );
    }
}

#[test]
fn long_outlines_are_cut_with_a_count() {
    let dir = common::fixture();
    let body: String = (0..150)
        .map(|n| format!("def f{n}(x):\n    return other.call{n}(x)\n\n"))
        .collect();
    std::fs::write(common::app_root(&dir).join("be/big.py"), body).unwrap();
    let (mut s, app, _) = common::indexed(&dir);
    let out = outline::outline(&mut s, &app, &common::app_root(&dir), "be/big.py").unwrap();
    assert_eq!(out.lines().count(), outline::MAX_OUTLINE_LINES + 1, "{out}");
    assert!(out.trim_end().ends_with("… 외 101개"), "{out}");
}

#[test]
fn long_signatures_keep_a_gap_before_the_range() {
    let dir = common::fixture();
    let long = "def register_user(self, email: str, username: str, password: str) -> Dict";
    std::fs::write(
        common::app_root(&dir).join("be/wide.py"),
        format!("class A:\n    {long}:\n        return {{}}\n"),
    )
    .unwrap();
    let (mut s, app, _) = common::indexed(&dir);
    let out = outline::outline(&mut s, &app, &common::app_root(&dir), "be/wide.py").unwrap();
    assert!(out.contains(&format!("    {long}  :2-3")), "{out}");
}
