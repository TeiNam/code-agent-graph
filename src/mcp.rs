//! stdio MCP 서버. 도구 여섯 개가 `ops` 를 그대로 부른다.

use crate::ops;
use anyhow::{Context, Result};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{tool, tool_handler, tool_router, ErrorData, ServerHandler, ServiceExt};
use schemars::JsonSchema;
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Server {
    home: PathBuf,
    cwd: PathBuf,
}

/// `target` 하나와 `targets` 여럿을 합친다.
fn all_targets(target: String, targets: Option<Vec<String>>) -> Vec<String> {
    let single = (!target.trim().is_empty()).then_some(target);
    single
        .into_iter()
        .chain(targets.unwrap_or_default())
        .collect()
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ImpactArgs {
    /// 파일 경로, `파일::심볼`, `GET /api/v2/…` 형태의 엔드포인트, `TAURI <명령>`, `table`, `table.column`, `repo:<이름>`, `app`
    #[serde(default)]
    pub target: String,
    /// 여러 대상을 한 번에 물을 때(같은 형식). 나눠 부르지 말고 여기에 모아 준다
    pub targets: Option<Vec<String>>,
    /// 기본 출력이 직접 의존(부르는 곳)을 이미 전부 준다. 호출처를 모두 찾을 때도 필요 없다. true 는 간접 의존(호출자의 호출자 …)이 닿는 파일 전체와 이름만 일치 전부가 필요할 때만 준다
    pub full: Option<bool>,
    /// 현재 폴더가 속한 앱이 아닌 다른 앱을 볼 때의 앱 이름
    pub app: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SourceArgs {
    /// 본문을 볼 심볼들. `파일::심볼` 형식 (예: `be/services/auth_service.py::AuthService.get_me`)
    pub targets: Vec<String>,
    /// 현재 폴더가 속한 앱이 아닌 다른 앱을 볼 때의 앱 이름
    pub app: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OutlineArgs {
    /// 파일 경로, 폴더 경로, `repo:<이름>`
    #[serde(default)]
    pub target: String,
    /// 여러 파일·폴더를 한 번에 볼 때. 나눠 부르지 말고 여기에 모아 준다
    pub targets: Option<Vec<String>>,
    /// 현재 폴더가 속한 앱이 아닌 다른 앱을 볼 때의 앱 이름
    pub app: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NoteArgs {
    /// 기록을 붙일 대상들. `impact` 의 target 과 같은 형식
    pub targets: Vec<String>,
    /// 기록 내용
    pub text: String,
    /// `rule`, `pitfall`, `review`, `summary` 중 하나
    pub kind: String,
    pub app: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ForgetArgs {
    /// 지울 기록의 id
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ExploreArgs {
    /// 질문, 또는 함수·클래스·파일 이름 묶음 (예: `backfill_round DynamoCheckpointStore put`)
    pub query: String,
    pub app: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SearchArgs {
    /// 이름·경로의 일부
    pub query: String,
    pub app: Option<String>,
}

impl Server {
    /// 스토어를 여닫는 동기 작업을 블로킹 스레드에서 돌리고 도구 결과로 바꾼다.
    async fn call(
        &self,
        work: impl FnOnce(&Path, &Path) -> Result<String> + Send + 'static,
    ) -> Result<CallToolResult, ErrorData> {
        let (home, cwd) = (self.home.clone(), self.cwd.clone());
        let outcome = tokio::task::spawn_blocking(move || work(&home, &cwd))
            .await
            .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
        Ok(match outcome {
            Ok(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
            Err(error) => CallToolResult::error(vec![ContentBlock::text(format!("{error:#}"))]),
        })
    }
}

#[tool_router]
impl Server {
    #[tool(
        description = "함수·클래스·엔드포인트·테이블·컬럼을 누가 쓰는지 찾을 때, 그리고 고치기 전에 호출한다(grep 대신). 직접 의존하는 곳을 부르는 줄의 코드와 함께 돌려주고, 레포를 넘는 간접 의존과 관련 기록을 요약한다. target 예: `be/services/auth_service.py`, `be/services/auth_service.py::AuthService.get_me`, `GET /api/v2/auth/me`, `user`, `user.nickname`."
    )]
    async fn impact(
        &self,
        Parameters(args): Parameters<ImpactArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call(move |home, cwd| {
            let targets = all_targets(args.target, args.targets);
            let full = args.full == Some(true);
            ops::impact_many(home, cwd, args.app.as_deref(), &targets, full)
        })
        .await
    }

    #[tool(
        description = "가장 먼저 부르는 도구. 코드가 어떻게 동작하는지, 흐름, 어디에 무엇이 있는지 알아야 하거나 고치기 전에 호출한다. 질문이나 함수·클래스·파일 이름 묶음을 주면 관련 심볼들의 본문을 줄 번호와 함께 파일별로 묶어 한 번에 돌려주고(Read 와 같다. 돌려받은 파일을 다시 열지 않는다), 그것이 부르는 것의 본문과 누가 쓰는지, 관련 기록도 함께 준다. 흐름을 물을 때는 흐름 양끝의 이름을 함께 넣는다. 대개 이 한 번으로 충분하다."
    )]
    async fn explore(
        &self,
        Parameters(args): Parameters<ExploreArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call(move |home, cwd| ops::explore(home, cwd, args.app.as_deref(), &args.query))
            .await
    }

    #[tool(
        description = "함수·메서드·클래스 하나의 본문만 줄 번호와 함께 돌려준다. 심볼 하나를 보려고 파일을 통째로 읽지 않는다. 여러 개를 한 번에 줄 수 있다."
    )]
    async fn source(
        &self,
        Parameters(args): Parameters<SourceArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call(move |home, cwd| ops::source(home, cwd, args.app.as_deref(), &args.targets))
            .await
    }

    #[tool(
        description = "파일을 열기 전에 호출한다. 파일이면 함수·클래스·컴포넌트의 시그니처, 줄 범위, 읽고 쓰는 테이블, 부르는 곳과 불리는 곳을, 폴더나 `repo:<이름>` 이면 파일별 최상위 심볼 이름을 돌려준다."
    )]
    async fn outline(
        &self,
        Parameters(args): Parameters<OutlineArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call(move |home, cwd| {
            let targets = all_targets(args.target, args.targets);
            ops::outline_many(home, cwd, args.app.as_deref(), &targets)
        })
        .await
    }

    #[tool(
        description = "코드에 없는 규칙·함정·리뷰 지적·요약을 대상에 붙여 기록한다. 이후 관련 대상의 impact·outline 과 관련 요청 앞에 함께 나온다. 다음 작업이 코드를 다시 읽지 않고 이 기록만으로 답할 수 있게 쓴다: 근거를 `파일:줄` 로 본문에 적고, 파일 전체보다 해당 심볼(`파일::심볼`)에 붙인다."
    )]
    async fn note(
        &self,
        Parameters(args): Parameters<NoteArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call(move |home, cwd| {
            ops::note(
                home,
                cwd,
                args.app.as_deref(),
                &args.targets,
                &args.text,
                &args.kind,
            )
        })
        .await
    }

    #[tool(description = "틀렸거나 낡은 기록을 지운다.")]
    async fn forget(
        &self,
        Parameters(args): Parameters<ForgetArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call(move |home, _| ops::forget(home, &args.id)).await
    }

    #[tool(
        description = "이름·경로 일부로 대상(파일, 함수·클래스 같은 심볼, 엔드포인트, 테이블·컬럼)을 찾는다. 결과의 target 을 impact 에 넘긴다. 이전 작업이 남긴 기록도 본문의 낱말로 찾는다(여러 낱말이면 모두 나오는 기록)."
    )]
    async fn search(
        &self,
        Parameters(args): Parameters<SearchArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call(move |home, cwd| ops::search(home, cwd, args.app.as_deref(), &args.query))
            .await
    }
}

// 도구 스키마가 지연 로드돼도 항상 에이전트에게 보이는 안내(매크로가 리터럴만 받는다).
#[tool_handler(
    instructions = "이 작업 폴더의 코드는 real-graph 그래프에 인덱싱돼 있다. \
소스 파일을 통째로 읽거나 호출처를 grep 하기 전에 이 서버의 도구를 먼저 쓴다. \
어떻게 동작하는지·흐름·고치기 전 파악은 explore: 질문이나 이름 묶음을 주면 관련 심볼의 본문을 한 번에 준다(Read 와 같다. 다시 열지 않는다). 대개 이 한 번으로 충분하다. \
파일·폴더의 구조는 outline: 심볼의 시그니처, 줄 범위, 호출 관계를 파일 전체보다 훨씬 적은 양으로 준다. \
함수·클래스 하나의 본문은 source: 그 심볼의 줄만 준다. \
누가 쓰는지, 고치면 무엇을 확인할지는 impact: 부르는 줄의 코드까지 주므로 다시 grep 하지 않는다. \
정확한 이름을 모르면 search."
)]
impl ServerHandler for Server {}

/// 표준 입출력으로 MCP 요청을 받는다. 대상 앱은 서버를 띄운 폴더로 정한다.
pub async fn serve(home: PathBuf) -> Result<()> {
    let cwd = std::env::current_dir().context("현재 폴더를 알 수 없습니다")?;
    let service = Server { home, cwd }
        .serve(rmcp::transport::stdio())
        .await
        .context("MCP 서버를 시작할 수 없습니다")?;
    service
        .waiting()
        .await
        .context("MCP 서버가 비정상 종료했습니다")?;
    Ok(())
}
