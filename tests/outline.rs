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
    // 정렬용 공백 없이 시그니처 바로 뒤에 줄 범위가 온다.
    assert!(
        out.contains("    def build(self, user_id, sink)  :14-18\n"),
        "{out}"
    );
    assert!(
        out.contains("uses    ReportService.audit, services/auth_service.py::AuthService.get_me"),
        "{out}"
    );
    assert!(out.contains("수신자 미상 호출  write"), "{out}");
    assert!(
        // 같은 파일의 심볼은 파일 경로를 되풀이하지 않는다.
        out.contains("used by 1곳: ReportService.build\n"),
        "{out}"
    );
    let auth = outline_of("be/services/auth_service.py");
    assert!(auth.contains("reads   user(nickname, user_id)"), "{auth}");
    assert!(auth.contains("used by"), "{auth}");
}

#[test]
fn folder_outline_lists_files_with_top_level_symbols() {
    let out = outline_of("be/services");
    // 파일마다 최상위 심볼의 시그니처와 줄 범위를 준다(파일을 하나씩 다시 묻지 않게).
    assert!(
        out.contains(
            "  services/report_service.py\n    def summarize(rows)  :6-7\n    \
             class ReportService(BaseService)  :10-21\n    def export_all(registry)  :24-25\n"
        ),
        "{out}"
    );
    assert!(!out.contains("def build"), "{out}");
    assert!(!out.contains("apis/routes"), "{out}");
    let repo = outline_of("repo:fe");
    assert!(repo.contains("  src/pages/Badge.tsx\n"), "{repo}");
    assert!(repo.contains("useBadge"), "{repo}");
}

#[test]
fn folder_too_large_for_signatures_falls_back_to_names() {
    let dir = common::fixture();
    let many = common::app_root(&dir).join("be/many");
    std::fs::create_dir_all(&many).unwrap();
    for n in 0..outline::MAX_FOLDER_LINES {
        std::fs::write(
            many.join(format!("m{n}.py")),
            format!("def f{n}(x):\n    return x\n"),
        )
        .unwrap();
    }
    let (mut s, app, _) = common::indexed(&dir);
    let out = outline::outline(&mut s, &app, &common::app_root(&dir), "be/many").unwrap();
    assert!(out.contains("many/m7.py  — f7\n"), "{out}");
    assert!(!out.contains("def f7(x)"), "{out}");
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
    // 관계 줄을 뺀 뒤에도 한도를 넘는 파일.
    let body: String = (0..250)
        .map(|n| format!("def f{n}(x):\n    return other.call{n}(x)\n\n"))
        .collect();
    std::fs::write(common::app_root(&dir).join("be/big.py"), body).unwrap();
    let (mut s, app, _) = common::indexed(&dir);
    let out = outline::outline(&mut s, &app, &common::app_root(&dir), "be/big.py").unwrap();
    assert_eq!(out.lines().count(), outline::MAX_OUTLINE_LINES + 1, "{out}");
    assert!(out.trim_end().ends_with("… 외 52개"), "{out}");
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

#[test]
fn large_file_outline_keeps_every_signature_and_drops_the_link_lines() {
    const FUNCTIONS: usize = 60;
    let dir = common::fixture();
    let body: String = (0..FUNCTIONS)
        .map(|n| format!("def handler_{n}(request):\n    return shared(request, {n})\n\n\n"))
        .collect();
    let source = format!("def shared(request, n):\n    return n\n\n\n{body}");
    std::fs::write(common::app_root(&dir).join("be/services/many.py"), source).unwrap();
    let (mut s, app, _) = common::indexed(&dir);
    let out =
        outline::outline(&mut s, &app, &common::app_root(&dir), "be/services/many.py").unwrap();
    for n in [0, FUNCTIONS - 1] {
        assert!(out.contains(&format!("def handler_{n}(request)")), "{out}");
    }
    assert!(!out.contains("곳:") && !out.contains("uses    "), "{out}");
    assert!(out.contains("impact"), "{out}");
    assert!(
        out.lines().count() <= FUNCTIONS + 4,
        "{}",
        out.lines().count()
    );
}
