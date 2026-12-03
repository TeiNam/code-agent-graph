//! `real-graph` CLI. 인자를 해석해 `ops` 를 부른다.

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use real_graph::{mcp, ops};
use std::path::PathBuf;
use std::process::ExitCode;

const HOME_ENV: &str = "REAL_GRAPH_HOME";
const DEFAULT_HOME_DIR: &str = ".real-graph";

#[derive(Parser)]
#[command(
    name = "real-graph",
    version,
    about = "레포를 넘는 연결을 그래프로 기억해 연계 수정을 돕는다"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 앱을 등록하고 인덱싱한다 (repos.txt 가 있는 폴더, 또는 git 레포)
    Add {
        /// 떨어져 있는 레포 폴더들을 이 이름의 앱으로 묶는다
        #[arg(long)]
        app: Option<String>,
        #[arg(required = true)]
        paths: Vec<PathBuf>,
    },
    /// 앱을 다시 인덱싱한다
    Index {
        #[arg(long)]
        app: Option<String>,
    },
    /// 대상을 고치면 따라 확인할 곳을 보여 준다
    Impact {
        /// 파일 경로, 파일::심볼, "GET /api/v2/…", table, table.column, repo:<이름>, app (여러 개 줄 수 있다)
        #[arg(required = true)]
        targets: Vec<String>,
        /// 간접 의존과 이름만 일치를 전부 보여 준다
        #[arg(long)]
        full: bool,
        #[arg(long)]
        app: Option<String>,
    },
    /// 질문이나 이름 묶음에 맞는 심볼들의 본문을 한 번에 보여 준다
    Explore {
        /// 질문, 또는 함수·클래스·파일 이름들
        #[arg(required = true)]
        query: Vec<String>,
        #[arg(long)]
        app: Option<String>,
    },
    /// 심볼(함수·메서드·클래스)의 본문만 줄 번호와 함께 보여 준다
    Source {
        /// 파일::심볼 (여러 개 줄 수 있다)
        #[arg(required = true)]
        targets: Vec<String>,
        #[arg(long)]
        app: Option<String>,
    },
    /// 파일·폴더의 구조(심볼, 시그니처, 쓰는 곳)를 파일을 열지 않고 보여 준다
    Outline {
        /// 파일 경로, 폴더 경로, repo:<이름> (여러 개 줄 수 있다)
        #[arg(required = true)]
        targets: Vec<String>,
        #[arg(long)]
        app: Option<String>,
    },
    /// 대상에 기록을 붙인다
    Note {
        text: String,
        /// 기록을 붙일 대상 (여러 번 줄 수 있다)
        #[arg(long = "on", required = true)]
        targets: Vec<String>,
        /// rule, pitfall, review, summary
        #[arg(long)]
        kind: String,
        #[arg(long)]
        app: Option<String>,
    },
    /// 기록을 지운다
    Forget { id: String },
    /// 이름·경로 일부로 대상을 찾는다
    Search {
        query: String,
        #[arg(long)]
        app: Option<String>,
    },
    /// 레포 상태, 해석하지 못한 것, 대상 없는 기록을 보여 준다
    Status {
        #[arg(long)]
        app: Option<String>,
    },
    /// stdio MCP 서버로 실행한다
    Serve,
    /// Claude Code 훅이 부른다(표준 입력의 훅 JSON 을 읽는다). 이벤트: session-start, prompt, pre-read
    Hook { event: String },
}

fn home() -> Result<PathBuf> {
    if let Some(home) = std::env::var_os(HOME_ENV).filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(home));
    }
    let user_home = std::env::var_os("HOME").context("HOME 환경변수가 없습니다")?;
    Ok(PathBuf::from(user_home).join(DEFAULT_HOME_DIR))
}

fn run(cli: Cli) -> Result<String> {
    let home = home()?;
    let cwd = std::env::current_dir().context("현재 폴더를 알 수 없습니다")?;
    match cli.command {
        Command::Add { app: None, paths } => match paths.as_slice() {
            [path] => ops::add(&home, path),
            _ => bail!("경로를 여러 개 묶으려면 --app <이름> 을 주세요"),
        },
        Command::Add {
            app: Some(name),
            paths,
        } => ops::add_group(&home, &name, &paths),
        Command::Index { app } => ops::index(&home, &cwd, app.as_deref()),
        Command::Impact { targets, full, app } => {
            ops::impact_many(&home, &cwd, app.as_deref(), &targets, full)
        }
        Command::Explore { query, app } => {
            ops::explore(&home, &cwd, app.as_deref(), &query.join(" "))
        }
        Command::Source { targets, app } => ops::source(&home, &cwd, app.as_deref(), &targets),
        Command::Outline { targets, app } => {
            ops::outline_many(&home, &cwd, app.as_deref(), &targets)
        }
        Command::Note {
            text,
            targets,
            kind,
            app,
        } => ops::note(&home, &cwd, app.as_deref(), &targets, &text, &kind),
        Command::Forget { id } => ops::forget(&home, &id),
        Command::Search { query, app } => ops::search(&home, &cwd, app.as_deref(), &query),
        Command::Status { app } => ops::status(&home, &cwd, app.as_deref()),
        Command::Hook { event } => {
            let mut payload = String::new();
            // 훅은 어떤 경우에도 작업을 막지 않는다: 입력을 못 읽으면 빈 입력으로 본다.
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut payload).unwrap_or_default();
            Ok(real_graph::hook::respond(&home, &event, &payload))
        }
        Command::Serve => {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .context("비동기 런타임을 만들 수 없습니다")?;
            runtime.block_on(mcp::serve(home))?;
            Ok(String::new())
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(output) => {
            print!("{output}");
            if !output.is_empty() && !output.ends_with('\n') {
                println!();
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("오류: {error:#}");
            ExitCode::FAILURE
        }
    }
}
