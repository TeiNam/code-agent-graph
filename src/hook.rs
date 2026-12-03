//! Claude Code 훅이 부르는 판단. 출력 봉투(JSON)는 `main` 이 입힌다.
//!
//! 안내문만으로는 에이전트가 그래프 도구를 고르지 않는다(측정으로 확인). 그래서 세션을 시작할 때
//! 한 번 알리고, 큰 파일을 통째로 읽으려 할 때 그 파일의 구조를 대신 돌려준다.

use crate::ops;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::io::Write;
use std::path::Path;

/// 이 줄 수보다 짧은 파일은 그냥 읽는 편이 싸다.
pub const READ_GATE_LINES: usize = 200;
/// 구조가 파일의 이 비율보다 길면 줄이는 효과가 없으므로 막지 않는다.
const OUTLINE_MAX_PERCENT: usize = 50;
const STATE_DIR: &str = "hook-state";
/// 훅이 돌려주는 글의 최대 글자 수(훅 컨텍스트가 잘리는 한도 아래로 둔다).
pub const REPLY_MAX_CHARS: usize = 9_000;
const CUT_NOTICE: &str = "\n… (잘림. real-graph 의 outline 도구로 전체를 본다)";

/// `Read` 호출 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadRequest {
    pub session_id: String,
    pub cwd: String,
    pub file_path: String,
    /// 읽기 시작하는 줄(1부터). 없으면 처음부터.
    pub offset: Option<usize>,
    /// 읽는 줄 수. 없으면 끝까지.
    pub limit: Option<usize>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ToolInput {
    file_path: String,
    offset: Option<usize>,
    limit: Option<usize>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Payload {
    session_id: String,
    cwd: String,
    tool_input: ToolInput,
}

impl ReadRequest {
    /// 훅이 표준 입력으로 받는 JSON 에서 읽는다.
    pub fn parse(payload: &str) -> Result<ReadRequest> {
        let parsed: Payload =
            serde_json::from_str(payload).context("훅 입력을 읽을 수 없습니다")?;
        Ok(ReadRequest {
            session_id: parsed.session_id,
            cwd: parsed.cwd,
            offset: parsed.tool_input.offset,
            limit: parsed.tool_input.limit,
            file_path: parsed.tool_input.file_path,
        })
    }
}

/// 훅 입력의 `cwd`.
pub fn cwd_of(payload: &str) -> Option<String> {
    let parsed: Payload = serde_json::from_str(payload).ok()?;
    (!parsed.cwd.is_empty()).then_some(parsed.cwd)
}

/// 이 세션에서 이미 구조를 돌려준 파일이면 `true`, 아니면 적어 두고 `false`.
fn already_shown(home: &Path, request: &ReadRequest) -> Result<bool> {
    let session: String = request
        .session_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let state = home.join(STATE_DIR).join(session);
    let seen = std::fs::read_to_string(&state).unwrap_or_default();
    if seen.lines().any(|line| line == request.file_path) {
        return Ok(true);
    }
    std::fs::create_dir_all(home.join(STATE_DIR))?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&state)?;
    writeln!(file, "{}", request.file_path)?;
    Ok(false)
}

/// 큰 인덱싱된 파일을 통째로 읽으려 할 때 대신 돌려줄 글. 막지 않을 읽기면 `None`.
pub fn pre_read(home: &Path, request: &ReadRequest) -> Option<String> {
    if request.session_id.is_empty() {
        return None;
    }
    // 장치·파이프는 읽기 시작하면 끝나지 않을 수 있다.
    if !std::fs::metadata(&request.file_path).ok()?.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&request.file_path).ok()?;
    let lines = text.lines().count();
    // 범위를 줬어도 큰 부분을 읽으면 통째 읽기와 같다.
    let rest = lines.saturating_sub(request.offset.unwrap_or(1).saturating_sub(1));
    if request.limit.unwrap_or(rest).min(rest) < READ_GATE_LINES {
        return None;
    }
    let outline = ops::outline(home, Path::new(&request.cwd), None, &request.file_path).ok()?;
    if outline.chars().count() * 100 > text.chars().count() * OUTLINE_MAX_PERCENT {
        return None;
    }
    if already_shown(home, request).ok()? {
        return None;
    }
    Some(format!(
        "이 파일은 {lines}줄이다. 크게 읽지 말고 아래 구조에서 필요한 심볼을 골라, 그 줄 범위만 \
         Read 의 offset/limit 로 읽거나 real-graph 의 source 도구로 본문만 읽는다. \
         구조만 필요했다면 아래로 충분하다. 누가 쓰는지는 impact 로 본다. \
         그래도 이 범위가 꼭 필요하면 같은 Read 를 다시 부르면 통과한다.\n\n{outline}"
    ))
}

/// 세션을 시작할 때 넣을 안내. 등록된 앱 안이 아니면 `None`.
pub fn session_start(home: &Path, cwd: &Path) -> Option<String> {
    let app = ops::app_name(home, cwd).ok()?;
    Some(format!(
        "이 폴더(앱 {app})의 코드는 real-graph 그래프에 인덱싱돼 있다. 코드를 읽거나 찾을 때 Read·Grep 보다 \
         real-graph MCP 도구를 먼저 쓴다(지연 로드된 도구이므로 ToolSearch 로 `real-graph` 를 불러온다).\n\
         - 파일·폴더에 무엇이 있나 → outline (파일을 통째로 읽지 않는다)\n\
         - 함수·클래스 하나의 본문 → source\n\
         - 누가 이것을 쓰나, 고치면 무엇을 확인하나 → impact (부르는 줄의 코드까지 준다. 다시 grep 하지 않는다)\n\
         - 이름을 모르면 → search\n\
         같은 것을 Grep·Read 로 함께 찾지 않는다. 먼저 real-graph 결과를 보고, 거기에 없는 것만 \
         줄 범위를 지정한 Read 나 Grep 으로 확인한다.\n\
         outline·impact 에 \"기록\" 이 나오면 그것이 이전 작업에서 알아낸 내용이다. 같은 코드를 다시 읽기 전에 그것부터 본다.\n\
         코드를 읽어 알아낸 것(파일·함수의 역할, 흐름, 함정, 리뷰 지적)은 답하기 전에 note 로 그 대상에 남긴다 \
         (kind: summary·pitfall·rule·review, 대상은 `파일` 또는 `파일::심볼`). 다음 작업이 같은 코드를 다시 읽지 않게 한다."
    ))
}

fn capped(text: String) -> String {
    if text.chars().count() <= REPLY_MAX_CHARS {
        return text;
    }
    let keep = REPLY_MAX_CHARS - CUT_NOTICE.chars().count();
    let head: String = text.chars().take(keep).collect();
    format!("{head}{CUT_NOTICE}")
}

/// 훅 이벤트 하나에 대한 표준 출력. 할 말이 없거나 무엇이든 실패하면 빈 문자열이다
/// (훅이 작업을 막거나 오류를 띄우면 안 된다).
pub fn respond(home: &Path, event: &str, payload: &str) -> String {
    match event {
        "session-start" => cwd_of(payload)
            .and_then(|cwd| session_start(home, Path::new(&cwd)))
            .unwrap_or_default(),
        "pre-read" => ReadRequest::parse(payload)
            .ok()
            .and_then(|request| pre_read(home, &request))
            .map(|reason| {
                serde_json::json!({
                    "hookSpecificOutput": {
                        "hookEventName": "PreToolUse",
                        "permissionDecision": "deny",
                        "permissionDecisionReason": capped(reason),
                    }
                })
                .to_string()
            })
            .unwrap_or_default(),
        _ => String::new(),
    }
}
