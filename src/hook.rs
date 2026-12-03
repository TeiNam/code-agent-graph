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
const CUT_NOTICE: &str = "\n… (잘림. 전체는 real-graph 의 explore·impact·outline 으로 본다)";
/// 프롬프트에 미리 붙이는 글의 최대 글자 수. 요청마다 드는 비용이라 작게 둔다.
pub const PROMPT_REPLY_CHARS: usize = 12_000;
/// 요청이 말한 심볼의 본문을 미리 넣을 때의 최대 글자 수.
const PROMPT_EXPLORE_CHARS: usize = 8_000;
/// 수정 요청에 미리 붙이는 글의 최대 글자 수. 수정 작업은 턴이 많고, 미리 넣은 글은 턴마다
/// 다시 읽히므로(측정: 50턴 넘는 작업에서 탐색으로 아낀 것을 상쇄) 질문보다 작게 둔다.
pub const PROMPT_EDIT_REPLY_CHARS: usize = 4_000;
const PROMPT_EDIT_EXPLORE_CHARS: usize = 3_000;
const PROMPT_CUT_HEAD: &str = "real-graph 가 이 요청에 나온 대상을 미리 조회했다. 아래는 길어서 일부만 실었다. \
이 목록이 전부가 아니다. 고치거나 답하기 전에 real-graph 의 impact(호출처·사용처 전체)나 explore 로 \
나머지를 확인한다. 아래에 이미 나온 것만 다시 찾지 않으면 된다.";
/// 고치라는 요청에 나오는 말. 명령형만 둬서 `고치지 마`·`수정하지 마` 는 걸리지 않는다.
const EDIT_WORDS_KO: [&str; 16] = [
    "추가해",
    "고쳐",
    "수정해",
    "바꿔",
    "구현해",
    "만들어",
    "넣어",
    "넣고",
    "삭제해",
    "지워",
    "옮겨",
    "교체해",
    "리팩터",
    "리팩토",
    "제거해",
    "되게 해",
];
const EDIT_WORDS_EN: [&str; 9] = [
    "add",
    "fix",
    "implement",
    "refactor",
    "rename",
    "remove",
    "change",
    "update",
    "replace",
];
const NO_EDIT_EN: [&str; 3] = ["do not", "don't", "without changing"];
/// 프롬프트에서 미리 조회하는 파일 수.
const PROMPT_FILES: usize = 2;
/// 파일 하나에서 미리 조회하는 심볼 수.
const PROMPT_SYMBOLS: usize = 2;
/// 프롬프트에 미리 붙이는 기록 수.
const PROMPT_NOTES: usize = 5;
/// 요청과 이만큼의 낱말이 겹치는 기록만 붙인다(하나만 겹치면 대개 우연이다).
const PROMPT_NOTE_WORDS: usize = 2;
/// 이보다 짧은 낱말은 심볼 이름으로 보지 않는다(`id`, `db` 같은 것이 걸린다).
const PROMPT_NAME_MIN_CHARS: usize = 4;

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
    /// `UserPromptSubmit` 의 사용자 요청.
    prompt: String,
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
         - 어떻게 동작하나, 흐름, 고치기 전 파악 → explore (질문이나 이름 묶음을 주면 관련 본문을 한 번에 준다. 대개 이것 하나로 충분하다)\n\
         - 파일·폴더에 무엇이 있나 → outline (파일을 통째로 읽지 않는다)\n\
         - 함수·클래스 하나의 본문 → source\n\
         - 누가 이것을 쓰나, 고치면 무엇을 확인하나 → impact (부르는 줄의 코드까지 준다. 다시 grep 하지 않는다)\n\
         - 이름을 모르면 → search\n\
         같은 것을 Grep·Read 로 함께 찾지 않는다. 먼저 real-graph 결과를 보고, 거기에 없는 것만 \
         줄 범위를 지정한 Read 나 Grep 으로 확인한다.\n\
         outline·impact 에 \"기록\" 이 나오면 그것이 이전 작업에서 알아낸 내용이다. 같은 코드를 다시 읽기 전에 그것부터 본다.\n\
         코드를 읽어 알아낸 것(파일·함수의 역할, 흐름, 함정, 리뷰 지적)은 답하기 전에 note 로 그 대상에 남긴다 \
         (kind: summary·pitfall·rule·review, 대상은 `파일` 또는 `파일::심볼`). 다음 작업이 같은 코드를 다시 읽지 않게, 근거를 `파일:줄` 로 본문에 적고 파일보다 심볼에 붙인다."
    ))
}

/// 프롬프트를 경로·식별자 낱말로 자른다(한글 조사가 붙어 있어도 떨어진다).
fn words(prompt: &str) -> Vec<&str> {
    prompt
        .split(|c: char| !(c.is_ascii_alphanumeric() || "/._-".contains(c)))
        .map(|word| word.trim_matches('.'))
        .filter(|word| !word.is_empty())
        .collect()
}

/// 파일 하나에 대해 미리 넣을 글: 프롬프트가 그 파일의 심볼을 말하면 그 심볼의 `impact`,
/// 아니면 (큰 파일일 때만) 파일의 구조.
fn prompt_file(home: &Path, cwd: &Path, file: &str, names: &[&str]) -> Option<String> {
    let text = std::fs::read_to_string(cwd.join(file)).ok()?;
    let targets: Vec<String> = names
        .iter()
        .filter(|name| crate::impact_text::mentions(&text, name))
        .flat_map(|name| ops::symbols_named(home, cwd, file, name).unwrap_or_default())
        .take(PROMPT_SYMBOLS)
        .collect();
    if !targets.is_empty() {
        return ops::impact_many(home, cwd, None, &targets, false).ok();
    }
    if text.lines().count() < READ_GATE_LINES {
        return None;
    }
    ops::outline(home, cwd, None, file).ok()
}

/// 요청이 코드를 고치라는 것인가(질문이 아니라).
// shortcut: 낱말 목록으로만 가린다, 잘못 가리는 요청이 보이면 목록을 고친다
pub fn is_edit_request(prompt: &str) -> bool {
    if EDIT_WORDS_KO.iter().any(|word| prompt.contains(word)) {
        return true;
    }
    let lower = prompt.to_lowercase();
    let asks = lower
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|word| EDIT_WORDS_EN.contains(&word));
    asks && !NO_EDIT_EN.iter().any(|phrase| lower.contains(phrase))
}

/// 요청에 인덱싱된 파일이 나오면 그 구조나 호출처를 미리 넣는다. 도구를 찾고 부르는 턴을 없앤다.
pub fn prompt_context(home: &Path, cwd: &Path, prompt: &str) -> Option<String> {
    ops::app_name(home, cwd).ok()?;
    let (reply_chars, explore_chars) = match is_edit_request(prompt) {
        true => (PROMPT_EDIT_REPLY_CHARS, PROMPT_EDIT_EXPLORE_CHARS),
        false => (PROMPT_REPLY_CHARS, PROMPT_EXPLORE_CHARS),
    };
    let words = words(prompt);
    let mut files: Vec<&str> = words
        .iter()
        .copied()
        .filter(|word| word.contains('.') && cwd.join(word).is_file())
        .collect();
    files.dedup();
    let names: Vec<&str> = words
        .iter()
        .copied()
        .filter(|word| word.len() >= PROMPT_NAME_MIN_CHARS && !word.contains(['/', '.']))
        .collect();
    // 파일이 없는 요청에도 이전 작업의 기록은 닿아야 한다.
    let noted = ops::notes_matching(home, cwd, prompt, PROMPT_NOTE_WORDS, PROMPT_NOTES)
        .ok()
        .flatten();
    let found: Vec<String> = noted
        .into_iter()
        .chain(
            files
                .iter()
                .take(PROMPT_FILES)
                .filter_map(|file| prompt_file(home, cwd, file, &names)),
        )
        .collect();
    // 파일을 말하지 않았어도 심볼 이름을 말했으면 그 본문을 미리 넣는다.
    let explored = match files.is_empty() {
        true => ops::explore_named(home, cwd, prompt, explore_chars)
            .ok()
            .flatten(),
        false => None,
    };
    let found: Vec<String> = found.into_iter().chain(explored).collect();
    if found.is_empty() {
        return None;
    }
    let head = "real-graph 가 이 요청에 나온 대상을 미리 조회했다. 아래에 답이 있으면 같은 것을 \
                도구로 다시 찾지 않는다(outline·impact·Grep·Read). 여기에 없는 것만 더 조회한다. \
                \"기록\" 은 이전 작업이 코드를 읽고 남긴 것이다. 기록에 답이 있으면 그 코드를 다시 읽지 않는다. \
                꼭 확인해야 하면 기록에 적힌 줄 범위만 Read 의 offset/limit 로 읽는다.";
    let body = found.join("\n");
    // 잘린 목록을 전부로 믿으면 고칠 곳을 놓친다(측정에서 생성 지점 9개 파일을 빠뜨렸다).
    let head = match head.chars().count() + body.chars().count() + 2 > reply_chars {
        true => PROMPT_CUT_HEAD,
        false => head,
    };
    Some(capped_at(format!("{head}\n\n{body}"), reply_chars))
}

fn capped(text: String) -> String {
    capped_at(text, REPLY_MAX_CHARS)
}

fn capped_at(text: String, max: usize) -> String {
    if text.chars().count() <= max {
        return text;
    }
    let keep = max - CUT_NOTICE.chars().count();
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
        "prompt" => serde_json::from_str::<Payload>(payload)
            .ok()
            .and_then(|parsed| prompt_context(home, Path::new(&parsed.cwd), &parsed.prompt))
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
