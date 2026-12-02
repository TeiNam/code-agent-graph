//! Relate 스토어 열기·닫기·잠금 재시도·질의. Relate 를 아는 유일한 모듈이다.

use anyhow::{Context, Result};
use relate::{Connection, Database, OpenMode, OpenOptions};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use relate::Value;

pub type Params = BTreeMap<String, Value>;

/// 쓰기 잠금을 기다리는 기본 한도.
pub const LOCK_TIMEOUT: Duration = Duration::from_secs(10);
/// 잠금 재시도 간격.
pub const LOCK_RETRY_INTERVAL: Duration = Duration::from_millis(200);

/// 다른 프로세스가 쓰기 잠금을 쥐고 있어 한도 안에 열지 못했다.
#[derive(Debug)]
pub struct Busy;

impl fmt::Display for Busy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("다른 real-graph 프로세스가 스토어에 쓰는 중입니다")
    }
}

impl std::error::Error for Busy {}

pub fn store_dir(home: &Path) -> PathBuf {
    home.join("store")
}

pub struct Store {
    // 선언 순서대로 drop 된다: 연결을 먼저 놓아야 잠금이 풀린다.
    conn: Connection,
    db: Database,
    writable: bool,
}

impl Store {
    /// 쓰기 모드로 연다. 없으면 만든다. 잠겨 있으면 `timeout` 까지 재시도한 뒤 `Busy`.
    pub fn open_write(home: &Path, timeout: Duration) -> Result<Store> {
        let dir = store_dir(home);
        std::fs::create_dir_all(home)
            .with_context(|| format!("{} 를 만들 수 없습니다", home.display()))?;
        let started = Instant::now();
        loop {
            match open(&dir, OpenMode::Writable) {
                Ok((db, conn)) => {
                    return Ok(Store {
                        conn,
                        db,
                        writable: true,
                    })
                }
                Err(relate::Error::Locked(_)) if started.elapsed() < timeout => {
                    std::thread::sleep(LOCK_RETRY_INTERVAL.min(timeout));
                }
                Err(relate::Error::Locked(_)) => return Err(Busy.into()),
                Err(e) => return Err(e).context("스토어를 쓰기 모드로 열 수 없습니다"),
            }
        }
    }

    /// 읽기 전용으로 연다. 스토어가 아직 없으면 `None`.
    pub fn open_read(home: &Path) -> Result<Option<Store>> {
        let dir = store_dir(home);
        if !dir.exists() {
            return Ok(None);
        }
        let (db, conn) =
            open(&dir, OpenMode::ReadOnly).context("스토어를 읽기 전용으로 열 수 없습니다")?;
        Ok(Some(Store {
            conn,
            db,
            writable: false,
        }))
    }

    pub fn run(&mut self, cypher: &str, params: Params) -> Result<Vec<Vec<Value>>> {
        let result = self
            .conn
            .query_with_params(cypher, params)
            .with_context(|| format!("질의 실패: {cypher}"))?;
        Ok(result.rows)
    }

    /// `f` 를 한 트랜잭션으로 실행한다. `f` 가 실패하면 롤백한다.
    pub fn transaction<T>(&mut self, f: impl FnOnce(&mut Store) -> Result<T>) -> Result<T> {
        self.conn.begin().context("트랜잭션을 시작할 수 없습니다")?;
        match f(self) {
            Ok(value) => {
                self.conn.commit().context("커밋 실패")?;
                Ok(value)
            }
            Err(e) => {
                self.conn.rollback().context("롤백 실패")?;
                Err(e)
            }
        }
    }

    /// 닫는다. 쓰기 핸들이면 체크포인트를 남긴다.
    pub fn close(self) -> Result<()> {
        if self.writable {
            self.db.checkpoint().context("체크포인트 실패")?;
        }
        Ok(())
    }
}

fn open(dir: &Path, mode: OpenMode) -> relate::Result<(Database, Connection)> {
    let uri = dir.to_string_lossy();
    let db = Database::open_with(
        &uri,
        OpenOptions {
            mode,
            ..Default::default()
        },
    )?;
    let conn = db.connect()?;
    Ok((db, conn))
}

/// 문자열 값.
pub fn s(value: &str) -> Value {
    Value::String(Arc::from(value))
}

/// 정수 값.
pub fn i(value: i64) -> Value {
    Value::Int(value)
}

/// 불리언 값.
pub fn b(value: bool) -> Value {
    Value::Bool(value)
}

/// 리스트 값.
pub fn list(values: Vec<Value>) -> Value {
    Value::List(Arc::new(values))
}

/// 맵 값 (`UNWIND $rows` 의 한 행).
pub fn row<const N: usize>(pairs: [(&str, Value); N]) -> Value {
    Value::Map(Arc::new(params(pairs)))
}

pub fn params<const N: usize>(pairs: [(&str, Value); N]) -> Params {
    pairs
        .into_iter()
        .map(|(key, value)| (key.to_string(), value))
        .collect()
}

/// 문자열로 읽는다. 문자열이 아니면 빈 문자열.
pub fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.to_string(),
        Value::Int(number) => number.to_string(),
        _ => String::new(),
    }
}

/// 정수로 읽는다. 정수가 아니면 0.
pub fn int(value: &Value) -> i64 {
    match value {
        Value::Int(number) => *number,
        _ => 0,
    }
}

/// 불리언으로 읽는다. 불리언이 아니면 거짓.
pub fn flag(value: &Value) -> bool {
    matches!(value, Value::Bool(true))
}
