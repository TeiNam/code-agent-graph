//! stdio MCP 서버. 도구 다섯 개가 `ops` 를 그대로 부른다.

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

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ImpactArgs {
    /// 파일 경로, `파일::심볼`, `GET /api/v2/…` 형태의 엔드포인트, `table`, `table.column`, `repo:<이름>`, `app`
    pub target: String,
    /// 현재 폴더가 속한 앱이 아닌 다른 앱을 볼 때의 앱 이름
    pub app: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OutlineArgs {
    /// 파일 경로, 폴더 경로, `repo:<이름>`
    pub target: String,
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
        description = "파일·함수·엔드포인트·테이블·컬럼을 고치기 전에 호출한다. 레포를 넘어 따라 확인할 위치와 관련 기록을 돌려준다. target 예: `be/services/auth_service.py`, `be/services/auth_service.py::AuthService.get_me`, `GET /api/v2/auth/me`, `user`, `user.nickname`."
    )]
    async fn impact(
        &self,
        Parameters(args): Parameters<ImpactArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call(move |home, cwd| ops::impact(home, cwd, args.app.as_deref(), &args.target))
            .await
    }

    #[tool(
        description = "파일을 열기 전에 호출한다. 파일이면 함수·클래스·컴포넌트의 시그니처, 줄 범위, 읽고 쓰는 테이블, 부르는 곳과 불리는 곳을, 폴더나 `repo:<이름>` 이면 파일별 최상위 심볼 이름을 돌려준다."
    )]
    async fn outline(
        &self,
        Parameters(args): Parameters<OutlineArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call(move |home, cwd| ops::outline(home, cwd, args.app.as_deref(), &args.target))
            .await
    }

    #[tool(
        description = "코드에 없는 규칙·함정·리뷰 지적·요약을 대상에 붙여 기록한다. 이후 관련 대상의 impact 에 함께 나온다."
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
        description = "이름·경로 일부로 대상(파일, 함수·클래스 같은 심볼, 엔드포인트, 테이블·컬럼)을 찾는다. 결과의 target 을 impact 에 넘긴다."
    )]
    async fn search(
        &self,
        Parameters(args): Parameters<SearchArgs>,
    ) -> Result<CallToolResult, ErrorData> {
        self.call(move |home, cwd| ops::search(home, cwd, args.app.as_deref(), &args.query))
            .await
    }
}

#[tool_handler]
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
